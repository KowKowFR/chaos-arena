//! Runs rounds, applies faults, executes agent tools, scores and streams events.
//!
//! The binary in `main.rs` only wires these pieces together:
//!
//! - [`config`]: settings read from the environment and validated at startup.
//! - [`auth`]: the side keys of the agents.
//! - [`telemetry`]: log output through `tracing`.
//! - [`db`]: the PostgreSQL schema, its migrations and the typed queries.
//! - [`bus`]: the event bus, where every event of a round is published,
//!   stored and streamed from.
//! - [`state`]: [`AppState`], what every handler can reach.
//! - [`error`]: [`ApiError`], the one error type and JSON error body of the API.
//! - `routes`: the HTTP routes, one module per group, assembled by [`app`].
//! - [`server`]: serving with graceful shutdown.
//! - [`read_api`]: the answers of the read API (`docs/read-api.md`), built
//!   from the record.
//!
//! Domain logic (rounds, faults, scoring, ...) lives in its own top-level
//! module next to these; route modules stay thin and call into it. The
//! [`engine`] owns the running tournament: the routes of the agents and the
//! creation of a tournament are calls to its handle.
//!
//! The service listens twice: [`app`] (`/healthz`, `/api`) on `LISTEN_ADDR`,
//! and [`agents_app`] (`/agents` and nothing else) on `AGENTS_LISTEN_ADDR`,
//! so that a network policy can keep the agents away from the live stream.

use axum::Router;
use tower_http::trace::TraceLayer;

pub mod argocd;
pub mod auth;
pub mod bus;
pub mod cluster;
pub mod config;
pub mod db;
pub mod defences;
pub mod engine;
pub mod error;
pub mod faults;
pub mod models;
pub mod read_api;
pub mod round;
mod routes;
pub mod scoring;
pub mod server;
pub mod state;
pub mod telemetry;
#[cfg(test)]
mod test_support;
pub mod tools;

pub use config::Config;
pub use error::ApiError;
pub use state::AppState;

/// Builds the HTTP application of `LISTEN_ADDR`: the probes and `/api`, with
/// request tracing. It does not serve `/agents`.
pub fn app(state: AppState) -> Router {
    routes::router()
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Builds the HTTP application of `AGENTS_LISTEN_ADDR`: `/agents` and nothing
/// else, with request tracing.
pub fn agents_app(state: AppState) -> Router {
    routes::agents_router()
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
