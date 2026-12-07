//! Probes.

use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/healthz", get(healthz))
}

#[derive(Debug, Serialize)]
struct Health {
    status: &'static str,
}

/// Liveness: answers as long as the process serves requests. It checks no
/// dependency on purpose, so that an outage elsewhere does not restart the
/// referee.
async fn healthz() -> Json<Health> {
    Json(Health { status: "ok" })
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use serde_json::json;

    use crate::test_support::{request, state};

    #[tokio::test]
    async fn healthz_returns_ok() {
        let (status, body) = request(crate::app(state()), Method::GET, "/healthz").await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({ "status": "ok" }));
    }
}
