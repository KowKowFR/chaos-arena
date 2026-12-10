//! `Client::list_models` against a local fake of `GET /v1/models`.
//!
//! The pages follow the shape of the API reference (Models, List Models).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use claude::{Client, Error, ModelEntry, RetryPolicy, API_VERSION};
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const API_KEY: &str = "sk-ant-test-0123456789";

fn client(server: &MockServer, max_attempts: u32) -> Client {
    Client::builder(server.uri(), API_KEY)
        .retry_policy(RetryPolicy {
            max_attempts,
            initial_backoff: Duration::from_millis(1),
            jitter: 0.0,
            ..RetryPolicy::default()
        })
        .build()
        .unwrap()
}

fn model(id: &str, name: &str, created_at: &str) -> Value {
    json!({ "type": "model", "id": id, "display_name": name, "created_at": created_at })
}

fn entry(id: &str, name: &str, created_at: &str) -> ModelEntry {
    ModelEntry {
        id: id.to_owned(),
        display_name: name.to_owned(),
        created_at: created_at.to_owned(),
    }
}

#[tokio::test]
async fn every_page_is_read_in_order_with_the_documented_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(query_param("limit", "100"))
        .and(query_param_is_missing("after_id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                model("claude-opus-6-0", "Claude Opus 6", "2027-02-01T00:00:00Z"),
                model("claude-opus-5-5", "Claude Opus 5.5", "2026-11-24T00:00:00Z"),
            ],
            "has_more": true,
            "first_id": "claude-opus-6-0",
            "last_id": "claude-opus-5-5"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(query_param("limit", "100"))
        .and(query_param("after_id", "claude-opus-5-5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [model("claude-haiku-5-5", "Claude Haiku 5.5", "2026-10-01T00:00:00Z")],
            "has_more": false,
            "first_id": "claude-haiku-5-5",
            "last_id": "claude-haiku-5-5"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let models = client(&server, 1).list_models().await.unwrap();

    assert_eq!(
        models,
        [
            entry("claude-opus-6-0", "Claude Opus 6", "2027-02-01T00:00:00Z"),
            entry("claude-opus-5-5", "Claude Opus 5.5", "2026-11-24T00:00:00Z"),
            entry(
                "claude-haiku-5-5",
                "Claude Haiku 5.5",
                "2026-10-01T00:00:00Z"
            ),
        ]
    );
    let received = server.received_requests().await.unwrap();
    for sent in &received {
        let header = |name: &str| sent.headers.get(name).map(|value| value.to_str().unwrap());
        assert_eq!(header("x-api-key"), Some(API_KEY));
        assert_eq!(header("anthropic-version"), Some(API_VERSION));
        assert_eq!(header("authorization"), None);
    }
}

#[tokio::test]
async fn a_cursor_that_does_not_move_ends_the_list() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [model("claude-opus-5-5", "Claude Opus 5.5", "2026-11-24T00:00:00Z")],
            "has_more": true,
            "last_id": "claude-opus-5-5"
        })))
        .mount(&server)
        .await;

    let models = client(&server, 1).list_models().await.unwrap();

    // The first page, then the same page again after its own last id.
    assert_eq!(models.len(), 2);
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn server_errors_are_retried() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(529).set_body_json(json!({
            "type": "error",
            "error": { "type": "overloaded_error", "message": "Overloaded" }
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [model("claude-opus-5-5", "Claude Opus 5.5", "2026-11-24T00:00:00Z")],
            "has_more": false
        })))
        .mount(&server)
        .await;

    let models = client(&server, 2).list_models().await.unwrap();

    assert_eq!(models.len(), 1);
}

#[tokio::test]
async fn a_refused_key_is_an_api_error_that_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "type": "error",
            "error": { "type": "authentication_error", "message": "invalid x-api-key" },
            "request_id": "req_011"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let error = client(&server, 3).list_models().await.unwrap_err();

    match error {
        Error::Api {
            status,
            error_type,
            attempts,
            ..
        } => {
            assert_eq!(status, 401);
            assert_eq!(error_type.as_deref(), Some("authentication_error"));
            assert_eq!(attempts, 1);
        }
        other => panic!("expected an API error, got {other:?}"),
    }
}

#[tokio::test]
async fn a_body_that_is_not_a_page_is_a_decode_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>proxy</html>"))
        .mount(&server)
        .await;

    let error = client(&server, 3).list_models().await.unwrap_err();

    assert!(
        matches!(error, Error::Decode { status: 200, .. }),
        "{error:?}"
    );
}
