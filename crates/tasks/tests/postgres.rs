//! Integration tests against a real PostgreSQL.
//!
//! They need `DATABASE_URL` (see `.env.example`; `just db-up` starts a local
//! server). Every test works in its own schema, so they run in parallel on one
//! database and leave the `public` schema alone.
//!
//! Without `DATABASE_URL` the tests are skipped with a message on stderr,
//! except in CI (`CI` set), where a missing variable is a failure: the suite
//! can never be skipped there. An unreachable database always fails the tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::io::Write;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::body::{to_bytes, Body};
use axum::http::header::{CONTENT_TYPE, LOCATION};
use axum::http::{Method, Request, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, PgPool};
use support::{completed, serve_alone};
use tasks::notifier::{HttpNotifier, Notifier, NotifyError};
use tasks::{Task, MIGRATOR};
use tokio::net::TcpListener;
use tower::ServiceExt;
use uuid::Uuid;

/// Builds the service the way `main` does.
fn app(pool: PgPool, notifier: Arc<dyn Notifier>) -> Router {
    tasks::app(pool, notifier, Duration::from_secs(5))
}

/// A migrated database schema that belongs to one test.
struct TestDb {
    pool: PgPool,
    schema: String,
}

impl TestDb {
    /// Connects to `DATABASE_URL`, creates a schema for the test and runs the
    /// migrations in it. Returns `None` when the test must be skipped.
    async fn create() -> Option<Self> {
        let url = database_url()?;
        let schema = unique_schema_name();

        let options = PgConnectOptions::from_str(&url)
            .expect("DATABASE_URL must be a valid PostgreSQL URL")
            // Unqualified names resolve to the schema of the test, including
            // the bookkeeping table of the migrations.
            .options([("search_path", schema.as_str())]);
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(10))
            .connect_with(options)
            .await
            .expect("cannot connect to the PostgreSQL given by DATABASE_URL");

        sqlx::query(AssertSqlSafe(format!(r#"CREATE SCHEMA "{schema}""#)))
            .execute(&pool)
            .await
            .expect("cannot create the test schema");
        MIGRATOR
            .run(&pool)
            .await
            .expect("cannot apply the migrations");

        Some(Self { pool, schema })
    }

    /// Drops the schema of the test.
    async fn drop(self) {
        let schema = &self.schema;
        sqlx::query(AssertSqlSafe(format!(r#"DROP SCHEMA "{schema}" CASCADE"#)))
            .execute(&self.pool)
            .await
            .expect("cannot drop the test schema");
        self.pool.close().await;
    }
}

/// Returns `DATABASE_URL`, or `None` when the tests must be skipped.
///
/// # Panics
///
/// Panics in CI when the variable is missing: skipping is only for developer
/// machines without a database.
fn database_url() -> Option<String> {
    let url = std::env::var("DATABASE_URL")
        .ok()
        .filter(|url| !url.trim().is_empty());
    if url.is_some() {
        return url;
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "DATABASE_URL is not set: the PostgreSQL integration tests must run in CI"
    );
    // Written straight to stderr so the test harness does not capture it.
    let _ = writeln!(
        std::io::stderr(),
        "SKIPPED: DATABASE_URL is not set, this test did NOT run against PostgreSQL"
    );
    None
}

fn unique_schema_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("tasks_test_{}_{nanos}", std::process::id())
}

/// What the fake notifier answers.
#[derive(Clone)]
enum Answer {
    Accept,
    Fail(NotifyError),
}

/// Records the tasks it is told about and answers as configured.
struct FakeNotifier {
    answer: Answer,
    notified: Mutex<Vec<Task>>,
}

impl FakeNotifier {
    fn new(answer: Answer) -> Arc<Self> {
        Arc::new(Self {
            answer,
            notified: Mutex::new(Vec::new()),
        })
    }

    fn notified(&self) -> Vec<Task> {
        self.notified.lock().unwrap().clone()
    }
}

#[async_trait]
impl Notifier for FakeNotifier {
    async fn task_created(&self, task: &Task) -> Result<(), NotifyError> {
        self.notified.lock().unwrap().push(task.clone());
        match &self.answer {
            Answer::Accept => Ok(()),
            Answer::Fail(error) => Err(error.clone()),
        }
    }
}

struct Reply {
    status: StatusCode,
    location: Option<String>,
    body: Value,
}

impl Reply {
    fn task(&self) -> Task {
        serde_json::from_value(self.body.clone()).unwrap()
    }

    fn tasks(&self) -> Vec<Task> {
        serde_json::from_value(self.body.clone()).unwrap()
    }
}

async fn send(app: &Router, method: Method, uri: &str, body: Option<Value>) -> Reply {
    let request = Request::builder().method(method).uri(uri);
    let request = match body {
        Some(body) => request
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();

    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(LOCATION)
        .map(|value| value.to_str().unwrap().to_owned());
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    Reply {
        status,
        location,
        body,
    }
}

async fn create(app: &Router, body: Value) -> Reply {
    send(app, Method::POST, "/api/tasks", Some(body)).await
}

async fn count_tasks(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn migrations_create_the_schema_and_can_run_again() {
    let Some(db) = TestDb::create().await else {
        return;
    };

    MIGRATOR.run(&db.pool).await.unwrap();

    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema = current_schema() ORDER BY table_name",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(tables, ["_sqlx_migrations", "tasks"]);
    assert_eq!(count_tasks(&db.pool).await, 0);

    db.drop().await;
}

#[tokio::test]
async fn the_schema_enforces_the_validation_rules() {
    let Some(db) = TestDb::create().await else {
        return;
    };

    for (title, description) in [
        (String::new(), None),
        ("t".repeat(201), None),
        ("title".to_owned(), Some("d".repeat(2001))),
    ] {
        let result = sqlx::query("INSERT INTO tasks (title, description) VALUES ($1, $2)")
            .bind(&title)
            .bind(&description)
            .execute(&db.pool)
            .await;
        let error = result.expect_err("the insert must violate a check constraint");
        let error = error.as_database_error().expect("a database error");
        assert!(error.is_check_violation(), "{error}");
    }

    db.drop().await;
}

#[tokio::test]
async fn create_stores_the_task_and_notifies() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    let notifier = FakeNotifier::new(Answer::Accept);
    let app = app(db.pool.clone(), notifier.clone());

    let reply = create(
        &app,
        json!({ "title": "  Buy milk  ", "description": "Two litres" }),
    )
    .await;

    assert_eq!(reply.status, StatusCode::CREATED);
    let task = reply.task();
    assert_eq!(task.title, "Buy milk");
    assert_eq!(task.description.as_deref(), Some("Two litres"));
    assert!(!task.id.is_nil());
    assert_eq!(
        reply.location.as_deref(),
        Some(format!("/api/tasks/{}", task.id).as_str())
    );
    // RFC 3339 in UTC with microseconds, for example 2026-01-31T12:34:56.123456Z.
    assert_eq!(task.created_at.len(), 27, "{}", task.created_at);
    assert!(task.created_at.ends_with('Z'), "{}", task.created_at);
    assert_eq!(&task.created_at[10..11], "T", "{}", task.created_at);

    assert_eq!(notifier.notified(), vec![task.clone()]);

    let fetched = send(&app, Method::GET, &format!("/api/tasks/{}", task.id), None).await;
    assert_eq!(fetched.status, StatusCode::OK);
    assert_eq!(fetched.task(), task);

    db.drop().await;
}

#[tokio::test]
async fn create_accepts_a_task_without_description() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    let app = app(db.pool.clone(), FakeNotifier::new(Answer::Accept));

    for body in [
        json!({ "title": "No description" }),
        json!({ "title": "Null description", "description": null }),
    ] {
        let reply = create(&app, body).await;

        assert_eq!(reply.status, StatusCode::CREATED);
        assert_eq!(reply.task().description, None);
        assert_eq!(reply.body["description"], Value::Null);
    }

    db.drop().await;
}

#[tokio::test]
async fn create_stores_nothing_when_validation_fails() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    let notifier = FakeNotifier::new(Answer::Accept);
    let app = app(db.pool.clone(), notifier.clone());

    for body in [
        json!({ "title": "   " }),
        json!({ "title": "t".repeat(201) }),
        json!({ "title": "ok", "description": "d".repeat(2001) }),
        json!({ "description": "no title" }),
    ] {
        let reply = create(&app, body.clone()).await;

        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(reply.body["error"].is_string(), "{body}");
    }

    assert_eq!(count_tasks(&db.pool).await, 0);
    assert!(notifier.notified().is_empty());

    db.drop().await;
}

#[tokio::test]
async fn create_fails_when_the_notifier_fails_but_keeps_the_task() {
    let failures = [
        (NotifyError::Timeout, StatusCode::GATEWAY_TIMEOUT),
        (NotifyError::Status(503), StatusCode::BAD_GATEWAY),
        (
            NotifyError::Unreachable("connection refused".to_owned()),
            StatusCode::BAD_GATEWAY,
        ),
    ];
    for (error, expected) in failures {
        let Some(db) = TestDb::create().await else {
            return;
        };
        let notifier = FakeNotifier::new(Answer::Fail(error.clone()));
        let app = app(db.pool.clone(), notifier.clone());

        let reply = create(&app, json!({ "title": "Buy milk" })).await;

        assert_eq!(reply.status, expected, "{error}");
        let message = reply.body["error"].as_str().unwrap();
        assert!(message.contains(&error.to_string()), "{message}");

        // Documented behaviour: the task is stored and the notifier was called once.
        let listed = send(&app, Method::GET, "/api/tasks", None).await.tasks();
        assert_eq!(listed.len(), 1, "{error}");
        assert_eq!(listed[0].title, "Buy milk");
        assert_eq!(notifier.notified(), listed);

        db.drop().await;
    }
}

#[tokio::test]
async fn list_returns_the_most_recent_tasks_first() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    let app = app(db.pool.clone(), FakeNotifier::new(Answer::Accept));

    let empty = send(&app, Method::GET, "/api/tasks", None).await;
    assert_eq!(empty.status, StatusCode::OK);
    assert_eq!(empty.body, json!([]));

    for title in ["first", "second", "third"] {
        let reply = create(&app, json!({ "title": title })).await;
        assert_eq!(reply.status, StatusCode::CREATED);
    }

    let titles = |reply: &Reply| -> Vec<String> {
        reply.tasks().into_iter().map(|task| task.title).collect()
    };

    let all = send(&app, Method::GET, "/api/tasks", None).await;
    assert_eq!(all.status, StatusCode::OK);
    assert_eq!(titles(&all), ["third", "second", "first"]);

    let limited = send(&app, Method::GET, "/api/tasks?limit=2", None).await;
    assert_eq!(limited.status, StatusCode::OK);
    assert_eq!(titles(&limited), ["third", "second"]);

    db.drop().await;
}

#[tokio::test]
async fn list_is_capped_by_the_default_limit() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    sqlx::query("INSERT INTO tasks (title) SELECT 'task ' || n FROM generate_series(1, 120) AS n")
        .execute(&db.pool)
        .await
        .unwrap();
    let app = app(db.pool.clone(), FakeNotifier::new(Answer::Accept));

    let default = send(&app, Method::GET, "/api/tasks", None).await;
    assert_eq!(default.tasks().len(), 50);

    let largest = send(&app, Method::GET, "/api/tasks?limit=100", None).await;
    assert_eq!(largest.tasks().len(), 100);

    db.drop().await;
}

#[tokio::test]
async fn get_and_delete_answer_404_for_an_unknown_task() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    let app = app(db.pool.clone(), FakeNotifier::new(Answer::Accept));
    let uri = format!("/api/tasks/{}", Uuid::nil());

    for method in [Method::GET, Method::DELETE] {
        let reply = send(&app, method.clone(), &uri, None).await;

        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{method}");
        assert_eq!(reply.body, json!({ "error": "task not found" }));
    }

    db.drop().await;
}

#[tokio::test]
async fn delete_removes_the_task() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    let app = app(db.pool.clone(), FakeNotifier::new(Answer::Accept));
    let kept = create(&app, json!({ "title": "keep me" })).await.task();
    let removed = create(&app, json!({ "title": "remove me" })).await.task();
    let uri = format!("/api/tasks/{}", removed.id);

    let reply = send(&app, Method::DELETE, &uri, None).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(reply.body, Value::Null);

    let again = send(&app, Method::DELETE, &uri, None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    let fetched = send(&app, Method::GET, &uri, None).await;
    assert_eq!(fetched.status, StatusCode::NOT_FOUND);

    let listed = send(&app, Method::GET, "/api/tasks", None).await.tasks();
    assert_eq!(listed, vec![kept]);

    db.drop().await;
}

#[tokio::test]
async fn the_service_is_ready_when_postgres_answers() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    let app = app(db.pool.clone(), FakeNotifier::new(Answer::Accept));

    let reply = send(&app, Method::GET, "/readyz", None).await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.body,
        json!({ "status": "ready", "checks": { "postgres": "ok" } })
    );

    db.drop().await;
}

#[tokio::test]
async fn the_service_is_not_ready_once_it_lost_its_database() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    // A second pool on the same database, closed to cut the service off.
    let lost = PgPoolOptions::new()
        .connect_with((*db.pool.connect_options()).clone())
        .await
        .unwrap();
    let app = app(lost.clone(), FakeNotifier::new(Answer::Accept));
    lost.close().await;

    let ready = send(&app, Method::GET, "/readyz", None).await;
    let alive = send(&app, Method::GET, "/healthz", None).await;

    assert_eq!(ready.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(ready.body["error"], "postgres: connection pool closed");
    assert_eq!(alive.status, StatusCode::OK);

    db.drop().await;
}

/// The whole chain over real sockets: HTTP client, the service with its
/// PostgreSQL pool, and the HTTP notifier client against a stub notifier.
#[tokio::test]
async fn served_over_http_with_the_http_notifier() {
    let Some(db) = TestDb::create().await else {
        return;
    };

    let events = Arc::new(Mutex::new(Vec::<Value>::new()));
    let recorder = Arc::clone(&events);
    let stub = Router::new().route(
        "/events",
        post(move |Json(event): Json<Value>| async move {
            recorder.lock().unwrap().push(event);
            StatusCode::ACCEPTED
        }),
    );
    let notifier_url = serve(stub).await;
    let notifier = HttpNotifier::new(&notifier_url, Duration::from_secs(5)).unwrap();
    let tasks_url = serve(app(db.pool.clone(), Arc::new(notifier))).await;

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let response = client
        .post(format!("{tasks_url}/api/tasks"))
        .json(&json!({ "title": "Over the wire" }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let task: Task = response.json().await.unwrap();

    assert_eq!(
        *events.lock().unwrap(),
        vec![json!({
            "event": "task.created",
            "task": { "id": task.id.to_string(), "title": "Over the wire" }
        })]
    );

    let fetched: Task = client
        .get(format!("{tasks_url}/api/tasks/{}", task.id))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(fetched, task);

    db.drop().await;
}

/// Acceptance of the request ids: one request goes through the three real
/// services, `gateway → tasks → notifier`, each with its own log output, and
/// the same id is found in the log lines of all three.
#[tokio::test]
async fn one_request_is_followed_across_the_logs_of_the_three_services() {
    let Some(db) = TestDb::create().await else {
        return;
    };

    let notifier = serve_alone("notifier", || async {
        let config = notifier::Config {
            notify_delay: Duration::from_millis(10),
            ..notifier::Config::default()
        };
        notifier::app(&config)
    });
    let notifier_url = notifier.url.clone();
    // Same database and same schema as the test, on a pool that belongs to
    // the runtime of the service.
    let options = (*db.pool.connect_options()).clone();
    let tasks = serve_alone("tasks", move || async move {
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(10))
            .connect_with(options)
            .await
            .unwrap();
        let notifier = HttpNotifier::new(&notifier_url, Duration::from_secs(5)).unwrap();
        tasks::app(pool, Arc::new(notifier), Duration::from_secs(5))
    });
    let tasks_url = tasks.url.parse().unwrap();
    let gateway = serve_alone("gateway", move || async move {
        let tasks = gateway::TasksClient::new(tasks_url, Duration::from_secs(10)).unwrap();
        gateway::app(tasks, Duration::from_secs(5))
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    // An id chosen by the client is kept all the way down.
    let response = client
        .post(format!("{}/api/tasks", gateway.url))
        .header("x-request-id", "follow-me-1")
        .json(&json!({ "title": "Followed across three services" }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    assert_eq!(response.headers()["x-request-id"], "follow-me-1");
    let task: Task = response.json().await.unwrap();

    completed(
        &gateway.lines_of("follow-me-1"),
        "gateway",
        "/api/tasks",
        201,
    );
    completed(&tasks.lines_of("follow-me-1"), "tasks", "/api/tasks", 201);
    let notifier_lines = notifier.lines_of("follow-me-1");
    completed(&notifier_lines, "notifier", "/events", 202);
    // Not only the closing line: every line written for the request has the id.
    let sent = notifier_lines
        .iter()
        .find(|line| line["message"] == "notification sent")
        .expect("the notifier logs the notification with the request id");
    assert_eq!(sent["task_id"], task.id.to_string());

    // Without an id from the client, the gateway generates the one the two
    // other services log.
    let response = client
        .post(format!("{}/api/tasks", gateway.url))
        .json(&json!({ "title": "Followed with a generated id" }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let generated = response.headers()["x-request-id"]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(Uuid::parse_str(&generated).unwrap().get_version_num(), 4);
    completed(&gateway.lines_of(&generated), "gateway", "/api/tasks", 201);
    completed(&tasks.lines_of(&generated), "tasks", "/api/tasks", 201);
    completed(&notifier.lines_of(&generated), "notifier", "/events", 202);

    // A read stops at `tasks`: the notifier never sees its id.
    let response = client
        .get(format!("{}/api/tasks/{}", gateway.url, task.id))
        .header("x-request-id", "follow-me-2")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    completed(
        &gateway.lines_of("follow-me-2"),
        "gateway",
        "/api/tasks/{id}",
        200,
    );
    completed(
        &tasks.lines_of("follow-me-2"),
        "tasks",
        "/api/tasks/{id}",
        200,
    );
    assert!(notifier.lines_of("follow-me-2").is_empty());

    // Every line of the three outputs is one JSON object naming its service,
    // and no line shows the connection string of the database.
    for (service, served) in [
        ("gateway", &gateway),
        ("tasks", &tasks),
        ("notifier", &notifier),
    ] {
        let lines = served.lines();
        assert!(!lines.is_empty(), "{service}");
        for line in &lines {
            assert_eq!(line["service"], service, "{line}");
            assert!(!line.to_string().contains("arena:arena"), "{line}");
        }
    }

    drop((gateway, tasks, notifier));
    db.drop().await;
}

/// Serves `router` on a free local port and returns its base URL.
async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{addr}")
}
