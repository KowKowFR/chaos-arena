//! Endpoints called by the web UI, served under `/api`.
//!
//! To add an endpoint: create `routes/api/<name>.rs` with a
//! `pub(super) fn router() -> Router<AppState>` whose paths are relative to
//! `/api`, declare the module here and merge its router below. Handlers
//! return `Result<_, ApiError>`, or `Result<_, ReadApiError>` for the
//! endpoints of the read API contract (`docs/read-api.md`), whose error
//! codes are those of `common::read_api`. An endpoint of the contract also
//! describes itself with `#[utoipa::path]` and is listed in
//! [`openapi::ReadApi`].

use axum::Router;

use crate::state::AppState;

mod error;
mod live;
mod log;
mod models;
pub(crate) mod openapi;
mod results;
mod tournaments;
mod usage;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .merge(live::router())
        .merge(log::router())
        .merge(models::router())
        .merge(openapi::router())
        .merge(results::router())
        .merge(tournaments::router())
        .merge(usage::router())
}
