//! Endpoints called by the web UI, served under `/api`.
//!
//! To add an endpoint: create `routes/api/<name>.rs` with a
//! `pub(super) fn router() -> Router<AppState>` whose paths are relative to
//! `/api`, declare the module here and merge its router below. Handlers
//! return `Result<_, ApiError>`.

use axum::Router;

use crate::state::AppState;

mod live;

pub(super) fn router() -> Router<AppState> {
    Router::new().merge(live::router())
}
