//! Queries on the `tournaments` table.

use common::TournamentId;
use serde_json::Value;
use sqlx::types::Json;
use sqlx::PgExecutor;

use super::DbError;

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
