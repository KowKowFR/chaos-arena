//! Where the bus keeps the events: the `events` table, or memory in tests.

use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use common::{Event, EventPayload, RoundId, Timestamp};
use sqlx::PgPool;

use crate::db::{events, DbError};

/// The persisted stream, as the bus and the live endpoint use it.
///
/// [`PgEventStore`] is the real one. [`MemoryEventStore`] is the fake: it
/// numbers and keeps events the way the table does, without a database.
///
/// An implementation must give what the `events` table gives
/// (`docs/referee-database.md`): `seq` starts at 1 and is consecutive, an
/// event returned by [`append`](EventStore::append) is committed, and
/// whenever an event can be read every event with a smaller `seq` can be
/// read too.
#[async_trait]
pub trait EventStore: Send + Sync + 'static {
    /// Appends an event and returns it as stored, with its `seq`.
    async fn append(
        &self,
        round_id: RoundId,
        at: Timestamp,
        payload: EventPayload,
    ) -> Result<Event, DbError>;

    /// Returns up to `limit` events that follow `after_seq`, in stream order.
    async fn list_after(&self, after_seq: u64, limit: u32) -> Result<Vec<Event>, DbError>;

    /// Returns the `seq` of the newest event, `None` when there is no event.
    async fn newest_seq(&self) -> Result<Option<u64>, DbError>;

    /// Returns the `seq` of the newest `round.opened` event: where the round
    /// being played (or the most recent one) begins. `None` when no round was
    /// ever opened.
    async fn newest_round_opened_seq(&self) -> Result<Option<u64>, DbError>;
}

/// The `events` table of the referee's database.
///
/// Every call is one statement on the pool, so an append is a transaction of
/// its own, as short as it can be, under the default `READ COMMITTED`
/// isolation: what the numbering of the table asks from its writers.
#[derive(Debug, Clone)]
pub struct PgEventStore {
    pool: PgPool,
}

impl PgEventStore {
    /// A store on the connection pool of the referee.
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl EventStore for PgEventStore {
    async fn append(
        &self,
        round_id: RoundId,
        at: Timestamp,
        payload: EventPayload,
    ) -> Result<Event, DbError> {
        events::append(&self.pool, round_id, at, payload).await
    }

    async fn list_after(&self, after_seq: u64, limit: u32) -> Result<Vec<Event>, DbError> {
        events::list_after(&self.pool, after_seq, limit).await
    }

    async fn newest_seq(&self) -> Result<Option<u64>, DbError> {
        events::newest_seq(&self.pool).await
    }

    async fn newest_round_opened_seq(&self) -> Result<Option<u64>, DbError> {
        events::newest_round_opened_seq(&self.pool).await
    }
}

/// An [`EventStore`] in memory, for tests.
///
/// It behaves like the table where the bus can tell the difference: `seq`
/// starts at 1 without gaps and instants keep microseconds. It checks
/// nothing else: an event of a round that does not exist is accepted, and so
/// is text the database would refuse.
///
/// [`set_available`](Self::set_available) makes every call fail the way the
/// connection pool does when PostgreSQL is down.
#[derive(Debug, Default)]
pub struct MemoryEventStore {
    inner: Mutex<Memory>,
}

#[derive(Debug, Default)]
struct Memory {
    events: Vec<Event>,
    last_seq: u64,
    unavailable: bool,
}

impl MemoryEventStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every stored event, in stream order.
    #[must_use]
    pub fn events(&self) -> Vec<Event> {
        self.lock().events.clone()
    }

    /// With `false`, every call fails as if the database were unreachable,
    /// until this is called again with `true`. Nothing stored is lost.
    pub fn set_available(&self, available: bool) {
        self.lock().unavailable = !available;
    }

    /// Forgets every event that follows `after_seq`: what deleting a
    /// tournament does to the table. The numbering does not go back.
    pub fn delete_after(&self, after_seq: u64) {
        self.lock().events.retain(|event| event.seq <= after_seq);
    }

    fn lock(&self) -> MutexGuard<'_, Memory> {
        // A test that panicked while holding the lock left the data whole.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn available(&self) -> Result<MutexGuard<'_, Memory>, DbError> {
        let memory = self.lock();
        if memory.unavailable {
            return Err(DbError::Database(sqlx::Error::PoolTimedOut));
        }
        Ok(memory)
    }
}

#[async_trait]
impl EventStore for MemoryEventStore {
    async fn append(
        &self,
        round_id: RoundId,
        at: Timestamp,
        payload: EventPayload,
    ) -> Result<Event, DbError> {
        let mut memory = self.available()?;
        memory.last_seq += 1;
        let event = Event {
            seq: memory.last_seq,
            at: Timestamp::from_timestamp_micros(at.timestamp_micros()).unwrap_or(at),
            round_id,
            payload,
        };
        memory.events.push(event.clone());
        Ok(event)
    }

    async fn list_after(&self, after_seq: u64, limit: u32) -> Result<Vec<Event>, DbError> {
        let memory = self.available()?;
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        Ok(memory
            .events
            .iter()
            .filter(|event| event.seq > after_seq)
            .take(limit)
            .cloned()
            .collect())
    }

    async fn newest_seq(&self) -> Result<Option<u64>, DbError> {
        let memory = self.available()?;
        Ok(memory.events.last().map(|event| event.seq))
    }

    async fn newest_round_opened_seq(&self) -> Result<Option<u64>, DbError> {
        let memory = self.available()?;
        Ok(memory
            .events
            .iter()
            .rev()
            .find(|event| matches!(event.payload, EventPayload::RoundOpened(_)))
            .map(|event| event.seq))
    }
}

#[cfg(test)]
mod tests {
    use common::{AgentText, Phase, PhaseChange, Side};

    use super::*;
    use crate::bus::testing::{opened, round_id, text};

    fn at(rfc_3339: &str) -> Timestamp {
        rfc_3339.parse().unwrap()
    }

    #[tokio::test]
    async fn memory_numbers_events_from_one_and_returns_what_it_stored() {
        let store = MemoryEventStore::new();
        let instant = at("2026-12-07T14:45:08.250Z");

        let first = store
            .append(round_id(1), instant, text(Side::Blue, "one"))
            .await
            .unwrap();
        let second = store
            .append(
                round_id(2),
                instant,
                EventPayload::RoundPhase(PhaseChange {
                    phase: Phase::Attack,
                }),
            )
            .await
            .unwrap();

        assert_eq!(
            first,
            Event {
                seq: 1,
                at: instant,
                round_id: round_id(1),
                payload: EventPayload::AgentText(AgentText {
                    side: Side::Blue,
                    text: "one".to_owned(),
                }),
            }
        );
        assert_eq!(second.seq, 2);
        assert_eq!(store.events(), [first, second]);
    }

    #[tokio::test]
    async fn memory_keeps_microseconds_like_the_table() {
        let store = MemoryEventStore::new();

        let event = store
            .append(
                round_id(1),
                at("2026-12-07T14:45:08.123456789Z"),
                text(Side::Red, "x"),
            )
            .await
            .unwrap();

        assert_eq!(event.at, at("2026-12-07T14:45:08.123456Z"));
    }

    #[tokio::test]
    async fn memory_lists_the_events_after_a_seq_in_pages() {
        let store = MemoryEventStore::new();
        for n in 1..=5 {
            store
                .append(
                    round_id(1),
                    at("2026-12-07T14:45:08Z"),
                    text(Side::Blue, &n.to_string()),
                )
                .await
                .unwrap();
        }

        let seqs = |events: Vec<Event>| events.iter().map(|event| event.seq).collect::<Vec<_>>();
        assert_eq!(seqs(store.list_after(0, 2).await.unwrap()), [1, 2]);
        assert_eq!(seqs(store.list_after(2, 10).await.unwrap()), [3, 4, 5]);
        assert!(store.list_after(5, 10).await.unwrap().is_empty());
        assert!(store.list_after(0, 0).await.unwrap().is_empty());
        assert_eq!(store.newest_seq().await.unwrap(), Some(5));
    }

    #[tokio::test]
    async fn memory_finds_where_the_most_recent_round_begins() {
        let store = MemoryEventStore::new();
        let instant = at("2026-12-07T14:45:08Z");
        assert_eq!(store.newest_seq().await.unwrap(), None);
        assert_eq!(store.newest_round_opened_seq().await.unwrap(), None);

        store
            .append(round_id(1), instant, text(Side::Blue, "stray"))
            .await
            .unwrap();
        assert_eq!(store.newest_round_opened_seq().await.unwrap(), None);
        for round in [1, 2] {
            store
                .append(round_id(round), instant, opened(round))
                .await
                .unwrap();
            store
                .append(round_id(round), instant, text(Side::Blue, "thinking"))
                .await
                .unwrap();
        }

        assert_eq!(store.newest_round_opened_seq().await.unwrap(), Some(4));
        assert_eq!(store.newest_seq().await.unwrap(), Some(5));
    }

    #[tokio::test]
    async fn memory_fails_like_an_unreachable_database_and_recovers_without_a_gap() {
        let store = MemoryEventStore::new();
        let instant = at("2026-12-07T14:45:08Z");
        store
            .append(round_id(1), instant, text(Side::Blue, "kept"))
            .await
            .unwrap();

        store.set_available(false);
        let refused = store
            .append(round_id(1), instant, text(Side::Blue, "lost"))
            .await;
        assert!(matches!(
            refused,
            Err(DbError::Database(sqlx::Error::PoolTimedOut))
        ));
        assert!(store.list_after(0, 10).await.is_err());
        assert!(store.newest_seq().await.is_err());
        assert!(store.newest_round_opened_seq().await.is_err());

        store.set_available(true);
        let next = store
            .append(round_id(1), instant, text(Side::Blue, "next"))
            .await
            .unwrap();
        assert_eq!(next.seq, 2);
        assert_eq!(store.events().len(), 2);
    }

    #[tokio::test]
    async fn memory_deletes_events_without_reusing_their_numbers() {
        let store = MemoryEventStore::new();
        let instant = at("2026-12-07T14:45:08Z");
        for _ in 0..3 {
            store
                .append(round_id(1), instant, text(Side::Blue, "x"))
                .await
                .unwrap();
        }

        store.delete_after(1);
        let next = store
            .append(round_id(1), instant, text(Side::Blue, "y"))
            .await
            .unwrap();

        assert_eq!(next.seq, 4);
        let seqs: Vec<u64> = store.events().iter().map(|event| event.seq).collect();
        assert_eq!(seqs, [1, 4]);
    }

    #[tokio::test]
    async fn postgres_store_reports_an_unreachable_database() {
        // The pool points at nothing: the first query fails to connect.
        let url = "postgres://arena:arena@127.0.0.1:1/arena".parse().unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_millis(200))
            .connect_lazy_with(
                <sqlx::postgres::PgConnectOptions as std::str::FromStr>::from_str(
                    crate::config::DatabaseUrl::connection_string(&url),
                )
                .unwrap(),
            );
        let store = PgEventStore::new(pool);

        assert!(store.newest_seq().await.is_err());
        assert!(store.newest_round_opened_seq().await.is_err());
        assert!(store.list_after(0, 1).await.is_err());
        let appended = store
            .append(
                round_id(1),
                at("2026-12-07T14:45:08Z"),
                text(Side::Blue, "x"),
            )
            .await;
        assert!(appended.is_err());
    }
}
