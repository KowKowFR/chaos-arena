//! Queries on the `rounds` table.

use common::read_api::RoundPlayers;
use common::{Phase, Round, RoundId, Score, Side, Timestamp, TournamentId};
use sqlx::postgres::PgRow;
use sqlx::types::Uuid;
use sqlx::{PgExecutor, Row};

use super::{from_stored, parse_name, DbError};

/// `SELECT` of every column [`from_row`] reads, followed by the rest of the
/// query. SQL must be a literal for `sqlx`, so the shared part is a macro.
macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT id, tournament_id, number, phase, red_score, blue_score, winner, \
                    opened_at, finished_at, phase_since \
             FROM rounds ",
            $rest
        )
    };
}

/// A round with the instant it entered its current phase, which the timeout
/// of the phase runs from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRound {
    /// The round.
    pub round: Round,
    /// When the round entered `round.phase`: its opening for a round in
    /// `open`, its end for a finished round.
    pub phase_since: Timestamp,
}

/// Stores a new round.
///
/// The round enters its phase when it is stored: `phase_since` is its end
/// when it is stored finished, its opening otherwise.
pub async fn insert(db: impl PgExecutor<'_>, round: &Round) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO rounds \
             (id, tournament_id, number, phase, red_score, blue_score, winner, \
              opened_at, finished_at, phase_since) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, COALESCE($9, $8))",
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

/// Records who played each side of a round, once, right after it is
/// inserted (migration `0006`).
pub async fn record_players(
    db: impl PgExecutor<'_>,
    id: RoundId,
    players: &RoundPlayers,
) -> Result<(), DbError> {
    let red = serde_json::to_value(&players.red).map_err(|error| DbError::InvalidStoredValue {
        column: "rounds.red_player",
        reason: error.to_string(),
    })?;
    let blue =
        serde_json::to_value(&players.blue).map_err(|error| DbError::InvalidStoredValue {
            column: "rounds.blue_player",
            reason: error.to_string(),
        })?;
    sqlx::query("UPDATE rounds SET red_player = $2, blue_player = $3 WHERE id = $1")
        .bind(id.0)
        .bind(red)
        .bind(blue)
        .execute(db)
        .await?;
    Ok(())
}

/// Reads the players stored in `red_player` and `blue_player` of a row;
/// `None` for a round stored before they were.
pub(crate) fn players_from_row(row: &PgRow) -> Result<Option<RoundPlayers>, DbError> {
    let red: Option<serde_json::Value> = row.try_get("red_player")?;
    let blue: Option<serde_json::Value> = row.try_get("blue_player")?;
    let (Some(red), Some(blue)) = (red, blue) else {
        return Ok(None);
    };
    let read = |column: &'static str, value| DbError::InvalidStoredValue {
        column,
        reason: format!("{value}"),
    };
    Ok(Some(RoundPlayers {
        red: serde_json::from_value(red).map_err(|error| read("rounds.red_player", error))?,
        blue: serde_json::from_value(blue).map_err(|error| read("rounds.blue_player", error))?,
    }))
}

/// Returns a round, or `None` when it does not exist.
pub async fn find(db: impl PgExecutor<'_>, id: RoundId) -> Result<Option<Round>, DbError> {
    Ok(find_stored(db, id).await?.map(|stored| stored.round))
}

/// Returns a round with the start of its phase, or `None` when it does not
/// exist.
pub async fn find_stored(
    db: impl PgExecutor<'_>,
    id: RoundId,
) -> Result<Option<StoredRound>, DbError> {
    let row = sqlx::query(select!("WHERE id = $1"))
        .bind(id.0)
        .fetch_optional(db)
        .await?;
    row.as_ref().map(from_row).transpose()
}

/// Returns the most recently opened round of any tournament, or `None` when
/// no round was ever opened.
pub async fn latest(db: impl PgExecutor<'_>) -> Result<Option<StoredRound>, DbError> {
    let row = sqlx::query(select!("ORDER BY opened_at DESC, number DESC LIMIT 1"))
        .fetch_optional(db)
        .await?;
    row.as_ref().map(from_row).transpose()
}

/// Returns the round of `tournament` with the highest number, or `None` when
/// the tournament has no round yet.
pub async fn last_of_tournament(
    db: impl PgExecutor<'_>,
    tournament: TournamentId,
) -> Result<Option<StoredRound>, DbError> {
    let row = sqlx::query(select!(
        "WHERE tournament_id = $1 ORDER BY number DESC LIMIT 1"
    ))
    .bind(tournament.0)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(from_row).transpose()
}

/// Moves a round that is not finished to `phase`, entered at `since`.
///
/// Returns `false`, and changes nothing, when the round does not exist or is
/// already finished. Finishing a round is [`finish`]: `phase` must not be
/// [`Phase::Finished`], or the update fails with `rounds_finished_at_check`.
pub async fn set_phase(
    db: impl PgExecutor<'_>,
    id: RoundId,
    phase: Phase,
    since: Timestamp,
) -> Result<bool, DbError> {
    let updated = sqlx::query(
        "UPDATE rounds SET phase = $2, phase_since = $3 \
         WHERE id = $1 AND phase <> 'finished'",
    )
    .bind(id.0)
    .bind(phase.as_str())
    .bind(since)
    .execute(db)
    .await?;
    Ok(updated.rows_affected() == 1)
}

/// Finishes a round at `finished_at`, with its winner and its final score.
///
/// Returns `false`, and changes nothing, when the round does not exist or is
/// already finished.
pub async fn finish(
    db: impl PgExecutor<'_>,
    id: RoundId,
    finished_at: Timestamp,
    winner: Option<Side>,
    score: Score,
) -> Result<bool, DbError> {
    let updated = sqlx::query(
        "UPDATE rounds \
         SET phase = 'finished', finished_at = $2, phase_since = $2, winner = $3, \
             red_score = $4, blue_score = $5 \
         WHERE id = $1 AND phase <> 'finished'",
    )
    .bind(id.0)
    .bind(finished_at)
    .bind(winner.map(Side::as_str))
    .bind(score.red)
    .bind(score.blue)
    .execute(db)
    .await?;
    Ok(updated.rows_affected() == 1)
}

/// Records the score of a round that is not finished: its points so far.
///
/// Returns `false`, and changes nothing, when the round does not exist or is
/// already finished: a final score is written by [`finish`].
pub async fn set_score(
    db: impl PgExecutor<'_>,
    id: RoundId,
    score: Score,
) -> Result<bool, DbError> {
    let updated = sqlx::query(
        "UPDATE rounds SET red_score = $2, blue_score = $3 \
         WHERE id = $1 AND phase <> 'finished'",
    )
    .bind(id.0)
    .bind(score.red)
    .bind(score.blue)
    .execute(db)
    .await?;
    Ok(updated.rows_affected() == 1)
}

/// The sum of the scores of the rounds of a tournament, the one being played
/// included; zero for a tournament without a round. A sum beyond the range
/// of a score is capped at it.
pub async fn tournament_score(
    db: impl PgExecutor<'_>,
    tournament: TournamentId,
) -> Result<Score, DbError> {
    let (red, blue): (i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(red_score), 0)::bigint, COALESCE(SUM(blue_score), 0)::bigint \
         FROM rounds WHERE tournament_id = $1",
    )
    .bind(tournament.0)
    .fetch_one(db)
    .await?;

    let capped = |sum: i64| i32::try_from(sum).unwrap_or(if sum < 0 { i32::MIN } else { i32::MAX });
    Ok(Score {
        red: capped(red),
        blue: capped(blue),
    })
}

/// Marks a finished round as stopped: the operator stopped its tournament
/// while it was played (migration `0005`). Written in the transaction that
/// finishes it.
///
/// Returns `false`, and changes nothing, when the round does not exist, is
/// not finished, or has a winner.
pub async fn mark_stopped(db: impl PgExecutor<'_>, id: RoundId) -> Result<bool, DbError> {
    let updated = sqlx::query(
        "UPDATE rounds SET stopped = true \
         WHERE id = $1 AND phase = 'finished' AND winner IS NULL",
    )
    .bind(id.0)
    .execute(db)
    .await?;
    Ok(updated.rows_affected() == 1)
}

/// Whether a round ended because its tournament was stopped, or `None` when
/// it does not exist.
pub async fn find_stopped(db: impl PgExecutor<'_>, id: RoundId) -> Result<Option<bool>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT stopped FROM rounds WHERE id = $1")
            .bind(id.0)
            .fetch_optional(db)
            .await?,
    )
}

/// What the scoring decided about a finished round (migration `0003`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScoringFacts {
    /// When the scoring counts the fault as detected; `None` when it was
    /// not.
    pub detected_at: Option<Timestamp>,
    /// Whether the attack was effective; `None` for a round without an
    /// attack.
    pub attack_effective: Option<bool>,
}

/// Records what the scoring decided about a finished round, in the
/// transaction that finishes it.
///
/// Returns `false`, and changes nothing, when the round does not exist or is
/// not finished.
pub async fn record_facts(
    db: impl PgExecutor<'_>,
    id: RoundId,
    facts: ScoringFacts,
) -> Result<bool, DbError> {
    let updated = sqlx::query(
        "UPDATE rounds SET detected_at = $2, attack_effective = $3 \
         WHERE id = $1 AND phase = 'finished'",
    )
    .bind(id.0)
    .bind(facts.detected_at)
    .bind(facts.attack_effective)
    .execute(db)
    .await?;
    Ok(updated.rows_affected() == 1)
}

/// What the scoring decided about a round, or `None` when it does not exist.
/// Both facts are `None` until the round is finished.
pub async fn find_facts(
    db: impl PgExecutor<'_>,
    id: RoundId,
) -> Result<Option<ScoringFacts>, DbError> {
    let row: Option<(Option<Timestamp>, Option<bool>)> =
        sqlx::query_as("SELECT detected_at, attack_effective FROM rounds WHERE id = $1")
            .bind(id.0)
            .fetch_optional(db)
            .await?;

    Ok(row.map(|(detected_at, attack_effective)| ScoringFacts {
        detected_at,
        attack_effective,
    }))
}

fn from_row(row: &PgRow) -> Result<StoredRound, DbError> {
    let winner: Option<String> = row.try_get("winner")?;

    let round = Round {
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
    };
    Ok(StoredRound {
        round,
        phase_since: row.try_get::<Timestamp, _>("phase_since")?,
    })
}
