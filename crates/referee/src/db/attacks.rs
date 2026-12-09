//! Queries on the `attacks` table: Red's hidden answer sheets.

use common::agent_api::PastAttack;
use common::{Attack, FaultKind, RoundId, TournamentId};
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

/// Returns the kind of the attack of round `number` of `tournament`, or
/// `None` when that round does not exist or had no attack.
///
/// "Same kind not twice in a row" asks for round `n - 1` when Red plays
/// round `n`.
pub async fn kind_of_round(
    db: impl PgExecutor<'_>,
    tournament: TournamentId,
    number: u32,
) -> Result<Option<FaultKind>, DbError> {
    let kind: Option<String> = sqlx::query_scalar(
        "SELECT a.kind FROM rounds r JOIN attacks a ON a.round_id = r.id \
         WHERE r.tournament_id = $1 AND r.number = $2",
    )
    .bind(tournament.0)
    .bind(i64::from(number))
    .fetch_optional(db)
    .await?;
    kind.map(|kind| parse_name("attacks.kind", &kind))
        .transpose()
}

/// Returns Red's attacks in the finished rounds of `tournament` numbered
/// below `before`, oldest first, each with the grade of Blue's last
/// diagnosis in its round and the winner of the round: Red's history in its
/// briefing.
///
/// Rounds that ended without an attack are left out. Every round listed is
/// finished, so its answer sheet is no longer a secret.
pub async fn history(
    db: impl PgExecutor<'_>,
    tournament: TournamentId,
    before: u32,
) -> Result<Vec<PastAttack>, DbError> {
    let rows = sqlx::query(
        "SELECT r.number, r.winner, a.kind, a.target, a.intensity, a.justification, \
                (SELECT d.outcome FROM diagnoses d WHERE d.round_id = r.id \
                 ORDER BY d.attempt DESC LIMIT 1) AS last_outcome \
         FROM rounds r JOIN attacks a ON a.round_id = r.id \
         WHERE r.tournament_id = $1 AND r.number < $2 AND r.phase = 'finished' \
         ORDER BY r.number",
    )
    .bind(tournament.0)
    .bind(i64::from(before))
    .fetch_all(db)
    .await?;
    rows.iter().map(past_attack_from_row).collect()
}

fn past_attack_from_row(row: &PgRow) -> Result<PastAttack, DbError> {
    let winner: Option<String> = row.try_get("winner")?;
    let outcome: Option<String> = row.try_get("last_outcome")?;

    Ok(PastAttack {
        round_number: from_stored("rounds.number", row.try_get::<i64, _>("number")?)?,
        attack: from_row(row)?,
        diagnosis: outcome
            .map(|outcome| parse_name("diagnoses.outcome", &outcome))
            .transpose()?,
        winner: winner
            .map(|winner| parse_name("rounds.winner", &winner))
            .transpose()?,
    })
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
        second: None,
    })
}
