//! Queries on the `rounds` table.

use common::{Round, RoundId, Score, Timestamp, TournamentId};
use sqlx::postgres::PgRow;
use sqlx::types::Uuid;
use sqlx::{PgExecutor, Row};

use super::{from_stored, parse_name, DbError};

/// Stores a new round.
pub async fn insert(db: impl PgExecutor<'_>, round: &Round) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO rounds \
             (id, tournament_id, number, phase, red_score, blue_score, winner, \
              opened_at, finished_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(round.id.0)
    .bind(round.tournament_id.0)
    .bind(i64::from(round.number))
    .bind(round.phase.as_str())
    .bind(round.score.red)
    .bind(round.score.blue)
    .bind(round.winner.map(common::Side::as_str))
    .bind(round.opened_at)
    .bind(round.finished_at)
    .execute(db)
    .await?;
    Ok(())
}

/// Returns a round, or `None` when it does not exist.
pub async fn find(db: impl PgExecutor<'_>, id: RoundId) -> Result<Option<Round>, DbError> {
    let row = sqlx::query(
        "SELECT id, tournament_id, number, phase, red_score, blue_score, winner, \
                opened_at, finished_at \
         FROM rounds WHERE id = $1",
    )
    .bind(id.0)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(from_row).transpose()
}

fn from_row(row: &PgRow) -> Result<Round, DbError> {
    let winner: Option<String> = row.try_get("winner")?;

    Ok(Round {
        id: RoundId(row.try_get::<Uuid, _>("id")?),
        tournament_id: TournamentId(row.try_get::<Uuid, _>("tournament_id")?),
        number: from_stored("rounds.number", row.try_get::<i64, _>("number")?)?,
        phase: parse_name("rounds.phase", row.try_get("phase")?)?,
        score: Score {
            red: row.try_get("red_score")?,
            blue: row.try_get("blue_score")?,
        },
        winner: winner
            .map(|winner| parse_name("rounds.winner", &winner))
            .transpose()?,
        opened_at: row.try_get::<Timestamp, _>("opened_at")?,
        finished_at: row.try_get::<Option<Timestamp>, _>("finished_at")?,
    })
}
