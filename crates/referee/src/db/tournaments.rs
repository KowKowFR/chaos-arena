//! Queries on the `tournaments` table.

use common::read_api::{Tournament, TournamentConfig};
use common::{Timestamp, TournamentId};
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::types::{Json, Uuid};
use sqlx::{PgExecutor, Row};

use super::DbError;
use crate::scoring::ScoringRules;

/// Stores a new tournament with its configuration.
///
/// The configuration is kept as the JSON it was submitted as; the schema does
/// not depend on its shape.
pub async fn insert(
    db: impl PgExecutor<'_>,
    id: TournamentId,
    config: &Value,
) -> Result<(), DbError> {
    sqlx::query("INSERT INTO tournaments (id, config) VALUES ($1, $2)")
        .bind(id.0)
        .bind(Json(config))
        .execute(db)
        .await?;
    Ok(())
}

/// Stores a tournament as the referee runs it: the configuration it parsed,
/// every default and the seed of a random Red filled in, and the instants of
/// the [`Tournament`].
pub async fn create(db: impl PgExecutor<'_>, tournament: &Tournament) -> Result<(), DbError> {
    let config = serde_json::to_value(&tournament.config).map_err(|source| DbError::Encode {
        field: "config",
        source,
    })?;

    sqlx::query(
        "INSERT INTO tournaments (id, config, created_at, ended_at, stop_reason) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(tournament.id.0)
    .bind(Json(config))
    .bind(tournament.created_at)
    .bind(tournament.ended_at)
    .bind(tournament.stop_reason.as_deref())
    .execute(db)
    .await?;
    Ok(())
}

/// Returns the configuration of a tournament, or `None` when it does not
/// exist.
pub async fn find_config(
    db: impl PgExecutor<'_>,
    id: TournamentId,
) -> Result<Option<Value>, DbError> {
    let config: Option<Json<Value>> =
        sqlx::query_scalar("SELECT config FROM tournaments WHERE id = $1")
            .bind(id.0)
            .fetch_optional(db)
            .await?;
    Ok(config.map(|Json(config)| config))
}

/// Returns a tournament, its configuration read as a [`TournamentConfig`],
/// or `None` when it does not exist.
///
/// Fails with [`DbError::InvalidStoredValue`] when the stored configuration
/// is not one: the row was not written by [`create`].
pub async fn find(
    db: impl PgExecutor<'_>,
    id: TournamentId,
) -> Result<Option<Tournament>, DbError> {
    let row = sqlx::query(
        "SELECT id, config, created_at, ended_at, stop_reason FROM tournaments WHERE id = $1",
    )
    .bind(id.0)
    .fetch_optional(db)
    .await?;
    row.as_ref().map(from_row).transpose()
}

/// Returns the tournaments that are running (no end), the most recently
/// created first.
///
/// The referee runs one tournament at a time: more than one is what a
/// referee that stopped in the middle of creating one, or a hand-made row,
/// leaves behind.
pub async fn running(db: impl PgExecutor<'_>) -> Result<Vec<TournamentId>, DbError> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM tournaments WHERE ended_at IS NULL ORDER BY created_at DESC, id DESC",
    )
    .fetch_all(db)
    .await?;
    Ok(ids.into_iter().map(TournamentId).collect())
}

/// Ends a running tournament at `ended_at`: `finished` without a stop reason,
/// `stopped` with one.
///
/// Returns `false`, and changes nothing, when the tournament does not exist
/// or has already ended.
pub async fn end(
    db: impl PgExecutor<'_>,
    id: TournamentId,
    ended_at: Timestamp,
    stop_reason: Option<&str>,
) -> Result<bool, DbError> {
    let updated = sqlx::query(
        "UPDATE tournaments SET ended_at = $2, stop_reason = $3 \
         WHERE id = $1 AND ended_at IS NULL",
    )
    .bind(id.0)
    .bind(ended_at)
    .bind(stop_reason)
    .execute(db)
    .await?;
    Ok(updated.rows_affected() == 1)
}

/// Records the rules a tournament is scored with, as the JSON of its
/// [`ScoringRules`] (migration `0003`).
///
/// Returns `false`, and changes nothing, when the tournament does not exist.
pub async fn set_scoring(
    db: impl PgExecutor<'_>,
    id: TournamentId,
    rules: &ScoringRules,
) -> Result<bool, DbError> {
    let scoring = serde_json::to_value(rules).map_err(|source| DbError::Encode {
        field: "scoring",
        source,
    })?;

    let updated = sqlx::query("UPDATE tournaments SET scoring = $2 WHERE id = $1")
        .bind(id.0)
        .bind(Json(scoring))
        .execute(db)
        .await?;
    Ok(updated.rows_affected() == 1)
}

/// Returns the rules a tournament is scored with, or `None` when it has none
/// or does not exist. The fault catalogue of the rules is the standard one.
///
/// Fails with [`DbError::InvalidStoredValue`] when the stored rules are not
/// a [`ScoringRules`]: written by a newer version of the referee.
pub async fn find_scoring(
    db: impl PgExecutor<'_>,
    id: TournamentId,
) -> Result<Option<ScoringRules>, DbError> {
    let scoring: Option<Option<Json<Value>>> =
        sqlx::query_scalar("SELECT scoring FROM tournaments WHERE id = $1")
            .bind(id.0)
            .fetch_optional(db)
            .await?;

    scoring
        .flatten()
        .map(|Json(scoring)| {
            serde_json::from_value(scoring).map_err(|error| DbError::InvalidStoredValue {
                column: "tournaments.scoring",
                reason: error.to_string(),
            })
        })
        .transpose()
}

/// How many tournaments belong to `series`, whatever their status.
pub async fn count_in_series(db: impl PgExecutor<'_>, series: &str) -> Result<u64, DbError> {
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM tournaments WHERE config->>'series' = $1")
            .bind(series)
            .fetch_one(db)
            .await?;
    super::from_stored("count", count)
}

fn from_row(row: &PgRow) -> Result<Tournament, DbError> {
    let Json(config): Json<Value> = row.try_get("config")?;
    let config: TournamentConfig =
        serde_json::from_value(config).map_err(|error| DbError::InvalidStoredValue {
            column: "tournaments.config",
            reason: error.to_string(),
        })?;

    Ok(Tournament::new(
        TournamentId(row.try_get::<Uuid, _>("id")?),
        config,
        row.try_get::<Timestamp, _>("created_at")?,
        row.try_get::<Option<Timestamp>, _>("ended_at")?,
        row.try_get::<Option<String>, _>("stop_reason")?,
    ))
}
