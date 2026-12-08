//! `POST /agents/usage`: the usage of one model call. Both sides, in every
//! phase, `finished` included: a call that ended after its round still cost
//! its tokens. The `Idempotency-Key` is the identity of the call, so a call
//! reported again is stored once.

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::Router;
use common::agent_api::ErrorCode;
use common::LlmUsage;

use super::{body, idempotency_key, AgentError, Caller};
use crate::state::AppState;

/// The largest count, duration or cost the referee stores: the largest
/// `bigint` of its database.
const MAX_STORED: u64 = i64::MAX.unsigned_abs();

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/usage", post(usage))
}

/// `204` without a body, for a new record and for a record sent again with
/// its key alike.
async fn usage(
    State(state): State<AppState>,
    Caller(side): Caller,
    headers: HeaderMap,
    payload: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, AgentError> {
    let key = idempotency_key(&headers)?;
    let usage: LlmUsage = body(payload, "a usage record")?;
    if let Some(problem) = unstorable(&usage) {
        return Err(AgentError::invalid(problem));
    }
    if usage.side != side {
        return Err(AgentError::new(
            ErrorCode::WrongSide,
            format!("the usage record names {}, the key is {side}'s", usage.side),
        ));
    }
    state.engine.report_usage(side, key, usage).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Why a record cannot be stored, or `None` when it can.
///
/// A record the database would refuse is refused here, as a request that
/// cannot be read: answered `500`, it would be sent again and again by an
/// agent, which retries server errors without end. Such a record is a bug of
/// the agent: no model call comes near these bounds.
fn unstorable(usage: &LlmUsage) -> Option<String> {
    let numbers = [
        ("input_tokens", usage.input_tokens),
        ("output_tokens", usage.output_tokens),
        (
            "cache_creation_input_tokens",
            usage.cache_creation_input_tokens,
        ),
        ("cache_read_input_tokens", usage.cache_read_input_tokens),
        ("duration_ms", usage.duration_ms),
        ("cost_micro_usd", usage.cost_micro_usd),
    ];
    if let Some((field, value)) = numbers.into_iter().find(|(_, value)| *value > MAX_STORED) {
        return Some(format!(
            "`{field}` is {value}: the referee stores at most {MAX_STORED}"
        ));
    }
    if usage.model.contains('\0') {
        return Some(
            "`model` contains the character U+0000, which the referee cannot store".to_owned(),
        );
    }
    None
}

#[cfg(test)]
mod tests;
