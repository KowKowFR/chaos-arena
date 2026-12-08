//! Endpoints called by the web UI, served under `/api`.
//!
//! To add an endpoint: create `routes/api/<name>.rs` with a
//! `pub(super) fn router() -> Router<AppState>` whose paths are relative to
//! `/api`, declare the module here and merge its router below. Handlers
//! return `Result<_, ApiError>`, or `Result<_, ReadApiError>` for the
//! endpoints of the read API contract (`docs/read-api.md`), whose error
//! codes are those of `common::read_api`.

use axum::Router;

use crate::state::AppState;

mod error;
mod live;
mod tournaments;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .merge(live::router())
        .merge(tournaments::router())
}
