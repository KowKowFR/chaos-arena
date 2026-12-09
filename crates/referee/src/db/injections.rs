//! Queries on the `injections` table: the faults the referee planned, kept
//! until they are removed.
//!
//! An [`Injection`] is stored before it is applied, so that whatever happens
//! next (a failed request, a crash) a referee can find what it may have left
//! in the cluster and take it away. Like the attack, it names the fault:
//! nothing that serves Blue may read this table.

use common::{RoundId, Timestamp};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::PgExecutor;

use super::DbError;
use crate::faults::Injection;

/// Stores a fault the referee is about to apply, as pending.
///
/// Fails with the constraint `injections_round_pending_key` when the round
/// already has this fault pending (its first fault, or its second one).
pub async fn insert(db: impl PgExecutor<'_>, injection: &Injection) -> Result<(), DbError> {
    let record = serde_json::to_value(injection).map_err(|source| DbError::Encode {
        field: "injection",
        source,
    })?;

    sqlx::query("INSERT INTO injections (round_id, injection) VALUES ($1, $2)")
        .bind(injection.round().0)
        .bind(Json(record))
        .execute(db)
        .await?;
    Ok(())
}

/// Records that the pending faults of `round` were removed at `at`: both of
/// a combined attack.
///
/// Returns `false`, and changes nothing, when the round has no pending
/// fault.
pub async fn mark_removed(
    db: impl PgExecutor<'_>,
    round: RoundId,
    at: Timestamp,
) -> Result<bool, DbError> {
    let updated = sqlx::query(
        "UPDATE injections SET removed_at = $2 WHERE round_id = $1 AND removed_at IS NULL",
    )
    .bind(round.0)
    .bind(at)
    .execute(db)
    .await?;
    Ok(updated.rows_affected() >= 1)
}

/// Records that one pending fault of `round` was removed at `at`: its
/// second fault with `second`, its first one otherwise. The other one stays
/// pending.
///
/// Returns `false`, and changes nothing, when that fault is not pending.
pub async fn mark_one_removed(
    db: impl PgExecutor<'_>,
    round: RoundId,
    second: bool,
    at: Timestamp,
) -> Result<bool, DbError> {
    let updated = sqlx::query(
        "UPDATE injections SET removed_at = $3 \
         WHERE round_id = $1 AND removed_at IS NULL \
           AND COALESCE((injection ->> 'second')::boolean, false) = $2",
    )
    .bind(round.0)
    .bind(second)
    .bind(at)
    .execute(db)
    .await?;
    Ok(updated.rows_affected() == 1)
}

/// Returns the faults that may still be in the cluster, oldest first.
pub async fn pending(db: impl PgExecutor<'_>) -> Result<Vec<Injection>, DbError> {
    let records: Vec<Json<Value>> =
        sqlx::query_scalar("SELECT injection FROM injections WHERE removed_at IS NULL ORDER BY id")
            .fetch_all(db)
            .await?;

    records
        .into_iter()
        .map(|Json(record)| {
            serde_json::from_value(record).map_err(|error| DbError::InvalidStoredValue {
                column: "injections.injection",
                reason: error.to_string(),
            })
        })
        .collect()
}
