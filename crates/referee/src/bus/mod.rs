//! The event bus: the one way an event enters the live stream.
//!
//! Everything a round produces (phase changes, Red's attack, the agents'
//! reasoning, tool calls and results, SLO samples, scores, usage) is handed
//! to an [`EventBus`]. The bus stores the event in the `events` table, then
//! sends it to the subscribers of `GET /api/live`; a client that connects
//! later, or comes back after a cut, is served the same events from the table
//! ([`LiveStream`]).
//!
//! ```no_run
//! # use common::{EventPayload, Phase, PhaseChange, RoundId, Side, Timestamp};
//! # async fn example(events: referee::bus::EventBus, round_id: RoundId, now: Timestamp)
//! # -> Result<(), referee::bus::PublishError> {
//! let payload = EventPayload::RoundPhase(PhaseChange { phase: Phase::Attack });
//! let stored = events.publish(round_id, now, payload).await?;
//! assert!(stored.seq > 0);
//! events.text(round_id, Side::Blue, "The p95 is above 300 ms. ").await?;
//! # Ok(())
//! # }
//! ```
//!
//! Handlers reach the bus as `state.events`. In tests,
//! [`EventBus::in_memory`] gives the same bus on a [`MemoryEventStore`]: the
//! ordering and the batching are the real ones, only the database is faked,
//! and the store shows what was published and can be made to fail.
//!
//! # Order
//!
//! One task, the writer, owns "append, then send to the subscribers". Every
//! [`publish`](EventBus::publish) and every piece of text goes through its
//! queue, so events are appended one at a time, and each is sent as soon as
//! its append returned: the subscribers get the events in `seq` order, with
//! none missing, however many tasks publish at once. Two events published by
//! the same task keep their order; between two tasks, the first one accepted
//! in the queue comes first.
//!
//! The writer sends the event the store returned, not what the publisher
//! gave: it has the `seq` and the instant as stored, so an event is the same
//! live and replayed.
//!
//! A publish that was accepted is carried out even when its caller stops
//! waiting (a request cancelled by a client that went away): no event is
//! stored without being sent.
//!
//! # Reasoning text
//!
//! [`text`](EventBus::text) takes the deltas of an agent's reasoning, which
//! arrive much faster than a screen should repaint, and
//! [`text_chunk`](EventBus::text_chunk) the numbered chunks of
//! `POST /agents/rounds/{id}/text`, dropping the ones it already has. The
//! writer glues the deltas of one side of one round for
//! [`Settings::text_window`] after the first one, then stores them as a
//! single `agent.text` event: the table, the live stream and a replay all
//! hold the same batched events.
//!
//! The text waiting for a round is stored **before any other event of that
//! round**, so text never comes after the tool call it announced, the phase
//! change that followed it or the end of its round. It is also stored when
//! the bus is [flushed](EventBus::flush) or [stops](EventBus::shutdown). An
//! event holds at most [`Settings::max_text_bytes`] of text; more is cut into
//! several events. Red's reasoning is the exception: it waits for the end of
//! its round.
//!
//! # Red's reasoning is sealed until its round is over
//!
//! Red's model writes its plan (the target, the fault, why), which is the
//! answer sheet of the round, and the stream is public. So Red's text is
//! batched like Blue's, but a batch of a round that is not over is **held**
//! instead of stored. The batches held for a round are stored at its end,
//! right before the event that ends it (`round.phase` to `finished`, or
//! `round.finished`, whichever comes first), in order, each dated when its
//! text began. Red's text that comes after that is stored as it comes.
//!
//! - Nothing of Red's reasoning is in the table or on the stream while its
//!   round is played. A held event takes its `seq` when it is stored, so the
//!   stream has no hole and a client needs no special case: the web client
//!   reveals Red's text when the round is finished, and it is all there.
//! - Red's `agent.text` events of a round come together at its end, after
//!   events that happened later: their `at`, not their `seq`, says when Red
//!   wrote them.
//! - The bus learns that a round is over from the event that ends it, or
//!   from another round that opens: rounds are played one at a time, so a
//!   round whose end could not be stored gives back its text before the next
//!   round opens. A round it knows nothing about (the one being played when
//!   the referee restarted) is not over.
//! - A [flush](EventBus::flush) leaves it held. When the bus stops, what is
//!   held is dropped and logged: storing it would show it before its round
//!   is over, and the restarted referee resumes that round.
//! - At most [`Settings::max_sealed_bytes`] is held per round; the rest is
//!   dropped and logged.
//!
//! # When the database is down
//!
//! - [`publish`](EventBus::publish) returns [`PublishError::Store`] (after
//!   the 5 s the pool waits for a connection) or [`PublishError::Timeout`].
//!   Nothing was sent to the subscribers, and the next event that is stored
//!   takes the next `seq`: a failure leaves no hole. The publisher decides
//!   whether to retry or to fail its own request.
//! - Text is accepted without an answer from the database. A batch that
//!   cannot be stored is **dropped** and logged, Red's held batches
//!   included: keeping it would either put it after later events or hold
//!   them back, and the reasoning is the one thing a round can lose without
//!   changing its outcome.
//! - Publishers wait their turn behind the append in progress; the queue
//!   holds 256 requests, then callers wait to enter it.
//! - After a [`PublishError::Timeout`] the event may have been stored. It was
//!   not sent then, and subscribers get it from the table with the next
//!   event (see [`LiveStream`]); a publisher that retries may store it twice.
//!
//! # Bounds
//!
//! | What | Bound | Setting |
//! | --- | --- | --- |
//! | Events kept in memory for the subscribers, shared by all of them | 1024 | [`Settings::broadcast_capacity`] |
//! | Events read from the table at a time, per connection | 256 | [`Settings::replay_page`] |
//! | Text in one `agent.text` event | 16 KiB | [`Settings::max_text_bytes`] |
//! | Red's reasoning held for one round | 1 MiB | [`Settings::max_sealed_bytes`] |
//! | Rounds whose chunk numbers are kept | 8 | |
//! | Requests waiting for the writer | 256 | |
//! | One append, one read of the table | 10 s | [`Settings::store_timeout`] |
//!
//! # Secrecy
//!
//! The stream carries Red's attack in clear and is for spectators only
//! ([`common::Event`]); Red's reasoning only reaches it once its round is
//! over (above). The bus has no notion of who subscribes: nothing that
//! serves an agent may hold a [`LiveStream`] or a subscription. What an agent
//! endpoint needs from the stream is to be woken up when the round or its
//! phase changes (`docs/agent-api.md`, `GET /agents/rounds/current`):
//! [`EventBus::round_changes`] says that, and nothing else.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use common::{AgentText, Event, EventPayload, Phase, PhaseChange, RoundId, Side, Timestamp};
use tokio::sync::{broadcast, mpsc, oneshot, watch, Mutex};
use tokio::time::Instant;

use crate::db::DbError;

mod chunks;
mod sealed;
mod store;
mod stream;
#[cfg(test)]
pub(crate) mod testing;
mod text;

use self::chunks::ChunkNumbers;
use self::sealed::{Hold, SealedText};
pub use self::store::{EventStore, MemoryEventStore, PgEventStore};
pub use self::stream::{LiveStream, OpenError, OPEN_FRAME, PING_FRAME};
use self::text::{Batch, TextBatches};

/// How long the text of one side is collected before it becomes an event:
/// the 100 ms of the roadmap.
pub const DEFAULT_TEXT_WINDOW: Duration = Duration::from_millis(100);

/// Most text one `agent.text` event holds.
pub const MAX_TEXT_EVENT_BYTES: usize = 16 * 1024;

/// Most of Red's reasoning held for one round until the round is over: far
/// more than Red's agent writes in its turn, thinking included.
pub const MAX_SEALED_TEXT_BYTES: usize = 1024 * 1024;

/// Events the subscribers can be late by before they are served from the
/// table again.
pub const BROADCAST_CAPACITY: usize = 1024;

/// Events a connection reads from the table at a time.
pub const REPLAY_PAGE: u32 = 256;

/// How often an open stream sends a heartbeat: `PING_INTERVAL_MS` of the web
/// client (`web/src/live/contract.ts`).
pub const PING_INTERVAL: Duration = Duration::from_secs(15);

/// How long the bus waits for one append or one read of the table.
pub const STORE_TIMEOUT: Duration = Duration::from_secs(10);

/// Requests that can wait for the writer.
const COMMAND_QUEUE: usize = 256;

/// The tunables of the bus and of the streams it serves.
///
/// Only the text window comes from the environment
/// ([`Config::text_batch_window`](crate::Config)); the others are the
/// constants of this module, and tests shrink them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// How long text is collected after the first delta of a batch. Zero
    /// stores every delta as soon as the writer sees it.
    pub text_window: Duration,
    /// Most text one `agent.text` event holds, in bytes.
    pub max_text_bytes: usize,
    /// Most of Red's reasoning held for one round until the round is over,
    /// in bytes. What comes beyond it is dropped.
    pub max_sealed_bytes: usize,
    /// Events kept for the subscribers. A subscriber that is late by more
    /// reads what it missed from the table. At least 1.
    pub broadcast_capacity: usize,
    /// Events a connection reads from the table at a time. At least 1.
    pub replay_page: u32,
    /// How often an open stream sends a heartbeat. At least 1 ms.
    pub ping_interval: Duration,
    /// How long one append or one read of the table may take.
    pub store_timeout: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            text_window: DEFAULT_TEXT_WINDOW,
            max_text_bytes: MAX_TEXT_EVENT_BYTES,
            max_sealed_bytes: MAX_SEALED_TEXT_BYTES,
            broadcast_capacity: BROADCAST_CAPACITY,
            replay_page: REPLAY_PAGE,
            ping_interval: PING_INTERVAL,
            store_timeout: STORE_TIMEOUT,
        }
    }
}

impl Settings {
    /// The same settings with the values the channels refuse replaced by the
    /// smallest ones they accept.
    fn usable(self) -> Self {
        Self {
            broadcast_capacity: self.broadcast_capacity.max(1),
            replay_page: self.replay_page.max(1),
            ping_interval: self.ping_interval.max(Duration::from_millis(1)),
            ..self
        }
    }
}

/// Why an event was not published.
#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    /// The store refused the event or could not be reached. Nothing was
    /// stored and nothing was sent.
    #[error("the event could not be stored")]
    Store(#[from] DbError),
    /// The store did not answer in time. The event was not sent; it may have
    /// been stored.
    #[error("the event store did not answer within {} s", .0.as_secs())]
    Timeout(Duration),
    /// The bus was stopped: the referee is shutting down.
    #[error("the event bus is stopped")]
    Closed,
}

/// What publishers and the live endpoint share. Cheap to clone: every clone
/// is the same bus.
#[derive(Clone)]
pub struct EventBus {
    inner: Arc<Inner>,
}

struct Inner {
    commands: mpsc::Sender<Command>,
    live: broadcast::Sender<Arc<Event>>,
    /// `true` once the open streams must end.
    closing: watch::Sender<bool>,
    /// `seq` of the newest event that opened a round or changed its phase.
    round_changed: watch::Sender<u64>,
    store: Arc<dyn EventStore>,
    settings: Settings,
    /// Times a stream went back to the table after it started following the
    /// subscribers' channel.
    refills: Arc<AtomicU64>,
    /// The numbers of the chunks accepted by [`EventBus::text_chunk`]. Held
    /// while a chunk is checked and handed to the writer, so that the chunks
    /// reach it in the order they were accepted.
    chunks: Mutex<ChunkNumbers>,
}

enum Command {
    Publish {
        round_id: RoundId,
        at: Timestamp,
        payload: EventPayload,
        reply: oneshot::Sender<Result<Event, PublishError>>,
    },
    Text {
        round_id: RoundId,
        side: Side,
        text: String,
    },
    Flush {
        reply: oneshot::Sender<Result<(), PublishError>>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

impl EventBus {
    /// Starts a bus on `store`. Must be called from within a Tokio runtime:
    /// the writer is a task of it.
    ///
    /// The writer runs until [`shutdown`](Self::shutdown), or until the last
    /// clone of the bus is dropped; either way it first stores the text that
    /// is waiting.
    pub fn start(store: Arc<dyn EventStore>, settings: Settings) -> Self {
        let settings = settings.usable();
        let (commands, queue) = mpsc::channel(COMMAND_QUEUE);
        let (live, _) = broadcast::channel(settings.broadcast_capacity);
        let (closing, _) = watch::channel(false);
        let (round_changed, _) = watch::channel(0);

        tokio::spawn(
            Writer {
                store: Arc::clone(&store),
                live: live.clone(),
                round_changed: round_changed.clone(),
                queue,
                text: TextBatches::new(settings.text_window, settings.max_text_bytes),
                sealed: SealedText::new(settings.max_sealed_bytes),
                store_timeout: settings.store_timeout,
            }
            .run(),
        );

        Self {
            inner: Arc::new(Inner {
                commands,
                live,
                closing,
                round_changed,
                store,
                settings,
                refills: Arc::new(AtomicU64::new(0)),
                chunks: Mutex::new(ChunkNumbers::default()),
            }),
        }
    }

    /// A bus that keeps its events in memory, with the default settings, and
    /// its store: the fake for the tests of whatever publishes.
    ///
    /// ```
    /// # use common::{EventPayload, Phase, PhaseChange, RoundId};
    /// # use referee::bus::EventBus;
    /// # tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
    /// # let (round_id, now) = (RoundId(Default::default()), Default::default());
    /// let (events, store) = EventBus::in_memory();
    /// let payload = EventPayload::RoundPhase(PhaseChange { phase: Phase::Attack });
    /// let stored = events.publish(round_id, now, payload).await.unwrap();
    /// assert_eq!(store.events(), [stored]);
    /// # });
    /// ```
    pub fn in_memory() -> (Self, Arc<MemoryEventStore>) {
        Self::in_memory_with(Settings::default())
    }

    /// [`in_memory`](Self::in_memory) with other settings.
    pub fn in_memory_with(settings: Settings) -> (Self, Arc<MemoryEventStore>) {
        let store = Arc::new(MemoryEventStore::new());
        let bus = Self::start(Arc::clone(&store) as Arc<dyn EventStore>, settings);
        (bus, store)
    }

    /// Stores an event of `round_id` that happened at `at`, sends it to the
    /// subscribers and returns it as stored, with its `seq`.
    ///
    /// The text waiting for the round is stored first, and so is Red's
    /// held reasoning when the event ends the round, or when it opens
    /// another one. On an error nothing was sent; see the module
    /// documentation for what each error means.
    ///
    /// Reasoning goes through [`text`](Self::text) and
    /// [`text_chunk`](Self::text_chunk). An `agent.text` payload given here
    /// is stored as it is, as an event of its own, and is not sealed: never
    /// publish Red's reasoning this way.
    pub async fn publish(
        &self,
        round_id: RoundId,
        at: Timestamp,
        payload: EventPayload,
    ) -> Result<Event, PublishError> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Publish {
            round_id,
            at,
            payload,
            reply,
        })
        .await?;
        answer.await.map_err(|_| PublishError::Closed)?
    }

    /// Adds `delta` to the reasoning of `side` in `round_id`.
    ///
    /// Returns once the delta is accepted, not once it is stored: it becomes
    /// part of an `agent.text` event when its window ends, or sooner when
    /// another event of the round is published; Red's is then held until
    /// the round is over. An empty delta is ignored, and the character
    /// U+0000, which the database cannot hold, is removed.
    pub async fn text(
        &self,
        round_id: RoundId,
        side: Side,
        delta: &str,
    ) -> Result<(), PublishError> {
        let text = delta.replace('\0', "");
        if text.is_empty() {
            return Ok(());
        }
        self.send(Command::Text {
            round_id,
            side,
            text,
        })
        .await
    }

    /// Adds chunk number `seq` of the reasoning of `side` in `round_id`: the
    /// body of `POST /agents/rounds/{id}/text`. Returns the highest number
    /// accepted from `side` in the round, this chunk's included.
    ///
    /// A chunk numbered above every chunk accepted so far is new, whatever
    /// the distance (a chunk its agent gave up on leaves a gap): its text
    /// goes to [`text`](Self::text). Any other chunk was sent twice or comes
    /// too late, and is dropped. A chunk is checked and handed to the writer
    /// in one step, so the text of two chunks sent at once is taken in the
    /// order of their numbers.
    ///
    /// The numbers are kept in memory, for the most recent rounds: after a
    /// restart, the next chunk of a round is new whatever its number.
    pub async fn text_chunk(
        &self,
        round_id: RoundId,
        side: Side,
        seq: u64,
        text: &str,
    ) -> Result<u64, PublishError> {
        let mut numbers = self.inner.chunks.lock().await;
        if !numbers.is_new(round_id, side, seq) {
            let last = numbers.last(round_id, side);
            tracing::debug!(
                round_id = %round_id,
                side = side.as_str(),
                seq,
                last_seq = last,
                "a chunk of text already received was dropped"
            );
            return Ok(last);
        }
        self.text(round_id, side, text).await?;
        numbers.accept(round_id, side, seq);
        Ok(seq)
    }

    /// Stores the text that is waiting, of every round, without waiting for
    /// the windows to end; Red's reasoning of a round that is not over stays
    /// held. Returns the first failure; the batches that could not be stored
    /// are dropped.
    pub async fn flush(&self) -> Result<(), PublishError> {
        let (reply, answer) = oneshot::channel();
        self.send(Command::Flush { reply }).await?;
        answer.await.map_err(|_| PublishError::Closed)?
    }

    /// Subscribes to the events published from now on, in `seq` order.
    ///
    /// A receiver that falls behind by more than
    /// [`Settings::broadcast_capacity`] events gets
    /// [`RecvError::Lagged`](broadcast::error::RecvError::Lagged) and has
    /// lost the oldest ones; [`open_stream`](Self::open_stream) is the
    /// subscription that reads them back from the table.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Event>> {
        self.inner.live.subscribe()
    }

    /// A value that changes every time a round is opened, enters another
    /// phase or finishes: the `seq` of the newest `round.opened`,
    /// `round.phase` or `round.finished` event this bus stored, `0` before
    /// the first one.
    ///
    /// It is a signal to look at the state again, for code that waits for a
    /// round to move without being allowed to read the stream: the endpoints
    /// of the agents. It says nothing of what happened, and not every value
    /// is seen: a receiver that was busy finds the newest one.
    ///
    /// ```
    /// # async fn example(events: referee::bus::EventBus) {
    /// let mut changes = events.round_changes();
    /// // Read the state of the round, answer if it moved; otherwise:
    /// let _ = changes.changed().await;
    /// # }
    /// ```
    #[must_use]
    pub fn round_changes(&self) -> watch::Receiver<u64> {
        // A new receiver has seen the current value: it waits for the next.
        self.inner.round_changed.subscribe()
    }

    /// Ends every open [`LiveStream`], and refuses new ones.
    ///
    /// Call it when the process is asked to stop: an open stream is a
    /// request in flight that would never finish, and the graceful shutdown
    /// of the server waits for those. Publishing still works afterwards.
    pub fn close_streams(&self) {
        self.inner.closing.send_replace(true);
    }

    /// Stops the bus: ends the open streams, stores the text that is waiting
    /// and stops the writer. Red's reasoning held for a round that is not
    /// over is dropped, never stored. Later calls to
    /// [`publish`](Self::publish) and [`text`](Self::text) return
    /// [`PublishError::Closed`].
    pub async fn shutdown(&self) {
        self.close_streams();
        let (reply, stopped) = oneshot::channel();
        if self.send(Command::Shutdown { reply }).await.is_ok() {
            // An error means the writer is gone, which is what was asked.
            let _ = stopped.await;
        }
    }

    /// The settings the bus runs with.
    #[must_use]
    pub fn settings(&self) -> Settings {
        self.inner.settings
    }

    /// How many times a stream had to read the table again after it had
    /// caught up: it was too slow for the subscribers' channel, or an event
    /// reached the table without going through this bus.
    #[must_use]
    pub fn refills(&self) -> u64 {
        self.inner.refills.load(Ordering::Relaxed)
    }

    async fn send(&self, command: Command) -> Result<(), PublishError> {
        self.inner
            .commands
            .send(command)
            .await
            .map_err(|_| PublishError::Closed)
    }
}

impl std::fmt::Debug for EventBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventBus")
            .field("settings", &self.inner.settings)
            .finish_non_exhaustive()
    }
}

/// The task that appends and sends, one event at a time.
struct Writer {
    store: Arc<dyn EventStore>,
    live: broadcast::Sender<Arc<Event>>,
    round_changed: watch::Sender<u64>,
    queue: mpsc::Receiver<Command>,
    text: TextBatches,
    /// Red's batches of the rounds that are not over.
    sealed: SealedText,
    store_timeout: Duration,
}

/// What the writer does next.
enum Step {
    /// The window of at least one batch has ended.
    TextDue,
    Command(Command),
    /// Every clone of the bus is gone.
    Abandoned,
}

impl Writer {
    async fn run(mut self) {
        loop {
            match self.next_step().await {
                Step::TextDue => {
                    let due = self.text.take_due(Instant::now());
                    // A failure is logged where it happens, here and below.
                    let _ = self.store_text(due).await;
                }
                Step::Command(Command::Publish {
                    round_id,
                    at,
                    payload,
                    reply,
                }) => {
                    // Red's held text is older than what waits for a window.
                    let mut waiting = self.unsealed_by(round_id, &payload);
                    waiting.extend(self.text.take_round(round_id));
                    let _ = self.store_text(waiting).await;
                    let result = self.append(round_id, at, payload).await;
                    // The publisher may have stopped waiting.
                    let _ = reply.send(result);
                }
                Step::Command(Command::Text {
                    round_id,
                    side,
                    text,
                }) => {
                    let full = self.text.push(round_id, side, &text, Instant::now(), now());
                    let _ = self.store_text(full).await;
                }
                Step::Command(Command::Flush { reply }) => {
                    let waiting = self.text.take_all();
                    let _ = reply.send(self.store_text(waiting).await);
                }
                Step::Command(Command::Shutdown { reply }) => {
                    let waiting = self.text.take_all();
                    let _ = self.store_text(waiting).await;
                    self.drop_sealed();
                    let _ = reply.send(());
                    return;
                }
                Step::Abandoned => {
                    let waiting = self.text.take_all();
                    let _ = self.store_text(waiting).await;
                    self.drop_sealed();
                    return;
                }
            }
        }
    }

    /// The held batches that storing `payload` for `round_id` unseals: those
    /// of the round when the event ends it, those of the rounds before it
    /// when the event opens it. They come first, in order.
    fn unsealed_by(&mut self, round_id: RoundId, payload: &EventPayload) -> Vec<Batch> {
        match payload {
            EventPayload::RoundOpened(_) => self.sealed.round_opened(round_id),
            EventPayload::RoundPhase(PhaseChange {
                phase: Phase::Finished,
            })
            | EventPayload::RoundFinished(_) => self.sealed.round_finished(round_id),
            _ => Vec::new(),
        }
    }

    /// Holds a batch of Red's reasoning until its round is over.
    fn seal(&mut self, batch: Batch) {
        let (round_id, bytes) = (batch.round_id, batch.text.len());
        if let Hold::Dropped { first: true } = self.sealed.hold(batch) {
            tracing::warn!(
                round_id = %round_id,
                bytes,
                max_bytes = self.sealed.max_bytes(),
                "Red's reasoning of the round is longer than what is held until the round \
                 is over: the rest of it is lost"
            );
        }
    }

    /// Drops the reasoning still held, for a writer that stops: it can only
    /// be stored once its round is over, which this writer will not see.
    fn drop_sealed(&mut self) {
        for held in self.sealed.discard() {
            tracing::warn!(
                round_id = %held.round_id,
                bytes = held.bytes,
                "Red's reasoning of a round that is not over is lost: the bus stopped, and \
                 it is never stored before its round is over"
            );
        }
    }

    async fn next_step(&mut self) -> Step {
        let due = self.text.next_due();
        tokio::select! {
            // Text that is due goes first: a steady flow of requests must
            // not keep it waiting.
            biased;
            () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                Step::TextDue
            }
            command = self.queue.recv() => command.map_or(Step::Abandoned, Step::Command),
        }
    }

    /// Stores each batch as one `agent.text` event, but holds Red's batches
    /// of a round that is not over. A batch that cannot be stored is
    /// dropped; the first failure is returned.
    async fn store_text(&mut self, batches: Vec<Batch>) -> Result<(), PublishError> {
        let mut first_failure = Ok(());
        for batch in batches {
            if self.sealed.seals(batch.round_id, batch.side) {
                self.seal(batch);
                continue;
            }
            let bytes = batch.text.len();
            let payload = EventPayload::AgentText(AgentText {
                side: batch.side,
                text: batch.text,
            });
            if let Err(error) = self.append(batch.round_id, batch.at, payload).await {
                tracing::error!(
                    round_id = %batch.round_id,
                    side = batch.side.as_str(),
                    bytes,
                    error = %error,
                    cause = ?std::error::Error::source(&error).map(ToString::to_string),
                    "reasoning text could not be stored and is lost"
                );
                if first_failure.is_ok() {
                    first_failure = Err(error);
                }
            }
        }
        first_failure
    }

    /// Appends one event, then sends it to the subscribers.
    async fn append(
        &self,
        round_id: RoundId,
        at: Timestamp,
        payload: EventPayload,
    ) -> Result<Event, PublishError> {
        let appended = self.store.append(round_id, at, payload);
        let event = tokio::time::timeout(self.store_timeout, appended)
            .await
            .map_err(|_| PublishError::Timeout(self.store_timeout))??;
        // Sent once the append has returned, so the event is committed, and
        // by the only task that appends, so in `seq` order. Without a
        // subscriber the send fails, and the event is in the table for
        // whoever connects next.
        let _ = self.live.send(Arc::new(event.clone()));
        if matches!(
            event.payload,
            EventPayload::RoundOpened(_)
                | EventPayload::RoundPhase(_)
                | EventPayload::RoundFinished(_)
        ) {
            self.round_changed.send_replace(event.seq);
        }
        Ok(event)
    }
}

/// The current instant, for the text the bus dates itself.
fn now() -> Timestamp {
    Timestamp::from(SystemTime::now())
}

#[cfg(test)]
mod tests {
    use common::{Phase, PhaseChange};
    use tokio::sync::broadcast::error::TryRecvError;
    use tokio::time::{sleep, timeout};

    use super::testing::{at, phase, round_id, text, tool_call};
    use super::*;

    const DEADLINE: Duration = Duration::from_secs(10);

    /// What a subscriber has received so far, as `(seq, text)` for the text
    /// events and `(seq, type)` for the others.
    fn drain(subscriber: &mut broadcast::Receiver<Arc<Event>>) -> Vec<(u64, String)> {
        let mut received = Vec::new();
        loop {
            match subscriber.try_recv() {
                Ok(event) => received.push(label(&event)),
                Err(TryRecvError::Empty | TryRecvError::Closed) => return received,
                Err(TryRecvError::Lagged(missed)) => panic!("the subscriber lost {missed} events"),
            }
        }
    }

    fn label(event: &Event) -> (u64, String) {
        match &event.payload {
            EventPayload::AgentText(text) => {
                (event.seq, format!("{}:{}", text.side.as_str(), text.text))
            }
            other => (event.seq, other.name().to_owned()),
        }
    }

    fn labels(events: &[Event]) -> Vec<(u64, String)> {
        events.iter().map(label).collect()
    }

    fn expected(labels: &[(u64, &str)]) -> Vec<(u64, String)> {
        labels
            .iter()
            .map(|(seq, label)| (*seq, (*label).to_owned()))
            .collect()
    }

    #[tokio::test]
    async fn publish_stores_then_sends_the_stored_event_and_returns_it() {
        let (bus, store) = EventBus::in_memory();
        let mut subscriber = bus.subscribe();
        // More digits than the store keeps.
        let instant = at("2026-12-07T14:45:08.123456789Z");

        let stored = bus
            .publish(round_id(1), instant, phase(Phase::Attack))
            .await
            .unwrap();

        assert_eq!(
            stored,
            Event {
                seq: 1,
                at: at("2026-12-07T14:45:08.123456Z"),
                round_id: round_id(1),
                payload: EventPayload::RoundPhase(PhaseChange {
                    phase: Phase::Attack
                }),
            }
        );
        // The subscriber sees what was stored, not what was given.
        assert_eq!(*subscriber.try_recv().unwrap(), stored);
        assert_eq!(store.events(), [stored]);
    }

    #[tokio::test(start_paused = true)]
    async fn round_changes_wakes_up_when_a_round_opens_moves_or_finishes_and_only_then() {
        let (bus, store) = EventBus::in_memory();
        let instant = at("2026-12-07T14:45:08Z");
        let mut changes = bus.round_changes();
        assert_eq!(*changes.borrow_and_update(), 0);

        // Nothing of this moves a round.
        bus.text(round_id(1), Side::Blue, "thinking").await.unwrap();
        bus.publish(round_id(1), instant, tool_call(Side::Blue))
            .await
            .unwrap();
        store.set_available(false);
        let refused = bus
            .publish(round_id(1), instant, phase(Phase::Attack))
            .await;
        assert!(refused.is_err());
        store.set_available(true);
        assert!(!changes.has_changed().unwrap());
        let waiting = timeout(Duration::from_secs(60), changes.changed()).await;
        assert!(waiting.is_err(), "woken up for nothing");

        for (payload, seq) in [
            (testing::opened(1), 3),
            (phase(Phase::Attack), 4),
            (testing::finished(1), 5),
        ] {
            bus.publish(round_id(1), instant, payload).await.unwrap();

            timeout(DEADLINE, changes.changed()).await.unwrap().unwrap();
            assert_eq!(*changes.borrow_and_update(), seq);
        }

        // A receiver taken now is not woken up for the past.
        let mut late = bus.round_changes();
        assert_eq!(*late.borrow(), 5);
        assert!(!late.has_changed().unwrap());
        bus.publish(round_id(2), instant, testing::opened(2))
            .await
            .unwrap();
        timeout(DEADLINE, late.changed()).await.unwrap().unwrap();
        assert_eq!(*late.borrow(), 6);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_publishers_are_stored_and_sent_in_the_same_gapless_order() {
        const PUBLISHERS: u32 = 8;
        const EACH: u32 = 150;
        let (bus, store) = EventBus::in_memory_with(Settings {
            broadcast_capacity: 4096,
            ..Settings::default()
        });
        let mut subscriber = bus.subscribe();

        let publishers: Vec<_> = (0..PUBLISHERS)
            .map(|publisher| {
                let bus = bus.clone();
                tokio::spawn(async move {
                    let mut seqs = Vec::new();
                    for n in 0..EACH {
                        let payload = text(Side::Blue, &format!("{publisher}/{n}"));
                        let event = if n % 3 == 0 {
                            // Text takes the same queue as everything else.
                            bus.text(round_id(publisher), Side::Blue, "thinking")
                                .await
                                .unwrap();
                            bus.publish(round_id(publisher), at("2026-12-07T14:45:08Z"), payload)
                                .await
                        } else {
                            bus.publish(round_id(publisher), at("2026-12-07T14:45:08Z"), payload)
                                .await
                        };
                        seqs.push(event.unwrap().seq);
                        tokio::task::yield_now().await;
                    }
                    seqs
                })
            })
            .collect();
        for publisher in publishers {
            let seqs = timeout(DEADLINE, publisher).await.unwrap().unwrap();
            // One publisher sees its own events in the order it sent them.
            assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]), "{seqs:?}");
        }

        let stored = store.events();
        let total = u64::from(PUBLISHERS * EACH + PUBLISHERS * EACH.div_ceil(3));
        assert_eq!(stored.len() as u64, total);
        let mut received = Vec::new();
        while let Ok(event) = subscriber.try_recv() {
            received.push((*event).clone());
        }
        let seqs: Vec<u64> = received.iter().map(|event| event.seq).collect();
        assert_eq!(seqs, (1..=total).collect::<Vec<_>>());
        assert_eq!(received, stored);
    }

    #[tokio::test(start_paused = true)]
    async fn text_deltas_of_a_window_become_one_event() {
        let (bus, store) = EventBus::in_memory();
        let mut subscriber = bus.subscribe();

        bus.text(round_id(1), Side::Blue, "The p95 ").await.unwrap();
        sleep(Duration::from_millis(40)).await;
        bus.text(round_id(1), Side::Blue, "is above ")
            .await
            .unwrap();
        sleep(Duration::from_millis(40)).await;
        bus.text(round_id(1), Side::Blue, "300 ms.").await.unwrap();

        // 99 ms after the first delta: still collecting.
        sleep(Duration::from_millis(19)).await;
        assert!(store.events().is_empty());
        assert!(drain(&mut subscriber).is_empty());

        sleep(Duration::from_millis(2)).await;
        let stored = store.events();
        assert_eq!(
            labels(&stored),
            expected(&[(1, "blue:The p95 is above 300 ms.")])
        );
        assert_eq!(stored[0].round_id, round_id(1));
        assert_eq!(drain(&mut subscriber), labels(&stored));

        // The next delta opens a new window.
        bus.text(round_id(1), Side::Blue, " Which service?")
            .await
            .unwrap();
        sleep(Duration::from_millis(99)).await;
        assert_eq!(store.events().len(), 1);
        sleep(Duration::from_millis(2)).await;
        assert_eq!(
            labels(&store.events()[1..]),
            expected(&[(2, "blue: Which service?")])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn each_side_and_each_round_is_batched_on_its_own() {
        let (bus, store) = EventBus::in_memory();

        bus.text(round_id(1), Side::Blue, "blue ").await.unwrap();
        sleep(Duration::from_millis(50)).await;
        bus.text(round_id(1), Side::Red, "red ").await.unwrap();
        bus.text(round_id(2), Side::Blue, "other round")
            .await
            .unwrap();
        bus.text(round_id(1), Side::Blue, "again").await.unwrap();

        sleep(Duration::from_millis(51)).await;
        assert_eq!(labels(&store.events()), expected(&[(1, "blue:blue again")]));
        sleep(Duration::from_millis(50)).await;
        // Red's batch is held until its round is over.
        let stored = store.events();
        assert_eq!(
            labels(&stored),
            expected(&[(1, "blue:blue again"), (2, "blue:other round")])
        );
        assert_eq!(stored[1].round_id, round_id(2));
        bus.publish(
            round_id(1),
            at("2026-12-07T14:45:08Z"),
            phase(Phase::Finished),
        )
        .await
        .unwrap();
        assert_eq!(
            labels(&store.events()[2..]),
            expected(&[(3, "red:red "), (4, "round.phase")])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_text_of_a_round_is_stored_before_any_other_event_of_that_round() {
        let (bus, store) = EventBus::in_memory();
        let mut subscriber = bus.subscribe();
        let instant = at("2026-12-07T14:45:08Z");

        bus.text(round_id(1), Side::Blue, "I will list ")
            .await
            .unwrap();
        bus.text(round_id(1), Side::Red, "Blue is slow.")
            .await
            .unwrap();
        bus.text(round_id(2), Side::Blue, "another round")
            .await
            .unwrap();
        bus.text(round_id(1), Side::Blue, "the pods.")
            .await
            .unwrap();
        // No time has passed: only the tool call makes the text come out.
        let call = bus
            .publish(round_id(1), instant, tool_call(Side::Blue))
            .await
            .unwrap();

        // Red's reasoning waits for the end of its round.
        assert_eq!(call.seq, 2);
        let now = expected(&[(1, "blue:I will list the pods."), (2, "tool.call")]);
        assert_eq!(labels(&store.events()), now);
        assert_eq!(drain(&mut subscriber), now);

        // The text of the other round still waits for its own window.
        sleep(Duration::from_millis(101)).await;
        assert_eq!(
            labels(&store.events()[2..]),
            expected(&[(3, "blue:another round")])
        );
    }

    // --- Red's reasoning ----------------------------------------------------

    fn is_red_text(event: &Event) -> bool {
        matches!(&event.payload, EventPayload::AgentText(text) if text.side == Side::Red)
    }

    #[tokio::test(start_paused = true)]
    async fn red_reasoning_is_held_until_its_round_ends_then_stored_right_before_the_end() {
        let (bus, store) = EventBus::in_memory();
        let mut subscriber = bus.subscribe();
        let instant = at("2026-12-07T14:45:08Z");
        bus.publish(round_id(1), instant, testing::opened(1))
            .await
            .unwrap();

        bus.text(round_id(1), Side::Red, "I attack ").await.unwrap();
        // Its window ends: held, not stored.
        sleep(Duration::from_millis(150)).await;
        bus.text(round_id(1), Side::Red, "the notifier.")
            .await
            .unwrap();
        bus.text(round_id(1), Side::Blue, "Watching.")
            .await
            .unwrap();
        // Takes the text of the round out: Red's is held.
        bus.publish(round_id(1), instant, tool_call(Side::Blue))
            .await
            .unwrap();
        bus.publish(round_id(1), instant, phase(Phase::InProgress))
            .await
            .unwrap();
        sleep(Duration::from_secs(60)).await;
        bus.flush().await.unwrap();

        let played = expected(&[
            (1, "round.opened"),
            (2, "blue:Watching."),
            (3, "tool.call"),
            (4, "round.phase"),
        ]);
        assert_eq!(labels(&store.events()), played);
        assert_eq!(drain(&mut subscriber), played);

        bus.publish(round_id(1), instant, phase(Phase::Finished))
            .await
            .unwrap();
        bus.publish(round_id(1), instant, testing::finished(1))
            .await
            .unwrap();

        let end = expected(&[
            (5, "red:I attack "),
            (6, "red:the notifier."),
            (7, "round.phase"),
            (8, "round.finished"),
        ]);
        let stored = store.events();
        assert_eq!(labels(&stored[4..]), end);
        assert!(stored[4..6]
            .iter()
            .all(|event| event.round_id == round_id(1)));
        assert_eq!(drain(&mut subscriber), end);
    }

    #[tokio::test]
    async fn held_reasoning_is_dated_when_it_was_written() {
        let (bus, store) = EventBus::in_memory_with(Settings {
            text_window: Duration::from_millis(5),
            ..Settings::default()
        });
        let before = now();

        bus.text(round_id(1), Side::Red, "written early")
            .await
            .unwrap();
        sleep(Duration::from_millis(50)).await;
        let written = now();
        sleep(Duration::from_millis(50)).await;
        let end = bus
            .publish(round_id(1), now(), phase(Phase::Finished))
            .await
            .unwrap();

        let stored = store.events();
        assert!(is_red_text(&stored[0]));
        // The store keeps microseconds.
        assert!(stored[0].at >= before - chrono::TimeDelta::microseconds(1));
        assert!(stored[0].at < written);
        assert!(stored[0].at < end.at);
        assert_eq!(stored[1], end);
    }

    #[tokio::test(start_paused = true)]
    async fn round_finished_alone_also_ends_the_round() {
        let (bus, store) = EventBus::in_memory();
        let instant = at("2026-12-07T14:45:08Z");

        bus.text(round_id(1), Side::Red, "held").await.unwrap();
        bus.flush().await.unwrap();
        assert!(store.events().is_empty());
        bus.publish(round_id(1), instant, testing::finished(1))
            .await
            .unwrap();

        assert_eq!(
            labels(&store.events()),
            expected(&[(1, "red:held"), (2, "round.finished")])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn red_text_that_comes_after_its_round_ended_is_stored_as_it_comes() {
        let (bus, store) = EventBus::in_memory();
        let instant = at("2026-12-07T14:45:08Z");
        bus.publish(round_id(1), instant, phase(Phase::Finished))
            .await
            .unwrap();

        bus.text(round_id(1), Side::Red, "Too late to be a secret.")
            .await
            .unwrap();
        sleep(Duration::from_millis(101)).await;

        assert_eq!(
            labels(&store.events()),
            expected(&[(1, "round.phase"), (2, "red:Too late to be a secret.")])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_round_that_opens_gives_back_the_reasoning_held_for_the_rounds_before_it() {
        let (bus, store) = EventBus::in_memory();
        let instant = at("2026-12-07T14:45:08Z");
        bus.publish(round_id(1), instant, testing::opened(1))
            .await
            .unwrap();
        // The end of round 1 never reaches the bus (it could not be stored).
        bus.text(round_id(1), Side::Red, "round one").await.unwrap();
        bus.flush().await.unwrap();
        assert_eq!(store.events().len(), 1);

        bus.publish(round_id(2), instant, testing::opened(2))
            .await
            .unwrap();
        bus.text(round_id(2), Side::Red, "round two").await.unwrap();
        bus.flush().await.unwrap();

        let stored = store.events();
        assert_eq!(
            labels(&stored),
            expected(&[
                (1, "round.opened"),
                (2, "red:round one"),
                (3, "round.opened")
            ])
        );
        assert_eq!(stored[1].round_id, round_id(1));
        // Round 2 is played: its reasoning is held.
        assert!(!stored
            .iter()
            .any(|event| event.round_id == round_id(2) && is_red_text(event)));
    }

    #[tokio::test(start_paused = true)]
    async fn reasoning_still_held_when_the_bus_stops_is_never_stored() {
        for stop in ["shutdown", "drop"] {
            let (bus, store) = EventBus::in_memory();
            bus.text(round_id(1), Side::Red, "secret").await.unwrap();
            sleep(Duration::from_millis(101)).await;
            bus.text(round_id(1), Side::Red, "still secret")
                .await
                .unwrap();
            bus.text(round_id(1), Side::Blue, "public").await.unwrap();

            if stop == "shutdown" {
                bus.shutdown().await;
            } else {
                drop(bus);
                sleep(Duration::from_millis(1)).await;
            }

            assert_eq!(
                labels(&store.events()),
                expected(&[(1, "blue:public")]),
                "{stop}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_reasoning_held_for_a_round_has_a_limit() {
        let (bus, store) = EventBus::in_memory_with(Settings {
            max_sealed_bytes: 10,
            ..Settings::default()
        });

        for delta in ["123456", "7890ab", "cdef"] {
            bus.text(round_id(1), Side::Red, delta).await.unwrap();
            sleep(Duration::from_millis(101)).await;
        }
        bus.publish(
            round_id(1),
            at("2026-12-07T14:45:08Z"),
            phase(Phase::Finished),
        )
        .await
        .unwrap();

        // The second batch did not fit and is lost; the third did.
        assert_eq!(
            labels(&store.events()),
            expected(&[(1, "red:123456"), (2, "red:cdef"), (3, "round.phase")])
        );
    }

    // --- Numbered chunks ------------------------------------------------------

    async fn chunk(bus: &EventBus, side: Side, seq: u64, text: &str) -> u64 {
        bus.text_chunk(round_id(1), side, seq, text).await.unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn a_numbered_chunk_is_taken_once_and_the_highest_number_returned() {
        let (bus, store) = EventBus::in_memory();

        assert_eq!(chunk(&bus, Side::Blue, 1, "one ").await, 1);
        // Sent twice.
        assert_eq!(chunk(&bus, Side::Blue, 1, "one ").await, 1);
        // Chunk 2 was given up on.
        assert_eq!(chunk(&bus, Side::Blue, 3, "three ").await, 3);
        // Chunk 2 after all, too late.
        assert_eq!(chunk(&bus, Side::Blue, 2, "two ").await, 3);
        // Each side and each round has its own numbers.
        assert_eq!(chunk(&bus, Side::Red, 1, "red").await, 1);
        assert_eq!(
            bus.text_chunk(round_id(2), Side::Blue, 1, "next round")
                .await
                .unwrap(),
            1
        );
        // A chunk of nothing the database can hold still takes its number.
        assert_eq!(chunk(&bus, Side::Blue, 4, "\0").await, 4);
        assert_eq!(chunk(&bus, Side::Blue, 4, "four").await, 4);
        bus.flush().await.unwrap();

        assert_eq!(
            labels(&store.events()),
            expected(&[(1, "blue:one three "), (2, "blue:next round")])
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn chunks_sent_at_once_are_taken_in_the_order_of_their_numbers() {
        const CHUNKS: u64 = 200;
        let (bus, store) = EventBus::in_memory();

        let senders: Vec<_> = (1..=CHUNKS)
            .map(|seq| {
                let bus = bus.clone();
                tokio::spawn(async move { chunk(&bus, Side::Blue, seq, &format!("{seq} ")).await })
            })
            .collect();
        for sender in senders {
            let last = timeout(DEADLINE, sender).await.unwrap().unwrap();
            assert!(last >= 1);
        }
        bus.flush().await.unwrap();

        let text: String = store
            .events()
            .iter()
            .filter_map(|event| match &event.payload {
                EventPayload::AgentText(text) => Some(text.text.clone()),
                _ => None,
            })
            .collect();
        let taken: Vec<u64> = text
            .split_whitespace()
            .map(|seq| seq.parse().unwrap())
            .collect();
        assert!(taken.windows(2).all(|pair| pair[0] < pair[1]), "{taken:?}");
        assert_eq!(taken.last(), Some(&CHUNKS));
        assert_eq!(chunk(&bus, Side::Blue, CHUNKS, "again").await, CHUNKS);
    }

    #[tokio::test]
    async fn a_stopped_bus_refuses_a_chunk_and_does_not_count_it() {
        let (bus, _store) = EventBus::in_memory();
        bus.shutdown().await;

        let refused = bus.text_chunk(round_id(1), Side::Blue, 1, "late").await;

        assert!(matches!(refused, Err(PublishError::Closed)), "{refused:?}");
        assert!(bus
            .inner
            .chunks
            .lock()
            .await
            .is_new(round_id(1), Side::Blue, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn text_sent_after_an_event_comes_after_it() {
        let (bus, store) = EventBus::in_memory();
        let instant = at("2026-12-07T14:45:08Z");

        bus.text(round_id(1), Side::Blue, "before").await.unwrap();
        bus.publish(round_id(1), instant, tool_call(Side::Blue))
            .await
            .unwrap();
        bus.text(round_id(1), Side::Blue, "after").await.unwrap();
        bus.publish(round_id(1), instant, phase(Phase::Finished))
            .await
            .unwrap();

        assert_eq!(
            labels(&store.events()),
            expected(&[
                (1, "blue:before"),
                (2, "tool.call"),
                (3, "blue:after"),
                (4, "round.phase")
            ])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_agent_text_payload_given_to_publish_is_an_event_of_its_own() {
        let (bus, store) = EventBus::in_memory();

        bus.text(round_id(1), Side::Blue, "batched").await.unwrap();
        let event = bus
            .publish(
                round_id(1),
                at("2026-12-07T14:45:08Z"),
                text(Side::Blue, "direct"),
            )
            .await
            .unwrap();

        assert_eq!(event.seq, 2);
        assert_eq!(
            labels(&store.events()),
            expected(&[(1, "blue:batched"), (2, "blue:direct")])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn text_beyond_the_size_of_an_event_is_stored_at_once_in_several_events() {
        let (bus, store) = EventBus::in_memory_with(Settings {
            max_text_bytes: 8,
            ..Settings::default()
        });

        bus.text(round_id(1), Side::Blue, "123").await.unwrap();
        bus.text(round_id(1), Side::Blue, "45678abcdefghXY")
            .await
            .unwrap();
        // Let the writer take the deltas; no window has ended.
        sleep(Duration::from_millis(1)).await;

        assert_eq!(
            labels(&store.events()),
            expected(&[(1, "blue:12345678"), (2, "blue:abcdefgh")])
        );
        sleep(Duration::from_millis(100)).await;
        assert_eq!(labels(&store.events()[2..]), expected(&[(3, "blue:XY")]));
    }

    #[tokio::test(start_paused = true)]
    async fn a_zero_window_stores_every_delta_without_waiting() {
        let (bus, store) = EventBus::in_memory_with(Settings {
            text_window: Duration::ZERO,
            ..Settings::default()
        });

        bus.text(round_id(1), Side::Blue, "one").await.unwrap();
        sleep(Duration::from_millis(1)).await;
        bus.text(round_id(1), Side::Blue, "two").await.unwrap();
        sleep(Duration::from_millis(1)).await;

        assert_eq!(
            labels(&store.events()),
            expected(&[(1, "blue:one"), (2, "blue:two")])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn empty_deltas_are_ignored_and_nul_characters_removed() {
        let (bus, store) = EventBus::in_memory();

        bus.text(round_id(1), Side::Blue, "").await.unwrap();
        bus.text(round_id(1), Side::Blue, "\0").await.unwrap();
        bus.flush().await.unwrap();
        assert!(store.events().is_empty());

        bus.text(round_id(1), Side::Blue, "a\0b").await.unwrap();
        bus.flush().await.unwrap();
        assert_eq!(labels(&store.events()), expected(&[(1, "blue:ab")]));
    }

    #[tokio::test(start_paused = true)]
    async fn flush_stores_the_waiting_text_of_every_round_at_once() {
        let (bus, store) = EventBus::in_memory();

        bus.text(round_id(1), Side::Blue, "one").await.unwrap();
        bus.text(round_id(2), Side::Blue, "two").await.unwrap();
        // Red's reasoning stays held.
        bus.text(round_id(2), Side::Red, "secret").await.unwrap();
        bus.flush().await.unwrap();

        assert_eq!(
            labels(&store.events()),
            expected(&[(1, "blue:one"), (2, "blue:two")])
        );
        // Nothing is stored twice when the windows end.
        sleep(Duration::from_millis(200)).await;
        assert_eq!(store.events().len(), 2);
        bus.flush().await.unwrap();
        assert_eq!(store.events().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn batched_text_is_dated_when_it_began() {
        let (bus, store) = EventBus::in_memory();
        let before = now();

        bus.text(round_id(1), Side::Blue, "one").await.unwrap();
        bus.flush().await.unwrap();

        let stored = store.events();
        let after = now();
        // The store keeps microseconds.
        assert!(stored[0].at >= before - chrono::TimeDelta::microseconds(1));
        assert!(stored[0].at <= after);
    }

    #[tokio::test]
    async fn a_failed_publish_stores_and_sends_nothing_and_leaves_no_gap() {
        let (bus, store) = EventBus::in_memory();
        let mut subscriber = bus.subscribe();
        let instant = at("2026-12-07T14:45:08Z");
        bus.publish(round_id(1), instant, phase(Phase::Attack))
            .await
            .unwrap();

        store.set_available(false);
        let error = bus
            .publish(round_id(1), instant, phase(Phase::InProgress))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                PublishError::Store(DbError::Database(sqlx::Error::PoolTimedOut))
            ),
            "{error:?}"
        );
        assert_eq!(error.to_string(), "the event could not be stored");

        store.set_available(true);
        let next = bus
            .publish(round_id(1), instant, phase(Phase::InProgress))
            .await
            .unwrap();
        assert_eq!(next.seq, 2);
        assert_eq!(
            drain(&mut subscriber),
            expected(&[(1, "round.phase"), (2, "round.phase")])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn text_that_cannot_be_stored_is_dropped_and_never_comes_out_later() {
        let (bus, store) = EventBus::in_memory();
        let mut subscriber = bus.subscribe();
        let instant = at("2026-12-07T14:45:08Z");

        store.set_available(false);
        bus.text(round_id(1), Side::Blue, "lost at the window")
            .await
            .unwrap();
        sleep(Duration::from_millis(101)).await;
        bus.text(round_id(1), Side::Blue, "lost at the flush")
            .await
            .unwrap();
        let flushed = bus.flush().await;
        assert!(
            matches!(flushed, Err(PublishError::Store(_))),
            "{flushed:?}"
        );
        bus.text(round_id(1), Side::Blue, "lost before an event")
            .await
            .unwrap();
        let refused = bus
            .publish(round_id(1), instant, tool_call(Side::Blue))
            .await;
        assert!(refused.is_err());

        store.set_available(true);
        bus.text(round_id(1), Side::Blue, "kept").await.unwrap();
        bus.publish(round_id(1), instant, tool_call(Side::Blue))
            .await
            .unwrap();
        sleep(Duration::from_millis(500)).await;

        let now = expected(&[(1, "blue:kept"), (2, "tool.call")]);
        assert_eq!(labels(&store.events()), now);
        assert_eq!(drain(&mut subscriber), now);
    }

    /// A store whose appends never return.
    struct StuckStore;

    #[async_trait::async_trait]
    impl EventStore for StuckStore {
        async fn append(
            &self,
            _: RoundId,
            _: Timestamp,
            _: EventPayload,
        ) -> Result<Event, DbError> {
            std::future::pending().await
        }

        async fn list_after(&self, _: u64, _: u32) -> Result<Vec<Event>, DbError> {
            Ok(Vec::new())
        }

        async fn newest_seq(&self) -> Result<Option<u64>, DbError> {
            Ok(None)
        }

        async fn newest_round_opened_seq(&self) -> Result<Option<u64>, DbError> {
            Ok(None)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_store_that_does_not_answer_fails_the_publish_after_the_timeout() {
        let bus = EventBus::start(Arc::new(StuckStore), Settings::default());
        let mut subscriber = bus.subscribe();
        let started = Instant::now();

        let error = bus
            .publish(
                round_id(1),
                at("2026-12-07T14:45:08Z"),
                phase(Phase::Attack),
            )
            .await
            .unwrap_err();

        assert!(
            matches!(error, PublishError::Timeout(STORE_TIMEOUT)),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "the event store did not answer within 10 s"
        );
        assert_eq!(started.elapsed(), STORE_TIMEOUT);
        assert!(drain(&mut subscriber).is_empty());
    }

    #[tokio::test]
    async fn an_accepted_publish_is_carried_out_when_its_caller_stops_waiting() {
        let (bus, store) = EventBus::in_memory();
        let mut subscriber = bus.subscribe();

        // Polled once: the request is in the queue, then the caller leaves.
        let publish = bus.publish(
            round_id(1),
            at("2026-12-07T14:45:08Z"),
            phase(Phase::Attack),
        );
        let abandoned = timeout(Duration::ZERO, publish).await;
        drop(abandoned);

        let event = timeout(DEADLINE, subscriber.recv()).await.unwrap().unwrap();
        assert_eq!(event.seq, 1);
        assert_eq!(store.events(), [(*event).clone()]);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_stores_the_waiting_text_then_refuses_everything() {
        let (bus, store) = EventBus::in_memory();
        let instant = at("2026-12-07T14:45:08Z");
        bus.text(round_id(1), Side::Blue, "last words")
            .await
            .unwrap();

        bus.shutdown().await;

        assert_eq!(labels(&store.events()), expected(&[(1, "blue:last words")]));
        let refused = bus
            .publish(round_id(1), instant, phase(Phase::Finished))
            .await;
        assert!(matches!(refused, Err(PublishError::Closed)), "{refused:?}");
        assert_eq!(refused.unwrap_err().to_string(), "the event bus is stopped");
        assert!(matches!(
            bus.text(round_id(1), Side::Blue, "late").await,
            Err(PublishError::Closed)
        ));
        assert!(matches!(bus.flush().await, Err(PublishError::Closed)));
        // Stopping twice is fine.
        bus.shutdown().await;
        assert_eq!(store.events().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_the_bus_stores_the_waiting_text() {
        let (bus, store) = EventBus::in_memory();
        bus.text(round_id(1), Side::Blue, "last words")
            .await
            .unwrap();

        drop(bus);
        sleep(Duration::from_millis(1)).await;

        assert_eq!(labels(&store.events()), expected(&[(1, "blue:last words")]));
    }

    #[tokio::test]
    async fn the_settings_the_channels_refuse_are_replaced() {
        let (bus, _store) = EventBus::in_memory_with(Settings {
            broadcast_capacity: 0,
            replay_page: 0,
            ping_interval: Duration::ZERO,
            ..Settings::default()
        });

        let settings = bus.settings();
        assert_eq!(settings.broadcast_capacity, 1);
        assert_eq!(settings.replay_page, 1);
        assert_eq!(settings.ping_interval, Duration::from_millis(1));
        assert_eq!(settings.text_window, DEFAULT_TEXT_WINDOW);
    }

    #[test]
    fn the_default_settings_are_the_documented_bounds() {
        assert_eq!(
            Settings::default(),
            Settings {
                text_window: Duration::from_millis(100),
                max_text_bytes: 16 * 1024,
                max_sealed_bytes: 1024 * 1024,
                broadcast_capacity: 1024,
                replay_page: 256,
                ping_interval: Duration::from_secs(15),
                store_timeout: Duration::from_secs(10),
            }
        );
    }

    #[tokio::test]
    async fn debug_output_names_the_bus() {
        let (bus, _store) = EventBus::in_memory();

        assert!(format!("{bus:?}").starts_with("EventBus { settings: Settings {"));
    }
}
