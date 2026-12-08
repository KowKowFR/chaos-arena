//! Runs rounds, applies faults, executes agent tools, scores and streams events.
//!
//! The binary in `main.rs` only wires these pieces together:
//!
//! - [`config`]: settings read from the environment and validated at startup.
//! - [`telemetry`]: log output through `tracing`.
//! - [`db`]: the PostgreSQL schema, its migrations and the typed queries.
//! - [`bus`]: the event bus, where every event of a round is published,
//!   stored and streamed from.
//! - [`state`]: [`AppState`], what every handler can reach.
//! - [`error`]: [`ApiError`], the one error type and JSON error body of the API.
//! - `routes`: the HTTP routes, one module per group, assembled by [`app`].
//! - [`server`]: serving with graceful shutdown.
//!
//! Domain logic (rounds, faults, scoring, ...) lives in its own top-level
//! module next to these; route modules stay thin and call into it.

use axum::Router;
use tower_http::trace::TraceLayer;

pub mod bus;
pub mod cluster;
pub mod config;
pub mod db;
pub mod error;
pub mod faults;
pub mod round;
mod routes;
pub mod scoring;
pub mod server;
pub mod state;
pub mod telemetry;
#[cfg(test)]
mod test_support;

pub use config::Config;
pub use error::ApiError;
pub use state::AppState;

/// Builds the HTTP application: every route, with request tracing.
pub fn app(state: AppState) -> Router {
    routes::router()
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
