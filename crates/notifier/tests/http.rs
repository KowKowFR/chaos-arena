//! HTTP tests: drive the router in-process, without opening a socket.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::http::header::CONTENT_TYPE;
use axum::http::{Method, Request, StatusCode};
use axum::response::Response;
use notifier::{app, Config};
use serde_json::{json, Value};
use tokio::time::Instant;
use tower::ServiceExt;

const DELAY: Duration = Duration::from_millis(200);

fn config() -> Config {
    Config {
        notify_delay: DELAY,
        ..Config::default()
    }
}

fn task_created() -> Value {
    json!({
        "event": "task.created",
        "task": {
            "id": "7f0c3c0e-3f0a-4a53-9a55-0d1c6f3b2a10",
            "title": "Write the report"
        }
    })
}

fn post_events(body: impl Into<Body>) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri("/events")
        .header(CONTENT_TYPE, "application/json")
        .body(body.into())
        .unwrap()
}

async fn send(request: Request<Body>) -> Response {
    app(&config()).oneshot(request).await.unwrap()
}

async fn body_bytes(response: Response) -> Vec<u8> {
    to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap()
        .to_vec()
}

/// Asserts that `response` is a JSON error with the expected status and
/// returns its message.
async fn error_message(response: Response, expected: StatusCode) -> String {
    assert_eq!(response.status(), expected);
    assert_eq!(
        response.headers().get(CONTENT_TYPE).unwrap(),
        "application/json"
    );
    let body: Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
    let object = body.as_object().unwrap();
    assert_eq!(object.len(), 1, "unexpected error body: {body}");
    let message = object["error"].as_str().unwrap();
    assert!(!message.is_empty());
    message.to_owned()
}

#[tokio::test(start_paused = true)]
async fn task_created_is_accepted_with_an_empty_body() {
    let response = send(post_events(task_created().to_string())).await;

    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert!(body_bytes(response).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn response_comes_after_the_simulated_delay() {
    let started = Instant::now();

    let response = send(post_events(task_created().to_string())).await;

    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(started.elapsed(), DELAY);
}

#[tokio::test(start_paused = true)]
async fn response_is_not_sent_before_the_delay_has_elapsed() {
    let request = send(post_events(task_created().to_string()));

    let outcome = tokio::time::timeout(DELAY - Duration::from_millis(1), request).await;

    assert!(outcome.is_err(), "answered before the delay elapsed");
}

#[tokio::test(start_paused = true)]
async fn unknown_fields_are_ignored() {
    let mut body = task_created();
    body["sent_at"] = json!("2026-01-01T00:00:00Z");
    body["task"]["done"] = json!(false);
    body["task"]["created_at"] = json!("2026-01-01T00:00:00Z");

    let response = send(post_events(body.to_string())).await;

    assert_eq!(response.status(), StatusCode::ACCEPTED);
}

#[tokio::test(start_paused = true)]
async fn other_events_are_accepted_without_a_task() {
    let response = send(post_events(json!({"event": "task.deleted"}).to_string())).await;

    assert_eq!(response.status(), StatusCode::ACCEPTED);
}

#[tokio::test(start_paused = true)]
async fn content_type_with_a_charset_is_accepted() {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/events")
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .body(Body::from(task_created().to_string()))
        .unwrap();

    let response = send(request).await;

    assert_eq!(response.status(), StatusCode::ACCEPTED);
}

#[tokio::test(start_paused = true)]
async fn task_created_without_a_task_is_rejected() {
    let response = send(post_events(json!({"event": "task.created"}).to_string())).await;

    let message = error_message(response, StatusCode::UNPROCESSABLE_ENTITY).await;
    assert_eq!(message, "`task` is required for `task.created` events");
}

#[tokio::test(start_paused = true)]
async fn null_task_is_rejected_for_task_created() {
    let body = json!({"event": "task.created", "task": null});

    let response = send(post_events(body.to_string())).await;

    error_message(response, StatusCode::UNPROCESSABLE_ENTITY).await;
}

#[tokio::test(start_paused = true)]
async fn empty_event_name_is_rejected() {
    let mut body = task_created();
    body["event"] = json!("");

    let response = send(post_events(body.to_string())).await;

    let message = error_message(response, StatusCode::UNPROCESSABLE_ENTITY).await;
    assert_eq!(message, "`event` must not be empty");
}

#[tokio::test(start_paused = true)]
async fn missing_event_name_is_rejected() {
    let mut body = task_created();
    body.as_object_mut().unwrap().remove("event");

    let response = send(post_events(body.to_string())).await;

    let message = error_message(response, StatusCode::UNPROCESSABLE_ENTITY).await;
    assert!(message.contains("event"), "unexpected message: {message}");
}

#[tokio::test(start_paused = true)]
async fn event_name_of_the_wrong_type_is_rejected() {
    let mut body = task_created();
    body["event"] = json!(7);

    let response = send(post_events(body.to_string())).await;

    error_message(response, StatusCode::UNPROCESSABLE_ENTITY).await;
}

#[tokio::test(start_paused = true)]
async fn task_without_a_title_is_rejected() {
    let mut body = task_created();
    body["task"].as_object_mut().unwrap().remove("title");

    let response = send(post_events(body.to_string())).await;

    let message = error_message(response, StatusCode::UNPROCESSABLE_ENTITY).await;
    assert!(message.contains("title"), "unexpected message: {message}");
}

#[tokio::test(start_paused = true)]
async fn task_id_that_is_not_a_uuid_is_rejected() {
    let mut body = task_created();
    body["task"]["id"] = json!("42");

    let response = send(post_events(body.to_string())).await;

    error_message(response, StatusCode::UNPROCESSABLE_ENTITY).await;
}

#[tokio::test(start_paused = true)]
async fn malformed_json_is_rejected() {
    let response = send(post_events(r#"{"event": "task.created", "#)).await;

    error_message(response, StatusCode::BAD_REQUEST).await;
}

#[tokio::test(start_paused = true)]
async fn empty_body_is_rejected() {
    let response = send(post_events(Body::empty())).await;

    error_message(response, StatusCode::BAD_REQUEST).await;
}

#[tokio::test(start_paused = true)]
async fn missing_content_type_is_rejected() {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/events")
        .body(Body::from(task_created().to_string()))
        .unwrap();

    let response = send(request).await;

    error_message(response, StatusCode::UNSUPPORTED_MEDIA_TYPE).await;
}

#[tokio::test(start_paused = true)]
async fn rejected_requests_do_not_wait_for_the_delay() {
    let started = Instant::now();

    let response = send(post_events(json!({"event": "task.created"}).to_string())).await;

    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(started.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn other_methods_are_not_allowed() {
    let request = Request::builder()
        .method(Method::GET)
        .uri("/events")
        .body(Body::empty())
        .unwrap();

    let response = send(request).await;

    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test(start_paused = true)]
async fn unknown_paths_are_not_found() {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/notifications")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(task_created().to_string()))
        .unwrap();

    let response = send(request).await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test(start_paused = true)]
async fn the_service_is_alive_and_ready_without_any_dependency() {
    for (uri, expected) in [
        ("/healthz", json!({ "status": "ok", "service": "notifier" })),
        ("/readyz", json!({ "status": "ready", "checks": {} })),
    ] {
        let request = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .body(Body::empty())
            .unwrap();

        let response = send(request).await;

        assert_eq!(response.status(), StatusCode::OK, "{uri}");
        let body: Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(body, expected, "{uri}");
    }
}

#[tokio::test(start_paused = true)]
async fn events_are_counted_and_timed_with_the_simulated_delay() {
    let app = app(&config());
    let accepted = post_events(task_created().to_string());
    let rejected = post_events(json!({ "event": "task.created" }).to_string());
    for request in [accepted, rejected] {
        app.clone().oneshot(request).await.unwrap();
    }

    let scrape = Request::builder()
        .method(Method::GET)
        .uri("/metrics")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(scrape).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let text = String::from_utf8(body_bytes(response).await).unwrap();

    let accepted = r#"method="POST",route="/events",status="202""#;
    let rejected = r#"method="POST",route="/events",status="422""#;
    for labels in [accepted, rejected] {
        assert!(
            text.contains(&format!("http_server_requests_total{{{labels}}} 1\n")),
            "{labels}: {text}"
        );
    }
    // The accepted event waited for the delay of 200 ms, the rejected one did not.
    let bucket = "http_server_request_duration_seconds_bucket";
    assert!(
        text.contains(&format!("{bucket}{{{accepted},le=\"0.15\"}} 0\n")),
        "{text}"
    );
    assert!(
        text.contains(&format!("{bucket}{{{accepted},le=\"0.25\"}} 1\n")),
        "{text}"
    );
    assert!(
        text.contains(&format!("{bucket}{{{rejected},le=\"0.005\"}} 1\n")),
        "{text}"
    );
}
