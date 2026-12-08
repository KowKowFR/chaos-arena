//! Queries on the `llm_calls` table: the usage of the agents' model calls.
//!
//! One row per model call: the agent identifies the call with the
//! `Idempotency-Key` it reports it with, and the table holds a key once per
//! side. Totals are never stored; [`totals_for_round`] adds the rows up.

use common::agent_api::IdempotencyKey;
use common::read_api::{UsageBySide, UsageTotals};
use common::{LlmUsage, RoundId, Side, Timestamp};
use sqlx::postgres::PgRow;
use sqlx::types::Uuid;
use sqlx::{PgExecutor, Row};

use super::{from_stored, parse_name, to_bigint, DbError};

/// Stores the usage of one model call, reported with `key` and received by
/// the referee at `received_at` (its `created_at`).
///
/// Fails with the constraint `llm_calls_round_id_fkey` when the round does not
/// exist, and with `llm_calls_side_idempotency_key_key` when the side already
/// reported a call with this key.
pub async fn insert(
    db: impl PgExecutor<'_>,
    key: IdempotencyKey,
    usage: &LlmUsage,
    received_at: Timestamp,
) -> Result<(), DbError> {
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
             (round_id, side, idempotency_key, model, input_tokens, output_tokens, \
              cache_creation_input_tokens, cache_read_input_tokens, duration_ms, \
              cost_micro_usd, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(usage.round_id.0)
    .bind(usage.side.as_str())
    .bind(key.0)
    .bind(&usage.model)
    .bind(input_tokens)
    .bind(output_tokens)
    .bind(cache_creation_input_tokens)
    .bind(cache_read_input_tokens)
    .bind(duration_ms)
    .bind(cost_micro_usd)
    .bind(received_at)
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

/// The usage of a round: the sums of its calls, for each side and for both,
/// with the calls reported after its end.
///
/// One statement, so the totals are those of one moment. A sum larger than
/// the largest `bigint` is given as that value, the way [`UsageTotals`]
/// saturates.
pub async fn totals_for_round(
    db: impl PgExecutor<'_>,
    round_id: RoundId,
) -> Result<UsageBySide, DbError> {
    let rows = sqlx::query(
        "SELECT side, count(*) AS calls, \
                LEAST(sum(input_tokens), 9223372036854775807)::bigint AS input_tokens, \
                LEAST(sum(output_tokens), 9223372036854775807)::bigint AS output_tokens, \
                LEAST(sum(cache_creation_input_tokens), 9223372036854775807)::bigint \
                    AS cache_creation_input_tokens, \
                LEAST(sum(cache_read_input_tokens), 9223372036854775807)::bigint \
                    AS cache_read_input_tokens, \
                LEAST(sum(duration_ms), 9223372036854775807)::bigint AS duration_ms, \
                LEAST(sum(cost_micro_usd), 9223372036854775807)::bigint AS cost_micro_usd \
         FROM llm_calls WHERE round_id = $1 GROUP BY side",
    )
    .bind(round_id.0)
    .fetch_all(db)
    .await?;

    let mut usage = UsageBySide::default();
    for row in &rows {
        let side: Side = parse_name("llm_calls.side", row.try_get("side")?)?;
        let totals = totals_from_row(row)?;
        match side {
            Side::Red => usage.red = totals,
            Side::Blue => usage.blue = totals,
        }
        usage.total.merge(&totals);
    }
    Ok(usage)
}

fn totals_from_row(row: &PgRow) -> Result<UsageTotals, DbError> {
    let unsigned = |column: &'static str, name: &str| -> Result<u64, DbError> {
        from_stored(column, row.try_get::<i64, _>(name)?)
    };

    let input_tokens = unsigned("llm_calls.input_tokens", "input_tokens")?;
    let output_tokens = unsigned("llm_calls.output_tokens", "output_tokens")?;
    let cache_creation_input_tokens = unsigned(
        "llm_calls.cache_creation_input_tokens",
        "cache_creation_input_tokens",
    )?;
    let cache_read_input_tokens = unsigned(
        "llm_calls.cache_read_input_tokens",
        "cache_read_input_tokens",
    )?;
    Ok(UsageTotals {
        calls: unsigned("llm_calls.id", "calls")?,
        input_tokens,
        output_tokens,
        cache_creation_input_tokens,
        cache_read_input_tokens,
        total_tokens: input_tokens
            .saturating_add(output_tokens)
            .saturating_add(cache_creation_input_tokens)
            .saturating_add(cache_read_input_tokens),
        duration_ms: unsigned("llm_calls.duration_ms", "duration_ms")?,
        cost_micro_usd: unsigned("llm_calls.cost_micro_usd", "cost_micro_usd")?,
    })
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
