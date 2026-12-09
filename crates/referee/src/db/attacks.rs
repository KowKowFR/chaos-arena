//! Queries on the `attacks` table: Red's hidden answer sheets.

use common::agent_api::PastAttack;
use common::{Attack, Fault, FaultKind, RoundId, TournamentId};
use sqlx::postgres::PgRow;
use sqlx::{PgExecutor, Row};

use super::{from_stored, parse_name, DbError};

/// Stores the attack of a round, its second fault in the `second_*`
/// columns when it combines two.
///
/// A round has one attack: a second insert for the same round fails with the
/// constraint `attacks_pkey`.
pub async fn insert(
    db: impl PgExecutor<'_>,
    round_id: RoundId,
    attack: &Attack,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO attacks (round_id, kind, target, intensity, justification, \
                              second_kind, second_target, second_intensity) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(round_id.0)
    .bind(attack.kind.as_str())
    .bind(attack.target.as_str())
    .bind(attack.intensity.map(i64::from))
    .bind(&attack.justification)
    .bind(attack.second.map(|second| second.kind.as_str()))
    .bind(attack.second.map(|second| second.target.as_str()))
    .bind(
        attack
            .second
            .and_then(|second| second.intensity)
            .map(i64::from),
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Returns the attack of a round, or `None` when Red has not attacked yet.
pub async fn find(db: impl PgExecutor<'_>, round_id: RoundId) -> Result<Option<Attack>, DbError> {
    let row = sqlx::query(
        "SELECT kind, target, intensity, justification, \
                second_kind, second_target, second_intensity \
         FROM attacks WHERE round_id = $1",
    )
    .bind(round_id.0)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(from_row).transpose()
}

/// Returns the kinds of the attack of round `number` of `tournament`: one,
/// two for a combined attack, none when that round does not exist or had no
/// attack.
///
/// "Same kind not twice in a row" asks for round `n - 1` when Red plays
/// round `n`.
pub async fn kinds_of_round(
    db: impl PgExecutor<'_>,
    tournament: TournamentId,
    number: u32,
) -> Result<Vec<FaultKind>, DbError> {
    let kinds: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT a.kind, a.second_kind FROM rounds r JOIN attacks a ON a.round_id = r.id \
         WHERE r.tournament_id = $1 AND r.number = $2",
    )
    .bind(tournament.0)
    .bind(i64::from(number))
    .fetch_optional(db)
    .await?;
    let Some((first, second)) = kinds else {
        return Ok(Vec::new());
    };
    let mut kinds = vec![parse_name("attacks.kind", &first)?];
    if let Some(second) = second {
        kinds.push(parse_name("attacks.second_kind", &second)?);
    }
    Ok(kinds)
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
                a.second_kind, a.second_target, a.second_intensity, \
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

/// The attack of a row that has the columns of `attacks`, the `second_*`
/// ones included.
pub(super) fn from_row(row: &PgRow) -> Result<Attack, DbError> {
    let intensity: Option<i64> = row.try_get("intensity")?;
    let second_kind: Option<String> = row.try_get("second_kind")?;
    let second_target: Option<String> = row.try_get("second_target")?;
    let second_intensity: Option<i64> = row.try_get("second_intensity")?;
    let second = match (second_kind, second_target) {
        (Some(kind), Some(target)) => Some(Fault {
            kind: parse_name("attacks.second_kind", &kind)?,
            target: parse_name("attacks.second_target", &target)?,
            intensity: second_intensity
                .map(|intensity| from_stored("attacks.second_intensity", intensity))
                .transpose()?,
        }),
        _ => None,
    };

    Ok(Attack {
        kind: parse_name("attacks.kind", row.try_get("kind")?)?,
        target: parse_name("attacks.target", row.try_get("target")?)?,
        intensity: intensity
            .map(|intensity| from_stored("attacks.intensity", intensity))
            .transpose()?,
        justification: row.try_get("justification")?,
        second,
    })
}
