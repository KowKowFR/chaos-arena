//! Queries on the `llm_calls` table: the usage of the agents' model calls.

use common::{LlmUsage, RoundId};
use sqlx::postgres::PgRow;
use sqlx::types::Uuid;
use sqlx::{PgExecutor, Row};

use super::{from_stored, parse_name, to_bigint, DbError};

/// Stores the usage of one model call.
///
/// Fails with the constraint `llm_calls_round_id_fkey` when the round does not
/// exist.
pub async fn insert(db: impl PgExecutor<'_>, usage: &LlmUsage) -> Result<(), DbError> {
    let input_tokens = to_bigint("input_tokens", usage.input_tokens)?;
    let output_tokens = to_bigint("output_tokens", usage.output_tokens)?;
    let cache_creation_input_tokens = to_bigint(
        "cache_creation_input_tokens",
        usage.cache_creation_input_tokens,
    )?;
    let cache_read_input_tokens =
        to_bigint("cache_read_input_tokens", usage.cache_read_input_tokens)?;
    let duration_ms = to_bigint("duration_ms", usage.duration_ms)?;
    let cost_micro_usd = to_bigint("cost_micro_usd", usage.cost_micro_usd)?;

    sqlx::query(
        "INSERT INTO llm_calls \
             (round_id, side, model, input_tokens, output_tokens, \
              cache_creation_input_tokens, cache_read_input_tokens, duration_ms, \
              cost_micro_usd) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(usage.round_id.0)
    .bind(usage.side.as_str())
    .bind(&usage.model)
    .bind(input_tokens)
    .bind(output_tokens)
    .bind(cache_creation_input_tokens)
    .bind(cache_read_input_tokens)
    .bind(duration_ms)
    .bind(cost_micro_usd)
    .execute(db)
    .await?;
    Ok(())
}

/// Returns the model calls of a round, in the order they were stored.
pub async fn list_for_round(
    db: impl PgExecutor<'_>,
    round_id: RoundId,
) -> Result<Vec<LlmUsage>, DbError> {
    let rows = sqlx::query(
        "SELECT round_id, side, model, input_tokens, output_tokens, \
                cache_creation_input_tokens, cache_read_input_tokens, duration_ms, \
                cost_micro_usd \
         FROM llm_calls WHERE round_id = $1 ORDER BY id",
    )
    .bind(round_id.0)
    .fetch_all(db)
    .await?;
    rows.iter().map(from_row).collect()
}

fn from_row(row: &PgRow) -> Result<LlmUsage, DbError> {
    let unsigned = |column: &'static str, name: &str| -> Result<u64, DbError> {
        from_stored(column, row.try_get::<i64, _>(name)?)
    };

    Ok(LlmUsage {
        round_id: RoundId(row.try_get::<Uuid, _>("round_id")?),
        side: parse_name("llm_calls.side", row.try_get("side")?)?,
        model: row.try_get("model")?,
        input_tokens: unsigned("llm_calls.input_tokens", "input_tokens")?,
        output_tokens: unsigned("llm_calls.output_tokens", "output_tokens")?,
        cache_creation_input_tokens: unsigned(
            "llm_calls.cache_creation_input_tokens",
            "cache_creation_input_tokens",
        )?,
        cache_read_input_tokens: unsigned(
            "llm_calls.cache_read_input_tokens",
            "cache_read_input_tokens",
        )?,
        duration_ms: unsigned("llm_calls.duration_ms", "duration_ms")?,
        cost_micro_usd: unsigned("llm_calls.cost_micro_usd", "cost_micro_usd")?,
    })
}
