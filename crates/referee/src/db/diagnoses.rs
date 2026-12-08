//! Queries on the `diagnoses` table: Blue's graded attempts.
//!
//! A diagnosis is written together with the result of its `declare` call, by
//! [`tool_calls::record_result`](super::tool_calls::record_result).

use common::{Diagnosis, GradedDiagnosis, RoundId};
use sqlx::postgres::PgRow;
use sqlx::{PgExecutor, Row};

use super::{from_stored, parse_name, DbError};

/// Returns the graded diagnoses of a round, first attempt first.
pub async fn list_for_round(
    db: impl PgExecutor<'_>,
    round_id: RoundId,
) -> Result<Vec<GradedDiagnosis>, DbError> {
    let rows = sqlx::query(
        "SELECT service, kind, outcome, attempt, attempts_left \
         FROM diagnoses WHERE round_id = $1 ORDER BY attempt",
    )
    .bind(round_id.0)
    .fetch_all(db)
    .await?;
    rows.iter().map(from_row).collect()
}

/// How many diagnoses were graded in a round: the attempts Blue used.
pub async fn count_for_round(db: impl PgExecutor<'_>, round_id: RoundId) -> Result<u32, DbError> {
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM diagnoses WHERE round_id = $1")
        .bind(round_id.0)
        .fetch_one(db)
        .await?;
    from_stored("count", count)
}

/// Reads a graded diagnosis from the columns `service`, `kind`, `outcome`,
/// `attempt` and `attempts_left` of a row.
pub(super) fn from_row(row: &PgRow) -> Result<GradedDiagnosis, DbError> {
    Ok(GradedDiagnosis {
        diagnosis: Diagnosis {
            service: parse_name("diagnoses.service", row.try_get("service")?)?,
            kind: parse_name("diagnoses.kind", row.try_get("kind")?)?,
        },
        outcome: parse_name("diagnoses.outcome", row.try_get("outcome")?)?,
        attempt: from_stored("diagnoses.attempt", row.try_get::<i16, _>("attempt")?)?,
        attempts_left: from_stored(
            "diagnoses.attempts_left",
            row.try_get::<i16, _>("attempts_left")?,
        )?,
    })
}
