//! Queries on the `idempotency_keys` table: the answers given to the agents'
//! keyed requests.
//!
//! `docs/agent-api.md` ("Idempotency and retries") is the contract: a key
//! seen with the same request returns the stored answer, a key seen with
//! another request is refused. A key is written in the transaction of the
//! record its request produced, so that a crash cannot leave one without
//! the other.

use common::agent_api::IdempotencyKey;
use common::{RoundId, Side};
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{PgExecutor, Row};

use super::{from_stored, DbError};

/// The answer stored for a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredAnswer {
    /// What identified the request: its path and its body.
    pub request: String,
    /// The HTTP status of the answer.
    pub status: u16,
    /// The JSON body of the answer; `None` for an answer without a body.
    pub body: Option<Value>,
}

/// Stores the answer `side` got for `key`.
///
/// Fails with the constraint `idempotency_keys_pkey` when the side already
/// used the key, and with `idempotency_keys_status_check` for a status that
/// is not a success.
pub async fn insert(
    db: impl PgExecutor<'_>,
    side: Side,
    key: IdempotencyKey,
    round: RoundId,
    answer: &StoredAnswer,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO idempotency_keys (side, key, round_id, request, status, body) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(side.as_str())
    .bind(key.0)
    .bind(round.0)
    .bind(&answer.request)
    .bind(i16::try_from(answer.status).unwrap_or(i16::MAX))
    .bind(answer.body.as_ref().map(Json))
    .execute(db)
    .await?;
    Ok(())
}

/// Returns the answer `side` got for `key`, or `None` when the side never
/// used it.
pub async fn find(
    db: impl PgExecutor<'_>,
    side: Side,
    key: IdempotencyKey,
) -> Result<Option<StoredAnswer>, DbError> {
    let row = sqlx::query(
        "SELECT request, status, body FROM idempotency_keys WHERE side = $1 AND key = $2",
    )
    .bind(side.as_str())
    .bind(key.0)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(from_row).transpose()
}

fn from_row(row: &PgRow) -> Result<StoredAnswer, DbError> {
    let body: Option<Json<Value>> = row.try_get("body")?;

    Ok(StoredAnswer {
        request: row.try_get("request")?,
        status: from_stored("idempotency_keys.status", row.try_get::<i16, _>("status")?)?,
        body: body.map(|Json(body)| body),
    })
}
