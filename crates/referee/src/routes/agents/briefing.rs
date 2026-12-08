//! `GET /agents/rounds/{id}/briefing`: what Red decides from. Red only, in
//! its turn; Blue gets `wrong_side`, always.

use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use common::agent_api::RedBriefing;
use common::Side;

use super::{only, round_id, AgentError, Caller};
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/rounds/{id}/briefing", get(briefing))
}

async fn briefing(
    State(state): State<AppState>,
    Caller(side): Caller,
    path: Result<Path<String>, PathRejection>,
) -> Result<Json<RedBriefing>, AgentError> {
    let round = round_id(path)?;
    only(Side::Red, side, "the briefing")?;
    Ok(Json(state.engine.briefing(round).await?))
}
