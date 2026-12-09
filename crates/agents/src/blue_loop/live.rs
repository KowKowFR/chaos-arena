//! The live text: what the model writes, sent to the referee as it arrives.
//!
//! A model streams its text a few characters at a time, through a
//! [`LiveSink`] whose calls must return at once. [`RoundSink`] only appends
//! to a buffer; [`pump`] runs beside the round and sends the buffer to the
//! referee (`POST /agents/rounds/{id}/text`), one chunk at a time:
//!
//! - at most one chunk per [`TEXT_INTERVAL`], the pace at which the referee
//!   batches text for the live stream, so text that arrives in the meantime
//!   joins the next chunk;
//! - at most [`BlueConfig::max_chunk_chars`](super::BlueConfig::max_chunk_chars)
//!   characters per chunk, cut at a character boundary;
//! - numbered from 1. A chunk that could not be sent is not sent again: the
//!   next one carries the next number, and the referee accepts the gap.
//!
//! An agent restarted in the middle of a round finds text of its earlier
//! session there, numbered from 1 too, and the referee drops every chunk
//! whose number it has already seen. When an acknowledgement shows a higher
//! number than the chunk's, the chunk is sent again after that number and
//! the numbering continues from there. A round the referee says was
//! already played in part (its budget is partly spent) starts with a line
//! break sent alone: the acknowledgement of that chunk tells where the
//! numbering stands before any text of the model is at stake, and the line
//! break separates the two sessions. This is why the pump numbers the
//! chunks itself instead of using
//! [`TextSequencer`](crate::referee_client::TextSequencer), which always
//! starts at 1.
//!
//! Text decides nothing: a failure to send it is logged and the round goes
//! on. Only `round_finished` changes something: the round is over, so the
//! pump stops and tells the round, which sends nothing more either.
//!
//! The text of each model turn, and the loop's own notices, start on a line
//! of their own: the live screen shows the reasoning line by line.

use std::pin::pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use common::agent_api::TextChunk;
use common::RoundId;
use tokio::sync::Notify;
use tokio::time::Instant;
use tracing::{error, info, warn};

use crate::llm::{LiveSink, TextKind};
use crate::referee_client::Referee;

/// Shortest time between two chunks of text: the referee batches the text
/// of the live stream every 100 ms.
pub const TEXT_INTERVAL: Duration = Duration::from_millis(100);

/// How long the end of a round waits for the text that is still to be
/// sent. What is left after it is dropped.
pub const TEXT_FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

/// What the text of a round became.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextStats {
    /// Chunks the referee accepted.
    pub chunks: u32,
    /// Characters in those chunks.
    pub chars: u64,
    /// Chunks that could not be delivered. Their text is missing from the
    /// live stream.
    pub failed_chunks: u32,
    /// Characters that never reached the referee: those of the failed
    /// chunks, and those still waiting when the round ended for the text.
    pub lost_chars: u64,
}

/// Why the round ended for its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    /// The referee answered `round_finished`.
    RoundFinished,
    /// The deadline of the phase passed: the referee ends the round then.
    Deadline,
}

#[derive(Debug, Default)]
struct State {
    /// Text received and not sent yet.
    pending: String,
    /// The last character of the text, sent or not.
    last_char: Option<char>,
    /// The next text of the model starts a turn.
    turn_start: bool,
    /// What the last text was; `None` after a notice of the loop.
    last_kind: Option<TextKind>,
    /// Set when the round is over for the model: the time until which the
    /// pending text may still be sent.
    closing: Option<Instant>,
    /// Set when nothing more may be sent for the round.
    stopped: Option<Stop>,
    /// The next chunk is one character: the line break that opens the
    /// text of a resumed round.
    probe: bool,
}

/// The text of one round, between the round that produces it and the pump
/// that sends it.
#[derive(Debug, Default)]
pub(super) struct Live {
    state: Mutex<State>,
    /// Wakes whoever waits: text arrived, the round closed or stopped.
    changed: Notify,
}

fn chars(text: &str) -> u64 {
    u64::try_from(text.chars().count()).unwrap_or(u64::MAX)
}

impl Live {
    /// The text of a round an earlier session of the agent already played
    /// in part. It opens with a line break sent alone, then another one:
    /// see the [module documentation](self).
    pub(super) fn resumed() -> Self {
        let live = Self::default();
        {
            let mut state = live.lock();
            state.pending.push_str("\n\n");
            state.last_char = Some('\n');
            state.probe = true;
        }
        live
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic while the lock is held does not make the text wrong.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, kind: Option<TextKind>, text: &str) {
        if text.is_empty() {
            return;
        }
        {
            let mut state = self.lock();
            if state.stopped.is_some() {
                return;
            }
            let new_line = kind.is_none() || state.turn_start || state.last_kind != kind;
            if new_line && state.last_char.is_some_and(|last| last != '\n') {
                state.pending.push('\n');
            }
            state.pending.push_str(text);
            if kind.is_none() && !text.ends_with('\n') {
                state.pending.push('\n');
            }
            state.last_char = state.pending.chars().last();
            state.turn_start = false;
            state.last_kind = kind;
        }
        self.changed.notify_waiters();
    }

    /// The next text of the model starts a new turn, on a line of its own.
    pub(super) fn start_turn(&self) {
        self.lock().turn_start = true;
    }

    /// A line written by the loop, not by the model, for the spectators.
    pub(super) fn notice(&self, text: &str) {
        self.push(None, text);
    }

    /// The round is over for the model: the pending text may still be sent
    /// until `deadline`, then the pump stops.
    pub(super) fn close(&self, deadline: Instant) {
        self.lock().closing.get_or_insert(deadline);
        self.changed.notify_waiters();
    }

    /// Nothing more may be sent for the round: the pending text is dropped.
    pub(super) fn stop(&self, stop: Stop) {
        self.lock().stopped.get_or_insert(stop);
        self.changed.notify_waiters();
    }

    /// Why nothing more may be sent, if that is the case.
    pub(super) fn stopped(&self) -> Option<Stop> {
        self.lock().stopped
    }

    /// Waits until nothing more may be sent, and says why.
    pub(super) async fn wait_stopped(&self) -> Stop {
        loop {
            let mut changed = pin!(self.changed.notified());
            changed.as_mut().enable();
            if let Some(stop) = self.stopped() {
                return stop;
            }
            changed.await;
        }
    }

    /// Waits until text is pending, and says whether there is any to send:
    /// `false` once the round stopped, or closed with nothing left.
    async fn next_text(&self) -> bool {
        loop {
            let mut changed = pin!(self.changed.notified());
            changed.as_mut().enable();
            {
                let state = self.lock();
                if state.stopped.is_some() {
                    return false;
                }
                if !state.pending.is_empty() {
                    return true;
                }
                if state.closing.is_some() {
                    return false;
                }
            }
            changed.await;
        }
    }

    /// Waits until `at`. `false` when the round stopped in the meantime, or
    /// closed with a deadline that comes before `at`.
    async fn pause_until(&self, at: Instant) -> bool {
        loop {
            let mut changed = pin!(self.changed.notified());
            changed.as_mut().enable();
            {
                let state = self.lock();
                if state.stopped.is_some() || state.closing.is_some_and(|until| until < at) {
                    return false;
                }
            }
            if Instant::now() >= at {
                return true;
            }
            tokio::select! {
                () = tokio::time::sleep_until(at) => return true,
                () = &mut changed => {}
            }
        }
    }

    /// Takes the next chunk: at most `max_chars` characters of the pending
    /// text. `None` when nothing is pending or the round stopped.
    fn take(&self, max_chars: usize) -> Option<String> {
        let mut state = self.lock();
        if state.stopped.is_some() || state.pending.is_empty() {
            return None;
        }
        let max_chars = if std::mem::take(&mut state.probe) {
            1
        } else {
            max_chars
        };
        let end = state
            .pending
            .char_indices()
            .nth(max_chars)
            .map_or(state.pending.len(), |(index, _)| index);
        let rest = state.pending.split_off(end);
        Some(std::mem::replace(&mut state.pending, rest))
    }

    /// Puts a chunk back in front of the pending text, to be sent again.
    fn put_back(&self, text: &str) {
        self.lock().pending.insert_str(0, text);
    }

    /// Until when the pending text may still be sent, once the round closed.
    fn closing(&self) -> Option<Instant> {
        self.lock().closing
    }

    /// Drops the pending text and says how many characters it held.
    fn discard(&self) -> u64 {
        let pending = std::mem::take(&mut self.lock().pending);
        chars(&pending)
    }
}

/// The [`LiveSink`] a model writes into during a round: every piece of text,
/// reasoning or answer, goes to the spectators.
pub(super) struct RoundSink<'a>(pub(super) &'a Live);

impl LiveSink for RoundSink<'_> {
    fn text(&mut self, kind: TextKind, text: &str) {
        self.0.push(Some(kind), text);
    }
}

/// Sends the text of `round` to the referee as it arrives, until the round
/// closes and its text is out, or until it stops. See the
/// [module documentation](self).
pub(super) async fn pump<R>(live: &Live, referee: &R, round: RoundId, max_chars: usize) -> TextStats
where
    R: Referee + ?Sized,
{
    let mut stats = TextStats::default();
    let mut next_seq: u64 = 1;
    let mut last_sent: Option<Instant> = None;
    let mut renumbered = false;

    while live.next_text().await {
        if let Some(last) = last_sent {
            if !live.pause_until(last + TEXT_INTERVAL).await {
                break;
            }
        }
        let Some(text) = live.take(max_chars) else {
            break;
        };
        let size = chars(&text);
        let chunk = TextChunk {
            seq: next_seq,
            text,
        };
        next_seq = next_seq.saturating_add(1);
        last_sent = Some(Instant::now());

        let sent = match live.closing() {
            Some(until) => tokio::time::timeout_at(until, referee.send_text(round, &chunk))
                .await
                .ok(),
            None => Some(referee.send_text(round, &chunk).await),
        };
        match sent {
            Some(Ok(ack)) if ack.last_seq > chunk.seq && !renumbered => {
                info!(
                    round = %round,
                    seq = chunk.seq,
                    last_seq = ack.last_seq,
                    "the round already holds text of an earlier session of Blue; \
                     the text goes on after it"
                );
                renumbered = true;
                next_seq = ack.last_seq.saturating_add(1);
                live.put_back(&chunk.text);
            }
            Some(Ok(ack)) if ack.last_seq > chunk.seq => {
                warn!(
                    round = %round,
                    seq = chunk.seq,
                    last_seq = ack.last_seq,
                    "the referee dropped a chunk of Blue's text as already received"
                );
                stats.failed_chunks += 1;
                stats.lost_chars += size;
            }
            Some(Ok(_)) => {
                stats.chunks += 1;
                stats.chars += size;
            }
            Some(Err(error)) if error.is_round_finished() => {
                stats.lost_chars += size;
                live.stop(Stop::RoundFinished);
                break;
            }
            Some(Err(error)) if error.is_authentication() => {
                error!(
                    round = %round,
                    seq = chunk.seq,
                    error = %error,
                    "the referee rejected Blue's key for its text; no more text is sent"
                );
                stats.failed_chunks += 1;
                stats.lost_chars += size;
                break;
            }
            Some(Err(error)) => {
                warn!(
                    round = %round,
                    seq = chunk.seq,
                    error = %error,
                    "a chunk of Blue's text could not be sent; the round goes on without it"
                );
                stats.failed_chunks += 1;
                stats.lost_chars += size;
            }
            None => {
                warn!(
                    round = %round,
                    seq = chunk.seq,
                    "the end of Blue's text could not be sent in time"
                );
                stats.failed_chunks += 1;
                stats.lost_chars += size;
                break;
            }
        }
    }
    stats.lost_chars += live.discard();
    stats
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;

    use async_trait::async_trait;
    use common::agent_api::{
        AttackResponse, CurrentRound, Cursor, IdempotencyKey, RedBriefing, TextAck, ToolRequest,
        ToolResponse,
    };
    use common::{Attack, Diagnosis, FaultKind, LlmUsage, Service, Side};

    use super::*;
    use crate::referee_client::fake::{FakeClient, FakeReferee, Request};
    use crate::referee_client::RefereeError;

    fn fault() -> Attack {
        Attack {
            kind: FaultKind::PacketLoss,
            target: Service::Notifier,
            intensity: Some(30),
            justification: "Scripted.".to_owned(),
            second: None,
        }
    }

    fn chunks(fake: &FakeReferee) -> Vec<TextChunk> {
        fake.requests()
            .into_iter()
            .filter_map(|recorded| match recorded.request {
                Request::Text { chunk, .. } => Some(chunk),
                _ => None,
            })
            .collect()
    }

    /// A referee that records when each chunk is sent, and fails the chunks
    /// it is told to.
    struct Recording {
        inner: FakeClient,
        sent: StdMutex<Vec<(Instant, TextChunk)>>,
        fail: Vec<u64>,
    }

    impl Recording {
        fn new(fake: &FakeReferee) -> Self {
            Self {
                inner: fake.client(Side::Blue),
                sent: StdMutex::new(Vec::new()),
                fail: Vec::new(),
            }
        }
    }

    #[async_trait]
    impl Referee for Recording {
        async fn current_round(
            &self,
            after: Option<&Cursor>,
            wait: Duration,
        ) -> Result<CurrentRound, RefereeError> {
            self.inner.current_round(after, wait).await
        }

        async fn briefing(&self, round: RoundId) -> Result<RedBriefing, RefereeError> {
            self.inner.briefing(round).await
        }

        async fn submit_attack(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            attack: &Attack,
        ) -> Result<AttackResponse, RefereeError> {
            self.inner.submit_attack(round, key, attack).await
        }

        async fn call_tool(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            request: &ToolRequest,
        ) -> Result<ToolResponse, RefereeError> {
            self.inner.call_tool(round, key, request).await
        }

        async fn submit_diagnosis(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            diagnosis: &Diagnosis,
        ) -> Result<ToolResponse, RefereeError> {
            self.inner.submit_diagnosis(round, key, diagnosis).await
        }

        async fn send_text(
            &self,
            round: RoundId,
            chunk: &TextChunk,
        ) -> Result<TextAck, RefereeError> {
            self.sent
                .lock()
                .unwrap()
                .push((Instant::now(), chunk.clone()));
            if self.fail.contains(&chunk.seq) {
                return Err(RefereeError::Transport {
                    source: "connection reset".into(),
                    attempts: 3,
                });
            }
            self.inner.send_text(round, chunk).await
        }

        async fn report_usage(
            &self,
            key: IdempotencyKey,
            usage: &LlmUsage,
        ) -> Result<(), RefereeError> {
            self.inner.report_usage(key, usage).await
        }
    }

    #[test]
    fn each_turn_and_each_change_of_kind_starts_a_line() {
        let live = Live::default();
        let mut sink = RoundSink(&live);

        live.start_turn();
        sink.text(TextKind::Reasoning, "The error rate is 4%.");
        sink.text(TextKind::Reasoning, " Checking the pods.");
        live.start_turn();
        sink.text(TextKind::Reasoning, "No notifier pod.\n");
        live.start_turn();
        sink.text(TextKind::Reasoning, "Scaled to zero.");
        sink.text(TextKind::Answer, "It was scale_to_zero.");
        live.notice("(interrupted)");
        sink.text(TextKind::Answer, "Done.");
        sink.text(TextKind::Answer, "");

        assert_eq!(
            live.take(usize::MAX).unwrap(),
            "The error rate is 4%. Checking the pods.\nNo notifier pod.\nScaled to zero.\n\
             It was scale_to_zero.\n(interrupted)\nDone."
        );
        assert_eq!(live.take(usize::MAX), None);
    }

    #[test]
    fn chunks_are_cut_at_a_character_boundary() {
        let live = Live::default();
        RoundSink(&live).text(TextKind::Reasoning, "déjà vu");

        assert_eq!(live.take(3).unwrap(), "déj");
        live.put_back("j");
        assert_eq!(live.take(100).unwrap(), "jà vu");
    }

    #[test]
    fn nothing_is_kept_once_the_round_stopped() {
        let live = Live::default();
        RoundSink(&live).text(TextKind::Reasoning, "kept");
        live.stop(Stop::Deadline);
        live.stop(Stop::RoundFinished);
        RoundSink(&live).text(TextKind::Reasoning, "dropped");

        assert_eq!(live.stopped(), Some(Stop::Deadline));
        assert_eq!(live.take(100), None);
        assert_eq!(live.discard(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn text_goes_out_in_order_one_chunk_per_interval_at_most() {
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());
        let referee = Recording::new(&fake);
        let live = Live::default();

        let produce = async {
            let mut sink = RoundSink(&live);
            for piece in 0..30 {
                sink.text(TextKind::Reasoning, &format!("piece {piece}. "));
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            live.close(Instant::now() + TEXT_FLUSH_TIMEOUT);
        };
        let (stats, ()) = tokio::join!(pump(&live, &referee, round, 40), produce);

        let sent = referee.sent.lock().unwrap().clone();
        let expected: String = (0..30).map(|piece| format!("piece {piece}. ")).collect();
        assert_eq!(fake.text(Side::Blue), expected);
        let numbers: Vec<u64> = sent.iter().map(|(_, chunk)| chunk.seq).collect();
        assert_eq!(numbers, (1..=numbers.len() as u64).collect::<Vec<_>>());
        for pair in sent.windows(2) {
            assert!(pair[1].0 - pair[0].0 >= TEXT_INTERVAL, "{pair:?}");
        }
        assert!(sent
            .iter()
            .all(|(_, chunk)| chunk.text.chars().count() <= 40));
        // Text that arrives during an interval joins the next chunk.
        assert!(sent.len() < 30, "{} chunks", sent.len());
        assert_eq!(stats.chunks, u32::try_from(sent.len()).unwrap());
        assert_eq!(stats.chars, chars(&expected));
        assert_eq!((stats.failed_chunks, stats.lost_chars), (0, 0));
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_chunk_that_fails_is_skipped_and_the_text_goes_on() {
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());
        let mut referee = Recording::new(&fake);
        referee.fail = vec![2];
        let live = Live::default();

        let produce = async {
            for piece in ["one ", "two ", "three"] {
                RoundSink(&live).text(TextKind::Reasoning, piece);
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            live.close(Instant::now() + TEXT_FLUSH_TIMEOUT);
        };
        let (stats, ()) = tokio::join!(pump(&live, &referee, round, 100), produce);

        assert_eq!(fake.text(Side::Blue), "one three");
        let numbers: Vec<u64> = chunks(&fake).iter().map(|chunk| chunk.seq).collect();
        assert_eq!(numbers, [1, 3]);
        assert_eq!(
            stats,
            TextStats {
                chunks: 2,
                chars: 9,
                failed_chunks: 1,
                lost_chars: 4,
            }
        );
        assert_eq!(live.stopped(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_round_that_already_has_text_of_this_side_gets_the_rest_after_it() {
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());
        let earlier = fake.client(Side::Blue);
        for (seq, text) in [(1, "Before "), (2, "the "), (3, "restart. ")] {
            earlier
                .send_text(
                    round,
                    &TextChunk {
                        seq,
                        text: text.to_owned(),
                    },
                )
                .await
                .unwrap();
        }
        let referee = fake.client(Side::Blue);
        let live = Live::default();

        RoundSink(&live).text(TextKind::Reasoning, "After it.");
        let produce = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            RoundSink(&live).text(TextKind::Reasoning, " More.");
            live.close(Instant::now() + TEXT_FLUSH_TIMEOUT);
        };
        let (stats, ()) = tokio::join!(pump(&live, &referee, round, 100), produce);

        assert_eq!(fake.text(Side::Blue), "Before the restart. After it. More.");
        let numbers: Vec<u64> = chunks(&fake).iter().map(|chunk| chunk.seq).collect();
        assert_eq!(numbers, [1, 2, 3, 1, 4, 5]);
        assert_eq!((stats.chunks, stats.failed_chunks), (2, 0));
        fake.assert_no_violations();
    }

    /// Plays the text of a resumed round after `earlier` chunks of an
    /// earlier session, and returns the referee's text and the numbers of
    /// the chunks it received.
    async fn resumed_after(earlier: &[&str]) -> (String, Vec<u64>) {
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());
        let blue = fake.client(Side::Blue);
        for (seq, text) in (1..).zip(earlier) {
            blue.send_text(
                round,
                &TextChunk {
                    seq,
                    text: (*text).to_owned(),
                },
            )
            .await
            .unwrap();
        }
        let live = Live::resumed();

        RoundSink(&live).text(TextKind::Reasoning, "After it.");
        live.close(Instant::now() + TEXT_FLUSH_TIMEOUT);
        pump(&live, &blue, round, 100).await;

        fake.assert_no_violations();
        let numbers = chunks(&fake).iter().map(|chunk| chunk.seq).collect();
        (fake.text(Side::Blue), numbers)
    }

    #[tokio::test(start_paused = true)]
    async fn a_resumed_round_finds_where_the_numbering_stands_with_a_line_break() {
        // After three chunks: the line break is dropped as already
        // received, and the text goes on after them.
        let (text, numbers) = resumed_after(&["Before ", "the ", "restart."]).await;
        assert_eq!(text, "Before the restart.\n\nAfter it.");
        assert_eq!(numbers, [1, 2, 3, 1, 4]);

        // After one chunk, the line break cannot tell; the second one
        // still separates the two sessions.
        let (text, numbers) = resumed_after(&["Before the restart."]).await;
        assert_eq!(text, "Before the restart.\nAfter it.");
        assert_eq!(numbers, [1, 1, 2]);

        // Without earlier text, the round opens with two line breaks, which
        // the live screen skips.
        let (text, numbers) = resumed_after(&[]).await;
        assert_eq!(text, "\n\nAfter it.");
        assert_eq!(numbers, [1, 2]);
    }

    #[tokio::test(start_paused = true)]
    async fn round_finished_stops_the_text_and_tells_the_round() {
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());
        let referee = fake.client(Side::Blue);
        let live = Live::default();

        RoundSink(&live).text(TextKind::Reasoning, "Sent.");
        let produce = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            fake.finish_round();
            RoundSink(&live).text(TextKind::Reasoning, " Refused.");
            tokio::time::sleep(Duration::from_secs(1)).await;
            RoundSink(&live).text(TextKind::Reasoning, " Never sent.");
            live.wait_stopped().await
        };
        let (stats, stop) = tokio::join!(pump(&live, &referee, round, 100), produce);

        assert_eq!(stop, Stop::RoundFinished);
        assert_eq!(fake.text(Side::Blue), "Sent.");
        assert_eq!(chunks(&fake).len(), 2);
        assert_eq!(stats.chunks, 1);
        // Told once that the round is finished, the pump asked nothing more.
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_of_the_text_is_sent_within_the_flush_timeout_or_dropped() {
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());
        let referee = fake.client(Side::Blue);
        let live = Live::default();

        RoundSink(&live).text(TextKind::Answer, &"x".repeat(250));
        live.close(Instant::now() + Duration::from_millis(250));
        let started = Instant::now();
        let stats = pump(&live, &referee, round, 100).await;

        // Chunks at 0, 100 and 200 ms; nothing is left for the fourth slot.
        assert_eq!(fake.text(Side::Blue).len(), 250);
        assert_eq!(stats.chunks, 3);
        assert!(started.elapsed() <= Duration::from_millis(250));

        let late = Live::default();
        RoundSink(&late).text(TextKind::Answer, &"y".repeat(250));
        late.close(Instant::now() + Duration::from_millis(150));
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());
        let stats = pump(&late, &fake.client(Side::Blue), round, 100).await;
        assert_eq!(stats.chunks, 2);
        assert_eq!(stats.lost_chars, 50);
    }

    #[tokio::test(start_paused = true)]
    async fn a_round_without_text_sends_nothing() {
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());
        let live = Live::default();
        live.close(Instant::now());

        let stats = pump(&live, &fake.client(Side::Blue), round, 100).await;

        assert_eq!(stats, TextStats::default());
        assert!(chunks(&fake).is_empty());
    }
}
