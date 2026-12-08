//! HTTP routes, one module per group.
//!
//! - `health`: probes, at the root.
//! - `agents`: what Red and Blue call, under `/agents`.
//! - `api`: what the web UI calls, under `/api`.
//!
//! This is the only place where the groups are assembled, into two routers:
//! [`router`] for `LISTEN_ADDR` (probes and `/api`) and [`agents_router`]
//! for `AGENTS_LISTEN_ADDR` (`/agents` only). Neither serves the other's
//! paths: the live stream of `/api` shows Red's attack and must stay out of
//! the agents' reach, which the network policy can only enforce by port. A
//! new endpoint goes in the group it belongs to (see `agents` and `api`);
//! only a new group is added here.

use axum::Router;

use crate::error::ApiError;
use crate::state::AppState;

pub(crate) mod agents;
mod api;
mod health;

/// The routes of `LISTEN_ADDR`: the probes and `/api`. Paths that match
/// nothing get the shared JSON error body, inside the nested groups too;
/// `/agents` is one of them.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .merge(health::router())
        .nest("/api", api::router())
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
}

/// The routes of `AGENTS_LISTEN_ADDR`: `/agents` and nothing else, with the
/// same JSON error body for paths that match nothing.
pub(crate) fn agents_router() -> Router<AppState> {
    Router::new()
        .nest("/agents", agents::router())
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
    async fn the_agent_listener_serves_nothing_but_the_agent_api() {
        for path in ["/", "/healthz", "/api/live", "/agents", "/agents/nope"] {
            let (status, body) = request(crate::agents_app(state()), Method::GET, path).await;

            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert_eq!(
                body,
                json!({ "error": { "code": "not_found", "message": "resource not found" } }),
                "{path}"
            );
        }
        let (status, body) = request(
            crate::agents_app(state()),
            Method::POST,
            "/agents/rounds/current",
        )
        .await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(body["error"]["code"], "method_not_allowed");
    }

    #[tokio::test]
    async fn the_api_listener_does_not_serve_the_agent_api() {
        let (status, _) = request(crate::app(state()), Method::GET, "/agents/rounds/current").await;

        assert_eq!(status, StatusCode::NOT_FOUND);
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
