//! Endpoints called by the Red and Blue agents, served under `/agents`.
//!
//! To add an endpoint: create `routes/agents/<name>.rs` with a
//! `pub(super) fn router() -> Router<AppState>` whose paths are relative to
//! `/agents`, declare the module here and merge its router below. Handlers
//! return `Result<_, ApiError>`.

use axum::Router;

use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new()
}
