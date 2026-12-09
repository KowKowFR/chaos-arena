//! `POST /agents/rounds/{id}/tools`: one tool call. Both sides may send it,
//! in their own turn: Red its observation calls in `attack`, before it
//! attacks, Blue its calls in `in_progress`. The allow-lists of the engine
//! refuse an action or a `declare` of Red, and a call that breaks a rule of
//! the game is an answer with its verdict, not an error. A `declare` is
//! graded like a diagnosis.

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use common::agent_api::{ToolRequest, ToolResponse};

use super::{body, idempotency_key, round_id, AgentError, Caller};
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/rounds/{id}/tools", post(tools))
}

async fn tools(
    State(state): State<AppState>,
    Caller(side): Caller,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Bytes, BytesRejection>,
) -> Result<Json<ToolResponse>, AgentError> {
    let round = round_id(path)?;
    let key = idempotency_key(&headers)?;
    let request: ToolRequest = body(payload, "a tool request")?;
    Ok(Json(state.engine.tool(side, round, key, request).await?))
}
