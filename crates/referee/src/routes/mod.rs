//! HTTP routes, one module per group.
//!
//! - `health`: probes, at the root.
//! - `agents`: what Red and Blue call, under `/agents`.
//! - `api`: what the web UI calls, under `/api`.
//!
//! This is the only place where the groups are assembled. A new endpoint goes
//! in the group it belongs to (see `agents` and `api`); only a new group is
//! added here.

use axum::Router;

use crate::error::ApiError;
use crate::state::AppState;

mod agents;
mod api;
mod health;

/// Every route of the service. Paths that match nothing get the shared JSON
/// error body, inside the nested groups too.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .merge(health::router())
        .nest("/agents", agents::router())
        .nest("/api", api::router())
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
}

async fn not_found() -> ApiError {
    ApiError::NotFound
}

async fn method_not_allowed() -> ApiError {
    ApiError::MethodNotAllowed
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use serde_json::json;

    use crate::test_support::{request, state};

    #[tokio::test]
    async fn unknown_route_returns_a_json_404() {
        for path in [
            "/",
            "/nope",
            "/healthz/extra",
            "/agents",
            "/agents/nope",
            "/api/nope",
        ] {
            let (status, body) = request(crate::app(state()), Method::GET, path).await;

            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert_eq!(
                body,
                json!({ "error": { "code": "not_found", "message": "resource not found" } }),
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn unsupported_method_returns_a_json_405() {
        let (status, body) = request(crate::app(state()), Method::POST, "/healthz").await;

        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(
            body,
            json!({
                "error": { "code": "method_not_allowed", "message": "method not allowed" }
            })
        );
    }
}
