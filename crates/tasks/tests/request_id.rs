//! A request id followed from one service to the next, without a database.
//!
//! Every service runs alone on its own thread with its own log output (see
//! `support`). The whole chain with a real PostgreSQL, where a task is
//! created and the three services log the same id, is in `postgres.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use axum::http::HeaderValue;
use gateway::TasksClient;
use observability::{request_id, RequestId, REQUEST_ID_HEADER};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use support::{completed, serve_alone, Served};
use tasks::notifier::{HttpNotifier, Notifier};
use tasks::Task;
use uuid::Uuid;

const READINESS_TIMEOUT: Duration = Duration::from_secs(1);

/// The `tasks` service with a database that cannot be reached: the pool
/// connects on first use, to a port where nothing listens.
fn tasks_without_database() -> Served {
    serve_alone("tasks", || async {
        let pool = PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(200))
            .connect_lazy("postgres://arena:arena@127.0.0.1:1/arena")
            .unwrap();
        let notifier = HttpNotifier::new("http://127.0.0.1:1", Duration::from_secs(1)).unwrap();
        tasks::app(pool, Arc::new(notifier), READINESS_TIMEOUT)
    })
}

fn gateway_in_front_of(tasks_url: &str) -> Served {
    let tasks_url = tasks_url.parse().unwrap();
    serve_alone("gateway", move || async move {
        let tasks = TasksClient::new(tasks_url, Duration::from_secs(5)).unwrap();
        gateway::app(tasks, READINESS_TIMEOUT)
    })
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

#[tokio::test]
async fn the_gateway_and_tasks_log_the_id_sent_by_the_client() {
    let tasks = tasks_without_database();
    let gateway = gateway_in_front_of(&tasks.url);

    let response = client()
        .get(format!("{}/api/tasks?limit=5", gateway.url))
        .header(REQUEST_ID_HEADER, "trace-me-1")
        .send()
        .await
        .unwrap();

    // The database is down: `tasks` answers 500 and the gateway passes it on.
    assert_eq!(
        response.status(),
        reqwest::StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(response.headers()[REQUEST_ID_HEADER], "trace-me-1");

    let gateway_lines = gateway.lines_of("trace-me-1");
    let closing = completed(&gateway_lines, "gateway", "/api/tasks", 500);
    assert_eq!(closing["level"], "WARN");
    assert_eq!(closing["method"], "GET");

    // Every line `tasks` wrote for this request carries the id: the error
    // and the line that closes the request.
    let tasks_lines = tasks.lines_of("trace-me-1");
    completed(&tasks_lines, "tasks", "/api/tasks", 500);
    let messages: Vec<_> = tasks_lines.iter().map(|line| &line["message"]).collect();
    assert_eq!(messages, ["database error", "request completed"]);
    assert_eq!(tasks_lines[0]["level"], "ERROR");
    assert_eq!(tasks_lines[0]["route"], "/api/tasks");
    assert_eq!(tasks.lines().len(), 2, "{:?}", tasks.lines());
}

#[tokio::test]
async fn the_gateway_generates_the_id_that_tasks_logs() {
    let tasks = tasks_without_database();
    let gateway = gateway_in_front_of(&tasks.url);

    let response = client()
        .post(format!("{}/api/tasks", gateway.url))
        .json(&json!({ "title": "   " }))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), reqwest::StatusCode::UNPROCESSABLE_ENTITY);
    let id = response.headers()[REQUEST_ID_HEADER]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(Uuid::parse_str(&id).unwrap().get_version_num(), 4);

    completed(&gateway.lines_of(&id), "gateway", "/api/tasks", 422);
    let line = completed(&tasks.lines_of(&id), "tasks", "/api/tasks", 422);
    assert_eq!(line["level"], "INFO");
    assert_eq!(line["method"], "POST");
}

#[tokio::test]
async fn the_notifier_logs_the_id_forwarded_by_the_tasks_client() {
    let notifier = serve_alone("notifier", || async {
        let config = notifier::Config {
            notify_delay: Duration::from_millis(5),
            ..notifier::Config::default()
        };
        notifier::app(&config)
    });
    let client = HttpNotifier::new(&notifier.url, Duration::from_secs(5)).unwrap();
    let task = Task {
        id: Uuid::new_v4(),
        title: "Water the plants".to_owned(),
        description: None,
        created_at: "2026-01-01T00:00:00.000000Z".to_owned(),
    };
    let id = RequestId::parse(&HeaderValue::from_static("trace-me-2")).unwrap();

    // What the `tasks` service does while it handles a create request.
    request_id::scope(id, client.task_created(&task))
        .await
        .unwrap();

    let lines = notifier.lines_of("trace-me-2");
    completed(&lines, "notifier", "/events", 202);
    let messages: Vec<_> = lines.iter().map(|line| &line["message"]).collect();
    assert_eq!(messages, ["notification sent", "request completed"]);
    assert_eq!(lines[0]["task_id"], task.id.to_string());
    assert_eq!(notifier.lines().len(), 2, "{:?}", notifier.lines());
}
