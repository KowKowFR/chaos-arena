//! Target app: public entry point that proxies requests to the tasks service.
//!
//! The gateway is where the service level objectives of the game are
//! measured, so its answers are deliberately simple to reason about:
//!
//! - `/api/tasks` and `/api/tasks/{id}` are proxied to the `tasks` service
//!   for every method. The upstream status, end-to-end headers and body are
//!   returned unchanged, whether the upstream answered 2xx, 3xx, 4xx or 5xx.
//! - When the upstream gives no complete answer, the gateway answers itself
//!   with a JSON object `{"error": "<code>", "message": "<text>"}`:
//!
//!   | Situation                                           | Status | `error`                |
//!   |-----------------------------------------------------|--------|------------------------|
//!   | no complete answer within the upstream timeout      | 504    | `upstream_timeout`     |
//!   | connection refused, reset, or any other failed call | 502    | `upstream_unavailable` |
//!
//! - Every request carries an `x-request-id` header to the upstream and every
//!   response carries the same one back: the id sent by the client, or a
//!   generated UUID when the client sent none or an unusable one. The id is
//!   on every log line the gateway writes while it handles the request.
//! - `GET /healthz` and `GET /readyz` are answered by the gateway itself and
//!   never proxied. The gateway is alive as long as it serves HTTP; it is
//!   ready when the `tasks` service is reachable (its `/healthz` answers
//!   within the readiness timeout).
//! - `GET /metrics` exposes the count and the duration of the requests in
//!   the Prometheus text format, by method, route template and status. The
//!   answers of the gateway itself (502, 504, 404) are counted like the ones
//!   of the upstream; probes and scrapes are not counted.
//! - Logs are one JSON object per line, or readable text with
//!   `LOG_FORMAT=text`. Every proxied or unmatched request is closed by one
//!   line with its status and its duration; probes and scrapes are not
//!   logged.
//! - Any other path is answered with `404 Not Found` by the gateway.

mod config;
pub mod peers;
mod proxy;

use std::sync::Arc;
use std::time::Duration;

use axum::routing::any;
use axum::Router;
use observability::Readiness;

pub use config::{
    log_config, Config, ConfigError, DEFAULT_LISTEN_ADDR, DEFAULT_UPSTREAM_TIMEOUT,
    LISTEN_ADDR_VAR, TASKS_URL_VAR, UPSTREAM_TIMEOUT_VAR,
};
pub use observability::{
    DEFAULT_READINESS_TIMEOUT, LOG_FORMAT_VAR, LOG_LEVEL_VAR, READINESS_TIMEOUT_VAR,
    REQUEST_ID_HEADER,
};
pub use proxy::{ClientError, TasksClient};

/// Name of the service in its probes and in its logs.
pub const SERVICE: &str = "gateway";

/// Builds the gateway router: the proxied routes, the probes and the metrics
/// endpoint. Request ids, metrics and logs cover every request, including the
/// ones that match no route.
///
/// `readiness_timeout` is how long the `tasks` service may take to answer
/// the readiness check.
pub fn app(tasks: TasksClient, readiness_timeout: Duration) -> Router {
    let readiness = Readiness::new(vec![Arc::new(tasks.clone())], readiness_timeout);
    let router = Router::new()
        .route("/api/tasks", any(proxy::forward))
        .route("/api/tasks/{id}", any(proxy::forward))
        .with_state(tasks);
    observability::instrument(SERVICE, router, readiness)
}
