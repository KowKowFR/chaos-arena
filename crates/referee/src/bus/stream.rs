//! One subscriber of the live stream: the body of a `GET /api/live` response.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::Event;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};
use tokio::time::{Instant, Interval, MissedTickBehavior};

use super::{EventBus, EventStore};
use crate::db::DbError;

/// What a response starts with: a comment, which `EventSource` ignores. It
/// gives the proxies on the way something to forward at once, with the
/// headers.
pub const OPEN_FRAME: &str = ": open\n\n";

/// The heartbeat: a `ping` event without an `id`, so it does not move the
/// position of the client.
pub const PING_FRAME: &str = "event: ping\ndata: {}\n\n";

/// Why a stream could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The open streams were ended: the referee is shutting down.
    #[error("the live stream is closed")]
    Closing,
    /// The table could not be read to find where the stream starts.
    #[error("the events could not be read")]
    Store(#[from] DbError),
    /// The table did not answer in time.
    #[error("the event store did not answer within {} s", .0.as_secs())]
    Timeout(Duration),
}

/// The events one client receives, as Server-Sent Events, in `seq` order
/// without a duplicate or a hole: first from the table, then as they are
/// published.
///
/// # Where it starts
///
/// [`EventBus::open_stream`] takes the last `seq` the client has, if any:
///
/// - with one, the stream starts after it;
/// - without one, it starts at the newest `round.opened`: the round being
///   played, or the most recent one, from its beginning. Before any round was
///   opened it starts with the first event;
/// - one that is greater than the newest `seq` of the table comes from
///   another history (the database was emptied) and counts as none.
///
/// # From the table to the live events
///
/// The stream subscribes to the bus **before** it reads the table, then
/// reads the table in pages until one is not full. Every event stored by
/// then is in the pages; every event stored after the subscription is in the
/// subscription. The two overlap, and the stream keeps the `seq` of the last
/// event it sent: from the subscription it drops what is not above it, and
/// sends what is exactly one above.
///
/// Anything else sends it back to the table, from the last event it sent:
///
/// - the subscriber was too slow and the channel dropped events
///   (`Lagged`);
/// - the next live event is more than one above: something was stored
///   without being sent (an append that timed out, a writer outside of this
///   bus).
///
/// So the table is the only source of truth, the channel only says when to
/// look, and a client is never sent a hole that the table does not have.
/// The one hole the table can have is a deleted tournament.
///
/// # When it ends
///
/// [`next_chunk`](Self::next_chunk) returns `None`, which ends the response,
/// when the streams are [closed](EventBus::close_streams), when the bus is
/// gone, or when the table cannot be read. The client comes back with its
/// position.
pub struct LiveStream {
    store: Arc<dyn EventStore>,
    live: broadcast::Receiver<Arc<Event>>,
    closing: watch::Receiver<bool>,
    refills: Arc<AtomicU64>,
    /// `seq` of the last event sent; the next one is the one after.
    cursor: u64,
    /// Whether the table must be read before the subscription is followed.
    reading_table: bool,
    page: u32,
    ping: Interval,
    store_timeout: Duration,
}

impl EventBus {
    /// Opens the stream of a client whose last event is `last_seq` (`None`
    /// for a client that has none). See [`LiveStream`].
    pub async fn open_stream(&self, last_seq: Option<u64>) -> Result<LiveStream, OpenError> {
        let closing = self.inner.closing.subscribe();
        if *closing.borrow() {
            return Err(OpenError::Closing);
        }
        // Subscribed before anything is read: see `LiveStream`.
        let live = self.inner.live.subscribe();
        let settings = self.inner.settings;
        let store = Arc::clone(&self.inner.store);

        let cursor = tokio::time::timeout(
            settings.store_timeout,
            start_cursor(store.as_ref(), last_seq),
        )
        .await
        .map_err(|_| OpenError::Timeout(settings.store_timeout))??;

        let mut ping = tokio::time::interval_at(
            Instant::now() + settings.ping_interval,
            settings.ping_interval,
        );
        // A client that reads slowly gets one late heartbeat, not a burst.
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);

        Ok(LiveStream {
            store,
            live,
            closing,
            refills: Arc::clone(&self.inner.refills),
            cursor,
            reading_table: true,
            page: settings.replay_page,
            ping,
            store_timeout: settings.store_timeout,
        })
    }
}

/// The `seq` after which a client that has `last_seq` is served.
async fn start_cursor(store: &dyn EventStore, last_seq: Option<u64>) -> Result<u64, DbError> {
    if let Some(last_seq) = last_seq {
        if last_seq <= store.newest_seq().await?.unwrap_or(0) {
            return Ok(last_seq);
        }
    }
    let opened = store.newest_round_opened_seq().await?;
    Ok(opened.map_or(0, |seq| seq.saturating_sub(1)))
}

impl LiveStream {
    /// The `seq` of the last event sent, or the one the stream started after.
    #[must_use]
    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    /// Waits for the next bytes of the response: one or several events, or a
    /// heartbeat. `None` ends the response.
    ///
    /// Dropping the future before it completes loses nothing.
    pub async fn next_chunk(&mut self) -> Option<String> {
        loop {
            if self.reading_table {
                match self.read_table().await? {
                    chunk if chunk.is_empty() => continue,
                    chunk => return Some(chunk),
                }
            }

            let received = tokio::select! {
                biased;
                // An error means that the bus is gone.
                _ = self.closing.wait_for(|closing| *closing) => return None,
                received = self.live.recv() => received,
                _ = self.ping.tick() => return Some(PING_FRAME.to_owned()),
            };
            match received {
                // Already sent from the table.
                Ok(event) if event.seq <= self.cursor => {}
                Ok(event) if event.seq == self.cursor + 1 => {
                    let mut chunk = String::new();
                    self.push(&mut chunk, &event)?;
                    return Some(chunk);
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {
                    self.refills.fetch_add(1, Ordering::Relaxed);
                    self.reading_table = true;
                }
                Err(RecvError::Closed) => return None,
            }
        }
    }

    /// Reads one page of the table after the cursor and returns it as SSE
    /// messages; empty when the table has nothing more. `None` ends the
    /// response.
    async fn read_table(&mut self) -> Option<String> {
        let page = self.store.list_after(self.cursor, self.page);
        let page = tokio::select! {
            biased;
            _ = self.closing.wait_for(|closing| *closing) => return None,
            page = tokio::time::timeout(self.store_timeout, page) => page,
        };
        let events = match page {
            Ok(Ok(events)) => events,
            Ok(Err(error)) => {
                tracing::warn!(
                    %error,
                    after = self.cursor,
                    "live stream ended: the events could not be read"
                );
                return None;
            }
            Err(_) => {
                tracing::warn!(
                    after = self.cursor,
                    "live stream ended: the event store did not answer"
                );
                return None;
            }
        };

        // A page that is not full is the end of the table for now.
        self.reading_table = u32::try_from(events.len()).map_or(true, |read| read >= self.page);
        let mut chunk = String::new();
        for event in &events {
            if event.seq > self.cursor {
                self.push(&mut chunk, event)?;
            }
        }
        Some(chunk)
    }

    /// Appends `event` to `chunk` and moves the cursor to it. `None` when
    /// the event cannot be written, which ends the response.
    fn push(&mut self, chunk: &mut String, event: &Event) -> Option<()> {
        if let Err(error) = write_event(chunk, event) {
            tracing::error!(
                %error,
                seq = event.seq,
                "live stream ended: an event cannot be written as JSON"
            );
            return None;
        }
        self.cursor = event.seq;
        Some(())
    }
}

impl std::fmt::Debug for LiveStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveStream")
            .field("cursor", &self.cursor)
            .field("reading_table", &self.reading_table)
            .finish_non_exhaustive()
    }
}

/// Appends `event` to `out` as one SSE message: its `seq` as `id`, itself as
/// one line of JSON in `data`.
fn write_event(out: &mut String, event: &Event) -> Result<(), serde_json::Error> {
    // JSON escapes line breaks, so the data is always a single line.
    let json = serde_json::to_string(event)?;
    // Writing to a `String` cannot fail.
    let _ = write!(out, "id: {}\ndata: {json}\n\n", event.seq);
    Ok(())
}

#[cfg(test)]
mod tests {
    use common::{Phase, Side};
    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::bus::testing::{at, opened, phase, round_id, text};
    use crate::bus::{MemoryEventStore, Settings, PING_INTERVAL};

    const DEADLINE: Duration = Duration::from_secs(5);

    fn small() -> Settings {
        Settings {
            broadcast_capacity: 4,
            replay_page: 3,
            ..Settings::default()
        }
    }

    async fn publish(bus: &EventBus, count: u32) {
        for _ in 0..count {
            bus.publish(
                round_id(1),
                at("2026-12-07T14:45:08Z"),
                phase(Phase::Attack),
            )
            .await
            .unwrap();
        }
    }

    /// The `id` of every message of `chunk`.
    fn ids(chunk: &str) -> Vec<u64> {
        chunk
            .lines()
            .filter_map(|line| line.strip_prefix("id: "))
            .map(|id| id.parse().unwrap())
            .collect()
    }

    /// Reads chunks until `count` events were received and returns their ids.
    async fn read(stream: &mut LiveStream, count: usize) -> Vec<u64> {
        let mut received = Vec::new();
        while received.len() < count {
            let chunk = timeout(DEADLINE, stream.next_chunk())
                .await
                .expect("the stream sent nothing")
                .expect("the stream ended");
            received.extend(ids(&chunk));
        }
        received
    }

    /// Asserts that the stream has nothing to send for now.
    async fn assert_idle(stream: &mut LiveStream) {
        let waited = timeout(Duration::from_millis(20), stream.next_chunk()).await;
        assert!(waited.is_err(), "unexpected chunk: {waited:?}");
    }

    #[test]
    fn an_event_is_one_message_with_its_seq_as_id_and_itself_as_data() {
        let event = Event {
            seq: 42,
            at: at("2026-12-07T14:45:08Z"),
            round_id: round_id(1),
            payload: text(Side::Blue, "line one\nline two"),
        };
        let mut out = String::from("id: 41\ndata: {}\n\n");

        write_event(&mut out, &event).unwrap();

        assert_eq!(
            out,
            concat!(
                "id: 41\ndata: {}\n\n",
                "id: 42\n",
                r#"data: {"seq":42,"at":"2026-12-07T14:45:08Z","#,
                r#""round_id":"0193a0c2-7d1e-7b3a-9c4f-000100000001","#,
                r#""type":"agent.text","data":{"side":"blue","text":"line one\nline two"}}"#,
                "\n\n",
            )
        );
        let data = out.lines().nth(4).unwrap().strip_prefix("data: ").unwrap();
        assert_eq!(serde_json::from_str::<Event>(data).unwrap(), event);
    }

    #[test]
    fn the_heartbeat_is_a_ping_event_without_an_id() {
        assert_eq!(PING_FRAME, "event: ping\ndata: {}\n\n");
        assert!(OPEN_FRAME.starts_with(':'));
        assert!(OPEN_FRAME.ends_with("\n\n"));
    }

    #[tokio::test]
    async fn start_cursor_follows_the_contract() {
        let store = MemoryEventStore::new();
        let instant = at("2026-12-07T14:45:08Z");

        // An empty table: everything, whatever the client says.
        assert_eq!(start_cursor(&store, None).await.unwrap(), 0);
        assert_eq!(start_cursor(&store, Some(0)).await.unwrap(), 0);
        assert_eq!(start_cursor(&store, Some(7)).await.unwrap(), 0);

        // Events before any round was opened: from the first one.
        store
            .append(round_id(1), instant, text(Side::Blue, "stray"))
            .await
            .unwrap();
        assert_eq!(start_cursor(&store, None).await.unwrap(), 0);

        // seq 2 and 5 open rounds 1 and 2.
        for round in [1, 2] {
            store
                .append(round_id(round), instant, opened(round))
                .await
                .unwrap();
            store
                .append(round_id(round), instant, phase(Phase::Attack))
                .await
                .unwrap();
            store
                .append(round_id(round), instant, phase(Phase::Finished))
                .await
                .unwrap();
        }

        // No cursor: just before the newest `round.opened`.
        assert_eq!(start_cursor(&store, None).await.unwrap(), 4);
        // A cursor the table knows: after it, the newest event included.
        assert_eq!(start_cursor(&store, Some(0)).await.unwrap(), 0);
        assert_eq!(start_cursor(&store, Some(3)).await.unwrap(), 3);
        assert_eq!(start_cursor(&store, Some(7)).await.unwrap(), 7);
        // A cursor ahead of the table: as if there were none.
        assert_eq!(start_cursor(&store, Some(8)).await.unwrap(), 4);
        assert_eq!(start_cursor(&store, Some(u64::MAX)).await.unwrap(), 4);
    }

    #[tokio::test]
    async fn the_table_is_read_in_pages_then_the_live_events_follow() {
        let (bus, _store) = EventBus::in_memory_with(small());
        publish(&bus, 7).await;

        let mut stream = bus.open_stream(Some(0)).await.unwrap();
        assert_eq!(stream.cursor(), 0);

        // Pages of three events, one chunk each.
        let first = stream.next_chunk().await.unwrap();
        assert_eq!(ids(&first), [1, 2, 3]);
        assert_eq!(ids(&stream.next_chunk().await.unwrap()), [4, 5, 6]);
        assert_eq!(ids(&stream.next_chunk().await.unwrap()), [7]);
        assert_eq!(stream.cursor(), 7);
        assert_idle(&mut stream).await;

        publish(&bus, 2).await;
        assert_eq!(ids(&stream.next_chunk().await.unwrap()), [8]);
        assert_eq!(ids(&stream.next_chunk().await.unwrap()), [9]);
        assert_eq!(bus.refills(), 0);
    }

    #[tokio::test]
    async fn a_stream_resumes_after_the_cursor_of_the_client() {
        let (bus, _store) = EventBus::in_memory_with(small());
        publish(&bus, 6).await;

        let mut stream = bus.open_stream(Some(4)).await.unwrap();

        assert_eq!(read(&mut stream, 2).await, [5, 6]);
        assert_idle(&mut stream).await;
        publish(&bus, 1).await;
        assert_eq!(read(&mut stream, 1).await, [7]);
    }

    #[tokio::test]
    async fn without_a_cursor_the_stream_starts_at_the_newest_round_opened() {
        let (bus, _store) = EventBus::in_memory_with(small());
        let instant = at("2026-12-07T14:45:08Z");
        for round in [1, 2] {
            bus.publish(round_id(round), instant, opened(round))
                .await
                .unwrap();
            bus.publish(round_id(round), instant, phase(Phase::Attack))
                .await
                .unwrap();
        }

        let mut stream = bus.open_stream(None).await.unwrap();
        assert_eq!(read(&mut stream, 2).await, [3, 4]);

        // A cursor from another history is not a cursor.
        let mut reset = bus.open_stream(Some(900)).await.unwrap();
        assert_eq!(read(&mut reset, 2).await, [3, 4]);
    }

    #[tokio::test]
    async fn events_published_between_the_subscription_and_the_read_are_sent_once() {
        let (bus, _store) = EventBus::in_memory_with(Settings {
            broadcast_capacity: 64,
            replay_page: 3,
            ..Settings::default()
        });
        publish(&bus, 2).await;

        // Subscribed, cursor resolved, table not read yet.
        let mut stream = bus.open_stream(Some(0)).await.unwrap();
        // These are both in the table and in the subscription.
        publish(&bus, 5).await;
        assert_eq!(read(&mut stream, 7).await, [1, 2, 3, 4, 5, 6, 7]);
        publish(&bus, 2).await;

        assert_eq!(read(&mut stream, 2).await, [8, 9]);
        assert_idle(&mut stream).await;
        assert_eq!(bus.refills(), 0);
    }

    #[tokio::test]
    async fn a_subscriber_that_lags_reads_what_it_missed_from_the_table() {
        let (bus, _store) = EventBus::in_memory_with(small());
        publish(&bus, 2).await;
        let mut stream = bus.open_stream(Some(0)).await.unwrap();
        assert_eq!(read(&mut stream, 2).await, [1, 2]);
        assert_idle(&mut stream).await;

        // Twenty events while the client reads nothing: the channel keeps
        // the last four.
        publish(&bus, 20).await;

        let received = read(&mut stream, 20).await;
        assert_eq!(received, (3..=22).collect::<Vec<u64>>());
        assert_eq!(bus.refills(), 1);
        assert_idle(&mut stream).await;
        publish(&bus, 1).await;
        assert_eq!(read(&mut stream, 1).await, [23]);
        assert_eq!(bus.refills(), 1);
    }

    #[tokio::test]
    async fn an_event_stored_without_being_sent_is_read_from_the_table_with_the_next_one() {
        let (bus, store) = EventBus::in_memory_with(small());
        publish(&bus, 1).await;
        let mut stream = bus.open_stream(Some(0)).await.unwrap();
        assert_eq!(read(&mut stream, 1).await, [1]);
        assert_idle(&mut stream).await;

        // Stored behind the back of the bus: no subscriber hears of it.
        store
            .append(
                round_id(1),
                at("2026-12-07T14:45:08Z"),
                phase(Phase::InProgress),
            )
            .await
            .unwrap();
        assert_idle(&mut stream).await;
        publish(&bus, 1).await;

        assert_eq!(read(&mut stream, 2).await, [2, 3]);
        assert_eq!(bus.refills(), 1);
    }

    #[tokio::test]
    async fn a_hole_of_the_table_is_passed_on_as_it_is() {
        let (bus, store) = EventBus::in_memory_with(small());
        publish(&bus, 4).await;
        let mut stream = bus.open_stream(Some(0)).await.unwrap();
        assert_eq!(read(&mut stream, 4).await, [1, 2, 3, 4]);
        assert_idle(&mut stream).await;

        // Two events the subscribers never heard of are deleted with their
        // tournament: the table goes from 4 to 7.
        for _ in 0..2 {
            store
                .append(
                    round_id(1),
                    at("2026-12-07T14:45:08Z"),
                    phase(Phase::Attack),
                )
                .await
                .unwrap();
        }
        store.delete_after(4);
        publish(&bus, 1).await;

        assert_eq!(read(&mut stream, 1).await, [7]);
        publish(&bus, 1).await;
        assert_eq!(read(&mut stream, 1).await, [8]);

        // A client that comes back from before the hole gets the same.
        let mut back = bus.open_stream(Some(3)).await.unwrap();
        assert_eq!(read(&mut back, 3).await, [4, 7, 8]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_idle_stream_sends_a_heartbeat_every_fifteen_seconds() {
        let (bus, _store) = EventBus::in_memory();
        publish(&bus, 1).await;
        let mut stream = bus.open_stream(Some(0)).await.unwrap();
        assert_eq!(read(&mut stream, 1).await, [1]);
        let opened = Instant::now();

        assert_eq!(stream.next_chunk().await.unwrap(), PING_FRAME);
        assert_eq!(opened.elapsed(), PING_INTERVAL);
        assert_eq!(stream.next_chunk().await.unwrap(), PING_FRAME);
        assert_eq!(opened.elapsed(), 2 * PING_INTERVAL);

        // Events still come between two heartbeats, and do not move them.
        sleep(Duration::from_secs(5)).await;
        publish(&bus, 1).await;
        assert_eq!(ids(&stream.next_chunk().await.unwrap()), [2]);
        assert_eq!(stream.next_chunk().await.unwrap(), PING_FRAME);
        assert_eq!(opened.elapsed(), 3 * PING_INTERVAL);
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_that_was_not_reading_gets_one_late_heartbeat_not_a_burst() {
        let (bus, _store) = EventBus::in_memory();
        let mut stream = bus.open_stream(None).await.unwrap();

        sleep(Duration::from_secs(100)).await;
        let resumed = Instant::now();

        assert_eq!(stream.next_chunk().await.unwrap(), PING_FRAME);
        assert_eq!(resumed.elapsed(), Duration::ZERO);
        assert_eq!(stream.next_chunk().await.unwrap(), PING_FRAME);
        assert_eq!(resumed.elapsed(), PING_INTERVAL);
    }

    #[tokio::test]
    async fn closing_the_streams_ends_the_open_ones_and_refuses_new_ones() {
        let (bus, _store) = EventBus::in_memory_with(small());
        publish(&bus, 1).await;
        let mut waiting = bus.open_stream(Some(1)).await.unwrap();
        assert_idle(&mut waiting).await;
        let mut replaying = bus.open_stream(Some(0)).await.unwrap();
        let ended = tokio::spawn(async move { waiting.next_chunk().await });

        bus.close_streams();

        assert_eq!(timeout(DEADLINE, ended).await.unwrap().unwrap(), None);
        // Not even what the table still holds is sent.
        assert_eq!(replaying.next_chunk().await, None);
        let refused = bus.open_stream(None).await.unwrap_err();
        assert!(matches!(refused, OpenError::Closing), "{refused:?}");
        assert_eq!(refused.to_string(), "the live stream is closed");
        // Publishing is not affected.
        publish(&bus, 1).await;
    }

    #[tokio::test]
    async fn shutting_the_bus_down_ends_the_open_streams() {
        let (bus, _store) = EventBus::in_memory();
        let mut stream = bus.open_stream(None).await.unwrap();

        bus.shutdown().await;

        assert_eq!(timeout(DEADLINE, stream.next_chunk()).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_stream_ends_when_the_bus_is_gone() {
        let (bus, _store) = EventBus::in_memory();
        let mut stream = bus.open_stream(None).await.unwrap();

        drop(bus);

        assert_eq!(timeout(DEADLINE, stream.next_chunk()).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_stream_cannot_be_opened_when_the_table_cannot_be_read() {
        let (bus, store) = EventBus::in_memory();
        store.set_available(false);

        for last_seq in [None, Some(3)] {
            let error = bus.open_stream(last_seq).await.unwrap_err();

            assert!(
                matches!(
                    error,
                    OpenError::Store(DbError::Database(sqlx::Error::PoolTimedOut))
                ),
                "{error:?}"
            );
            assert_eq!(error.to_string(), "the events could not be read");
        }
    }

    #[tokio::test]
    async fn a_stream_ends_when_the_table_cannot_be_read_any_more() {
        let (bus, store) = EventBus::in_memory_with(small());
        publish(&bus, 5).await;
        let mut stream = bus.open_stream(Some(0)).await.unwrap();
        assert_eq!(ids(&stream.next_chunk().await.unwrap()), [1, 2, 3]);

        store.set_available(false);

        assert_eq!(stream.next_chunk().await, None);
        // The client comes back from where it was.
        assert_eq!(stream.cursor(), 3);
    }

    /// A store that accepts appends and never answers a read.
    #[derive(Default)]
    struct DeafStore {
        memory: MemoryEventStore,
        deaf: std::sync::atomic::AtomicBool,
    }

    #[async_trait::async_trait]
    impl EventStore for DeafStore {
        async fn append(
            &self,
            round_id: common::RoundId,
            at: common::Timestamp,
            payload: common::EventPayload,
        ) -> Result<Event, DbError> {
            self.memory.append(round_id, at, payload).await
        }

        async fn list_after(&self, after_seq: u64, limit: u32) -> Result<Vec<Event>, DbError> {
            if self.deaf.load(Ordering::Relaxed) {
                std::future::pending::<()>().await;
            }
            self.memory.list_after(after_seq, limit).await
        }

        async fn newest_seq(&self) -> Result<Option<u64>, DbError> {
            if self.deaf.load(Ordering::Relaxed) {
                std::future::pending::<()>().await;
            }
            self.memory.newest_seq().await
        }

        async fn newest_round_opened_seq(&self) -> Result<Option<u64>, DbError> {
            self.memory.newest_round_opened_seq().await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_table_that_does_not_answer_fails_the_opening_and_ends_a_stream() {
        let store = Arc::new(DeafStore::default());
        let bus = EventBus::start(Arc::clone(&store) as Arc<dyn EventStore>, small());
        publish(&bus, 1).await;
        let mut stream = bus.open_stream(Some(0)).await.unwrap();

        store.deaf.store(true, Ordering::Relaxed);
        let started = Instant::now();
        let error = bus.open_stream(Some(1)).await.unwrap_err();
        assert!(matches!(error, OpenError::Timeout(_)), "{error:?}");
        assert_eq!(
            error.to_string(),
            "the event store did not answer within 10 s"
        );
        assert_eq!(started.elapsed(), Duration::from_secs(10));

        assert_eq!(stream.next_chunk().await, None);
        assert_eq!(started.elapsed(), Duration::from_secs(20));
    }

    #[tokio::test]
    async fn debug_output_shows_the_position() {
        let (bus, _store) = EventBus::in_memory();
        let stream = bus.open_stream(None).await.unwrap();

        assert_eq!(
            format!("{stream:?}"),
            "LiveStream { cursor: 0, reading_table: true, .. }"
        );
    }
}
