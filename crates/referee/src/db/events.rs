//! Queries on the `events` table: the persisted live stream.
//!
//! # How `seq` is assigned
//!
//! The database assigns it, in a trigger: every insert takes the next number
//! from the single row of `event_seq` and keeps that row locked until its
//! transaction ends. Two writers can therefore never hold numbers at the same
//! time, which gives three guarantees whatever the number of writers:
//!
//! - `seq` is strictly increasing **in commit order**: when an event is
//!   visible, every event with a smaller `seq` is visible too, so "everything
//!   after `seq` N" never misses an event that commits late;
//! - there are no gaps: a rolled back insert gives its number back;
//! - a writer cannot choose a `seq`: the trigger overrides it.
//!
//! What the writers must respect in return:
//!
//! - append events in short transactions. The lock is held until the
//!   transaction ends, so a transaction that appends an event and then waits
//!   on something slow (the cluster, a model) blocks every other event;
//! - use the default `READ COMMITTED` isolation. Under `REPEATABLE READ` or
//!   `SERIALIZABLE` a concurrent append fails with a serialization error
//!   instead of waiting;
//! - broadcast an event only after its transaction committed, and in `seq`
//!   order. The database orders what is stored, not what the process sends to
//!   its subscribers afterwards: one task that appends then broadcasts keeps
//!   both in the same order.

use common::{Event, EventPayload, RoundId, Timestamp};
use serde_json::{json, Value};
use sqlx::postgres::PgRow;
use sqlx::types::{Json, Uuid};
use sqlx::{PgExecutor, Row};

use super::{from_stored, to_bigint, DbError};

/// Appends an event to the stream and returns it as stored.
///
/// The returned event carries the `seq` the database assigned and the instant
/// it kept (microseconds): broadcast this value, not the input, so that a
/// client sees the same event live and after a reconnection.
pub async fn append(
    db: impl PgExecutor<'_>,
    round_id: RoundId,
    at: Timestamp,
    payload: EventPayload,
) -> Result<Event, DbError> {
    let data = payload_data(&payload)?;

    let row = sqlx::query(
        "INSERT INTO events (seq, at, round_id, type, data) \
         VALUES (0, $1, $2, $3, $4) \
         RETURNING seq, at",
    )
    .bind(at)
    .bind(round_id.0)
    .bind(payload.name())
    .bind(Json(data))
    .fetch_one(db)
    .await?;

    Ok(Event {
        seq: from_stored("events.seq", row.try_get::<i64, _>("seq")?)?,
        at: row.try_get("at")?,
        round_id,
        payload,
    })
}

/// Returns up to `limit` events that follow `after_seq`, in stream order.
///
/// `after_seq` is the last `seq` a client has seen, or `0` for the beginning
/// of the stream.
pub async fn list_after(
    db: impl PgExecutor<'_>,
    after_seq: u64,
    limit: u32,
) -> Result<Vec<Event>, DbError> {
    let rows = sqlx::query(
        "SELECT seq, at, round_id, type, data \
         FROM events WHERE seq > $1 ORDER BY seq LIMIT $2",
    )
    .bind(to_bigint("after_seq", after_seq)?)
    .bind(i64::from(limit))
    .fetch_all(db)
    .await?;
    rows.iter().map(from_row).collect()
}

/// Returns every event of a round, in stream order: the round's timeline.
pub async fn list_for_round(
    db: impl PgExecutor<'_>,
    round_id: RoundId,
) -> Result<Vec<Event>, DbError> {
    let rows = sqlx::query(
        "SELECT seq, at, round_id, type, data FROM events WHERE round_id = $1 ORDER BY seq",
    )
    .bind(round_id.0)
    .fetch_all(db)
    .await?;
    rows.iter().map(from_row).collect()
}

/// Returns the `seq` of the newest event, or `None` when there is no event.
///
/// A client that asks for what follows a greater `seq` holds a position from
/// another history: the database was emptied since.
pub async fn newest_seq(db: impl PgExecutor<'_>) -> Result<Option<u64>, DbError> {
    let seq: Option<i64> = sqlx::query_scalar("SELECT max(seq) FROM events")
        .fetch_one(db)
        .await?;
    seq.map(|seq| from_stored("events.seq", seq)).transpose()
}

/// Returns the `seq` of the newest `round.opened` event, or `None` when no
/// round was ever opened.
///
/// It is where the round being played begins, or the most recent round when
/// none is being played. The scan goes back from the end of the stream and
/// stops there, so it reads at most the events of that round: the ones the
/// replay that follows reads anyway.
pub async fn newest_round_opened_seq(db: impl PgExecutor<'_>) -> Result<Option<u64>, DbError> {
    let seq: Option<i64> = sqlx::query_scalar(
        "SELECT seq FROM events WHERE type = 'round.opened' ORDER BY seq DESC LIMIT 1",
    )
    .fetch_optional(db)
    .await?;
    seq.map(|seq| from_stored("events.seq", seq)).transpose()
}

/// The `data` of a payload on the wire: what is stored next to its name.
fn payload_data(payload: &EventPayload) -> Result<Value, DbError> {
    let tagged = serde_json::to_value(payload).map_err(|source| DbError::Encode {
        field: "payload",
        source,
    })?;
    match tagged {
        Value::Object(mut tagged) => Ok(tagged.remove("data").unwrap_or(Value::Null)),
        other => Ok(other),
    }
}

/// Rebuilds a payload from its stored name and data.
fn payload_from_stored(name: &str, data: Value) -> Result<EventPayload, DbError> {
    serde_json::from_value(json!({ "type": name, "data": data })).map_err(|error| {
        DbError::InvalidStoredValue {
            column: "events.data",
            reason: format!("not a `{name}` event: {error}"),
        }
    })
}

fn from_row(row: &PgRow) -> Result<Event, DbError> {
    let name: &str = row.try_get("type")?;
    let Json(data): Json<Value> = row.try_get("data")?;

    Ok(Event {
        seq: from_stored("events.seq", row.try_get::<i64, _>("seq")?)?,
        at: row.try_get("at")?,
        round_id: RoundId(row.try_get::<Uuid, _>("round_id")?),
        payload: payload_from_stored(name, data)?,
    })
}

#[cfg(test)]
mod tests {
    use common::{AgentText, Phase, PhaseChange, Side};

    use super::*;

    #[test]
    fn payload_data_is_the_data_field_of_the_wire_format() {
        let payload = EventPayload::RoundPhase(PhaseChange {
            phase: Phase::Recovering,
        });

        assert_eq!(
            payload_data(&payload).unwrap(),
            json!({ "phase": "recovering" })
        );
    }

    #[test]
    fn a_payload_survives_being_split_into_name_and_data() {
        let payload = EventPayload::AgentText(AgentText {
            side: Side::Blue,
            text: "Which service is slow?".to_owned(),
        });

        let data = payload_data(&payload).unwrap();
        let rebuilt = payload_from_stored(payload.name(), data).unwrap();

        assert_eq!(rebuilt, payload);
    }

    #[test]
    fn stored_data_that_does_not_match_its_name_is_reported() {
        let error = payload_from_stored("round.phase", json!({ "phase": "paused" })).unwrap_err();

        let message = error.to_string();
        assert!(
            message
                .starts_with("stored value of events.data is invalid: not a `round.phase` event"),
            "{message}"
        );
    }

    #[test]
    fn an_unknown_stored_event_name_is_reported() {
        let error = payload_from_stored("round.paused", json!({})).unwrap_err();

        assert!(matches!(
            error,
            DbError::InvalidStoredValue {
                column: "events.data",
                ..
            }
        ));
    }
}
