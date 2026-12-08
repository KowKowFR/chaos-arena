//! `POST /agents/rounds/{id}/diagnosis`: Blue's diagnosis, a typed `declare`
//! tool call. Blue only, in its turn.

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use common::agent_api::ToolResponse;
use common::{Diagnosis, Side};

use super::{body, idempotency_key, only, round_id, AgentError, Caller};
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/rounds/{id}/diagnosis", post(diagnosis))
}

async fn diagnosis(
    State(state): State<AppState>,
    Caller(side): Caller,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Bytes, BytesRejection>,
) -> Result<Json<ToolResponse>, AgentError> {
    let round = round_id(path)?;
    let key = idempotency_key(&headers)?;
    let diagnosis: Diagnosis = body(payload, "a diagnosis")?;
    only(Side::Blue, side, "the diagnosis")?;
    Ok(Json(state.engine.diagnosis(round, key, diagnosis).await?))
}
