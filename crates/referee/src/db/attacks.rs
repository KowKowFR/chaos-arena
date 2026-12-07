//! Queries on the `attacks` table: Red's hidden answer sheets.

use common::{Attack, RoundId};
use sqlx::postgres::PgRow;
use sqlx::{PgExecutor, Row};

use super::{from_stored, parse_name, DbError};

/// Stores the attack of a round.
///
/// A round has one attack: a second insert for the same round fails with the
/// constraint `attacks_pkey`.
pub async fn insert(
    db: impl PgExecutor<'_>,
    round_id: RoundId,
    attack: &Attack,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO attacks (round_id, kind, target, intensity, justification) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(round_id.0)
    .bind(attack.kind.as_str())
    .bind(attack.target.as_str())
    .bind(attack.intensity.map(i64::from))
    .bind(&attack.justification)
    .execute(db)
    .await?;
    Ok(())
}

/// Returns the attack of a round, or `None` when Red has not attacked yet.
pub async fn find(db: impl PgExecutor<'_>, round_id: RoundId) -> Result<Option<Attack>, DbError> {
    let row = sqlx::query(
        "SELECT kind, target, intensity, justification FROM attacks WHERE round_id = $1",
    )
    .bind(round_id.0)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(from_row).transpose()
}

fn from_row(row: &PgRow) -> Result<Attack, DbError> {
    let intensity: Option<i64> = row.try_get("intensity")?;

    Ok(Attack {
        kind: parse_name("attacks.kind", row.try_get("kind")?)?,
        target: parse_name("attacks.target", row.try_get("target")?)?,
        intensity: intensity
            .map(|intensity| from_stored("attacks.intensity", intensity))
            .transpose()?,
        justification: row.try_get("justification")?,
    })
}
