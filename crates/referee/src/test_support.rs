//! Helpers shared by the unit tests of this crate.
//!
//! When `AppState` gains a field, give it a fake here so that every test
//! keeps building its state with [`state`].

use axum::body::{to_bytes, Body};
use axum::http::{Method, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::Value;
use tower::ServiceExt;

use crate::config::{Config, LogConfig, LogFormat, DEFAULT_LISTEN_ADDR};
use crate::state::AppState;

/// A valid configuration that points at nothing real.
pub(crate) fn config() -> Config {
    Config {
        listen_addr: DEFAULT_LISTEN_ADDR,
        log: LogConfig {
            format: LogFormat::Text,
            level: tracing::Level::INFO,
        },
        database_url: "postgres://arena:arena@127.0.0.1:5432/arena"
            .parse()
            .unwrap(),
    }
}

/// An application state for tests.
pub(crate) fn state() -> AppState {
    AppState::new(config())
}

/// Sends a request without a body to `app` and returns the status and the
/// JSON body of the response.
pub(crate) async fn request(app: Router, method: Method, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    read_json(response).await
}

/// Splits a response into its status and its JSON body.
pub(crate) async fn read_json(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap();
    (status, body)
}
