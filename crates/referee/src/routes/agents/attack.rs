//! `POST /agents/rounds/{id}/attack`: Red's attack. Red only, in its turn.
//! A refused attack is an answer, with its reason.

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use common::agent_api::AttackResponse;
use common::{Attack, Side};

use super::{body, idempotency_key, only, round_id, AgentError, Caller};
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/rounds/{id}/attack", post(attack))
}

async fn attack(
    State(state): State<AppState>,
    Caller(side): Caller,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Bytes, BytesRejection>,
) -> Result<Json<AttackResponse>, AgentError> {
    let round = round_id(path)?;
    let key = idempotency_key(&headers)?;
    let attack: Attack = body(payload, "an attack")?;
    only(Side::Red, side, "the attack")?;
    Ok(Json(state.engine.attack(round, key, attack).await?))
}
