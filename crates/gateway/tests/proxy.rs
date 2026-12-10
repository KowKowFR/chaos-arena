//! Drives the gateway router in-process against a fake `tasks` service that
//! listens on an ephemeral local port.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::{to_bytes, Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, Uri};
use axum::response::Response;
use axum::Router;
use gateway::{
    app, Config, TasksClient, READINESS_TIMEOUT_VAR, REQUEST_ID_HEADER, TASKS_URL_VAR,
    UPSTREAM_TIMEOUT_VAR,
};
use observability::logging::{self, MemoryWriter};
use observability::LogConfig;
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tower::ServiceExt;
use uuid::Uuid;

/// What the fake upstream answers to every request.
#[derive(Clone)]
struct Reply {
    status: StatusCode,
    headers: Vec<(&'static str, &'static str)>,
    body: &'static str,
    delay: Duration,
}

impl Reply {
    fn new(status: StatusCode, body: &'static str) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body,
            delay: Duration::ZERO,
        }
    }

    fn json(status: StatusCode, body: &'static str) -> Self {
        Self::new(status, body).header("content-type", "application/json")
    }

    fn header(mut self, name: &'static str, value: &'static str) -> Self {
        self.headers.push((name, value));
        self
    }

    fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

/// A request as the fake upstream received it.
#[derive(Debug, Clone)]
struct Received {
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
}

#[derive(Clone)]
struct Upstream {
    addr: SocketAddr,
    reply: Reply,
    received: Arc<Mutex<Vec<Received>>>,
}

impl Upstream {
    /// Starts a fake `tasks` service that answers `reply` to every request.
    async fn start(reply: Reply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream = Self {
            addr: listener.local_addr().unwrap(),
            reply,
            received: Arc::default(),
        };
        let router = Router::new()
            .fallback(Self::answer)
            .with_state(upstream.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        upstream
    }

    async fn answer(
        State(upstream): State<Self>,
        method: Method,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        upstream.received.lock().unwrap().push(Received {
            method,
            uri,
            headers,
            body,
        });
        tokio::time::sleep(upstream.reply.delay).await;

        let mut response = Response::new(Body::from(upstream.reply.body));
        *response.status_mut() = upstream.reply.status;
        for (name, value) in &upstream.reply.headers {
            response
                .headers_mut()
                .append(*name, HeaderValue::from_static(value));
        }
        response
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The only request received so far.
    fn single_request(&self) -> Received {
        let received = self.received.lock().unwrap();
        assert_eq!(received.len(), 1, "requests received: {received:?}");
        received[0].clone()
    }

    fn request_count(&self) -> usize {
        self.received.lock().unwrap().len()
    }
}

/// Builds the gateway the way `main` does, from environment-style variables.
fn gateway(tasks_url: &str, timeout_ms: u64) -> Router {
    gateway_with_readiness_timeout(tasks_url, timeout_ms, 1_000)
}

fn gateway_with_readiness_timeout(
    tasks_url: &str,
    timeout_ms: u64,
    readiness_timeout_ms: u64,
) -> Router {
    let config = Config::from_vars(|name| match name {
        TASKS_URL_VAR => Some(tasks_url.to_owned()),
        UPSTREAM_TIMEOUT_VAR => Some(timeout_ms.to_string()),
        READINESS_TIMEOUT_VAR => Some(readiness_timeout_ms.to_string()),
        _ => None,
    })
    .unwrap();
    app(
        TasksClient::new(config.tasks_url, config.upstream_timeout).unwrap(),
        config.readiness_timeout,
    )
}

fn request(method: Method, uri: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap()
}

async fn body_of(response: Response) -> Bytes {
    to_bytes(response.into_body(), usize::MAX).await.unwrap()
}

/// Base URL of a local port that refuses connections: a listener took the
/// port from the operating system and released it right away.
async fn refusing_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

#[tokio::test]
async fn a_successful_upstream_answer_is_returned_unchanged() {
    let tasks = r#"[{"id":"7","title":"water the plants"}]"#;
    let upstream = Upstream::start(Reply::json(StatusCode::OK, tasks)).await;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(request(Method::GET, "/api/tasks"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "application/json"
    );
    assert_eq!(body_of(response).await, tasks);
    let received = upstream.single_request();
    assert_eq!(received.method, Method::GET);
    assert_eq!(received.uri, "/api/tasks");
}

#[tokio::test]
async fn a_created_task_goes_through_with_its_method_headers_and_body() {
    let created = r#"{"id":"8","title":"buy milk"}"#;
    let upstream = Upstream::start(
        Reply::json(StatusCode::CREATED, created).header("location", "/api/tasks/8"),
    )
    .await;
    let payload = r#"{"title":"buy milk"}"#;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/tasks")
                .header("content-type", "application/json")
                .header("accept", "application/json")
                .header("authorization", "Bearer secret")
                .body(Body::from(payload))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers().get("location").unwrap(), "/api/tasks/8");
    assert_eq!(body_of(response).await, created);
    let received = upstream.single_request();
    assert_eq!(received.method, Method::POST);
    assert_eq!(received.body, payload);
    assert_eq!(received.headers["content-type"], "application/json");
    assert_eq!(received.headers["accept"], "application/json");
    assert_eq!(received.headers["authorization"], "Bearer secret");
    assert_eq!(
        received.headers["content-length"],
        payload.len().to_string()
    );
}

#[tokio::test]
async fn an_empty_upstream_answer_stays_empty() {
    let upstream = Upstream::start(Reply::new(StatusCode::NO_CONTENT, "")).await;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(request(Method::DELETE, "/api/tasks/8"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(body_of(response).await.is_empty());
    let received = upstream.single_request();
    assert_eq!(received.method, Method::DELETE);
    assert_eq!(received.uri, "/api/tasks/8");
}

#[tokio::test]
async fn upstream_client_errors_are_returned_unchanged() {
    for (status, body) in [
        (StatusCode::NOT_FOUND, r#"{"error":"task not found"}"#),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            r#"{"error":"title must not be empty"}"#,
        ),
        (StatusCode::METHOD_NOT_ALLOWED, ""),
    ] {
        let upstream = Upstream::start(Reply::json(status, body)).await;

        let response = gateway(&upstream.url(), 1_000)
            .oneshot(request(Method::GET, "/api/tasks/unknown"))
            .await
            .unwrap();

        assert_eq!(response.status(), status);
        assert_eq!(body_of(response).await, body);
    }
}

#[tokio::test]
async fn upstream_server_errors_are_returned_unchanged() {
    for (status, body) in [
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"database unavailable"}"#,
        ),
        (StatusCode::BAD_GATEWAY, "notifier unreachable"),
        (StatusCode::SERVICE_UNAVAILABLE, ""),
        (StatusCode::GATEWAY_TIMEOUT, "notifier timed out"),
    ] {
        let upstream = Upstream::start(Reply::new(status, body)).await;

        let response = gateway(&upstream.url(), 1_000)
            .oneshot(request(Method::GET, "/api/tasks"))
            .await
            .unwrap();

        assert_eq!(response.status(), status);
        assert_eq!(body_of(response).await, body);
    }
}

#[tokio::test]
async fn an_upstream_redirect_is_returned_and_not_followed() {
    let upstream = Upstream::start(
        Reply::new(StatusCode::TEMPORARY_REDIRECT, "").header("location", "/api/tasks"),
    )
    .await;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(request(Method::GET, "/api/tasks/latest"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(response.headers().get("location").unwrap(), "/api/tasks");
    assert_eq!(upstream.request_count(), 1);
}

#[tokio::test]
async fn the_path_and_the_query_string_are_preserved() {
    let upstream = Upstream::start(Reply::json(StatusCode::OK, "[]")).await;
    let gateway = gateway(&upstream.url(), 1_000);

    for uri in [
        "/api/tasks?done=false&limit=20&q=milk%20and%20bread&tag=a%2Fb",
        "/api/tasks/6f1c2a9e-0b7d-4c55-9a53-2f1f0f3f8a10?fields=id,title",
        "/api/tasks/a%20b",
        "/api/tasks?",
    ] {
        let response = gateway
            .clone()
            .oneshot(request(Method::GET, uri))
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
    }

    let received = upstream.received.lock().unwrap();
    let uris: Vec<String> = received.iter().map(|r| r.uri.to_string()).collect();
    assert_eq!(
        uris,
        [
            "/api/tasks?done=false&limit=20&q=milk%20and%20bread&tag=a%2Fb",
            "/api/tasks/6f1c2a9e-0b7d-4c55-9a53-2f1f0f3f8a10?fields=id,title",
            "/api/tasks/a%20b",
            "/api/tasks?",
        ]
    );
}

#[tokio::test]
async fn hop_by_hop_headers_stop_at_the_gateway_in_both_directions() {
    let upstream = Upstream::start(
        Reply::json(StatusCode::OK, "[]")
            .header("keep-alive", "timeout=5")
            .header("x-tasks-version", "1"),
    )
    .await;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(
            Request::builder()
                .uri("/api/tasks")
                .header("host", "arena.example")
                .header("connection", "x-debug")
                .header("x-debug", "1")
                .header("proxy-authorization", "Basic abc")
                .header("x-client", "k6")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert!(response.headers().get("keep-alive").is_none());
    assert_eq!(response.headers().get("x-tasks-version").unwrap(), "1");
    let received = upstream.single_request();
    assert_eq!(received.headers["x-client"], "k6");
    assert_eq!(received.headers["host"], upstream.addr.to_string());
    assert!(received.headers.get("x-debug").is_none());
    assert!(received.headers.get("proxy-authorization").is_none());
}

#[tokio::test]
async fn a_slow_upstream_gives_a_gateway_timeout() {
    let upstream =
        Upstream::start(Reply::json(StatusCode::OK, "[]").after(Duration::from_secs(5))).await;
    let started = Instant::now();

    let response = gateway(&upstream.url(), 100)
        .oneshot(
            Request::builder()
                .uri("/api/tasks")
                .header(REQUEST_ID_HEADER, "slow-1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(response.headers().get(REQUEST_ID_HEADER).unwrap(), "slow-1");
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "application/json"
    );
    let body: Value = serde_json::from_slice(&body_of(response).await).unwrap();
    assert_eq!(
        body,
        json!({
            "error": "upstream_timeout",
            "message": "the tasks service did not answer in time",
        })
    );
    assert_eq!(upstream.request_count(), 1);
}

#[tokio::test]
async fn an_upstream_faster_than_the_timeout_is_not_cut_off() {
    let upstream =
        Upstream::start(Reply::json(StatusCode::OK, "[]").after(Duration::from_millis(50))).await;

    let response = gateway(&upstream.url(), 5_000)
        .oneshot(request(Method::GET, "/api/tasks"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_of(response).await, "[]");
}

#[tokio::test]
async fn an_unreachable_upstream_gives_a_bad_gateway() {
    let response = gateway(&refusing_url().await, 5_000)
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/tasks")
                .header(REQUEST_ID_HEADER, "down-1")
                .body(Body::from(r#"{"title":"buy milk"}"#))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(response.headers().get(REQUEST_ID_HEADER).unwrap(), "down-1");
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "application/json"
    );
    let body: Value = serde_json::from_slice(&body_of(response).await).unwrap();
    assert_eq!(
        body,
        json!({
            "error": "upstream_unavailable",
            "message": "the tasks service could not be reached",
        })
    );
}

#[tokio::test]
async fn an_upstream_that_hangs_up_without_answering_gives_a_bad_gateway() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (connection, _) = listener.accept().await.unwrap();
            drop(connection);
        }
    });

    let response = gateway(&url, 5_000)
        .oneshot(request(Method::GET, "/api/tasks"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let body: Value = serde_json::from_slice(&body_of(response).await).unwrap();
    assert_eq!(body["error"], "upstream_unavailable");
}

#[tokio::test]
async fn a_client_request_id_is_forwarded_and_echoed() {
    let upstream = Upstream::start(Reply::json(StatusCode::OK, "[]")).await;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(
            Request::builder()
                .uri("/api/tasks")
                .header(REQUEST_ID_HEADER, "client-chosen-id")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(
        response.headers().get(REQUEST_ID_HEADER).unwrap(),
        "client-chosen-id"
    );
    let received = upstream.single_request();
    let forwarded: Vec<_> = received.headers.get_all(REQUEST_ID_HEADER).iter().collect();
    assert_eq!(forwarded, ["client-chosen-id"]);
}

#[tokio::test]
async fn a_request_id_is_generated_when_the_client_sends_none() {
    let upstream = Upstream::start(Reply::json(StatusCode::OK, "[]")).await;
    let gateway = gateway(&upstream.url(), 1_000);

    let mut echoed = Vec::new();
    for _ in 0..2 {
        let response = gateway
            .clone()
            .oneshot(request(Method::GET, "/api/tasks"))
            .await
            .unwrap();
        let id = response.headers().get(REQUEST_ID_HEADER).unwrap().clone();
        Uuid::parse_str(id.to_str().unwrap()).unwrap();
        echoed.push(id);
    }

    assert_ne!(echoed[0], echoed[1]);
    let received = upstream.received.lock().unwrap();
    let forwarded: Vec<_> = received
        .iter()
        .map(|request| request.headers[REQUEST_ID_HEADER].clone())
        .collect();
    assert_eq!(forwarded, echoed);
}

#[tokio::test]
async fn an_unusable_client_request_id_is_replaced() {
    let upstream = Upstream::start(Reply::json(StatusCode::OK, "[]")).await;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(
            Request::builder()
                .uri("/api/tasks")
                .header(REQUEST_ID_HEADER, "")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let echoed = response.headers().get(REQUEST_ID_HEADER).unwrap().clone();
    Uuid::parse_str(echoed.to_str().unwrap()).unwrap();
    assert_eq!(upstream.single_request().headers[REQUEST_ID_HEADER], echoed);
}

#[tokio::test]
async fn the_gateway_request_id_wins_over_one_set_by_the_upstream() {
    let upstream = Upstream::start(
        Reply::json(StatusCode::OK, "[]").header(REQUEST_ID_HEADER, "set-by-upstream"),
    )
    .await;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(
            Request::builder()
                .uri("/api/tasks")
                .header(REQUEST_ID_HEADER, "client-chosen-id")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let echoed: Vec<_> = response
        .headers()
        .get_all(REQUEST_ID_HEADER)
        .iter()
        .collect();
    assert_eq!(echoed, ["client-chosen-id"]);
}

#[tokio::test]
async fn a_path_outside_the_proxied_routes_is_not_forwarded() {
    let upstream = Upstream::start(Reply::json(StatusCode::OK, "[]")).await;
    let gateway = gateway(&upstream.url(), 1_000);

    for uri in ["/", "/api", "/api/users", "/api/tasks/8/comments"] {
        let response = gateway
            .clone()
            .oneshot(request(Method::GET, uri))
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
        assert!(response.headers().contains_key(REQUEST_ID_HEADER), "{uri}");
    }
    assert_eq!(upstream.request_count(), 0);
}

async fn json_of(response: Response) -> Value {
    serde_json::from_slice(&body_of(response).await).unwrap()
}

#[tokio::test]
async fn the_gateway_is_alive_whatever_the_state_of_the_tasks_service() {
    let response = gateway(&refusing_url().await, 1_000)
        .oneshot(request(Method::GET, "/healthz"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_of(response).await,
        json!({ "status": "ok", "service": "gateway" })
    );
}

#[tokio::test]
async fn the_gateway_is_ready_when_the_tasks_service_answers_its_liveness_probe() {
    let upstream = Upstream::start(Reply::json(StatusCode::OK, r#"{"status":"ok"}"#)).await;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(request(Method::GET, "/readyz"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        json_of(response).await,
        json!({ "status": "ready", "checks": { "tasks": "ok" } })
    );
    let received = upstream.single_request();
    assert_eq!(received.method, Method::GET);
    assert_eq!(received.uri, "/healthz");
}

#[tokio::test]
async fn the_gateway_is_not_ready_when_the_tasks_service_is_unreachable() {
    let response = gateway(&refusing_url().await, 1_000)
        .oneshot(request(Method::GET, "/readyz"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        json_of(response).await,
        json!({
            "status": "not_ready",
            "checks": { "tasks": "connection failed" },
            "error": "tasks: connection failed",
        })
    );
}

#[tokio::test]
async fn the_gateway_is_not_ready_when_the_tasks_service_answers_an_error() {
    let upstream = Upstream::start(Reply::new(StatusCode::INTERNAL_SERVER_ERROR, "")).await;

    let response = gateway(&upstream.url(), 1_000)
        .oneshot(request(Method::GET, "/readyz"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(json_of(response).await["error"], "tasks: answered 500");
}

#[tokio::test]
async fn the_gateway_is_not_ready_when_the_tasks_service_is_too_slow() {
    let upstream =
        Upstream::start(Reply::new(StatusCode::OK, "").after(Duration::from_secs(5))).await;
    let started = Instant::now();

    let response = gateway_with_readiness_timeout(&upstream.url(), 5_000, 100)
        .oneshot(request(Method::GET, "/readyz"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        json_of(response).await["error"],
        "tasks: no answer within 100 ms"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn repeated_readiness_probes_reach_the_tasks_service_once() {
    let upstream = Upstream::start(Reply::new(StatusCode::OK, "")).await;
    let gateway = gateway(&upstream.url(), 1_000);

    for _ in 0..20 {
        let response = gateway
            .clone()
            .oneshot(request(Method::GET, "/readyz"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    assert_eq!(upstream.request_count(), 1);
}

#[tokio::test]
async fn the_probes_are_answered_by_the_gateway_and_never_proxied() {
    let upstream = Upstream::start(Reply::json(StatusCode::IM_A_TEAPOT, "{}")).await;
    let gateway = gateway(&upstream.url(), 1_000);

    let response = gateway
        .clone()
        .oneshot(request(Method::GET, "/healthz"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(upstream.request_count(), 0);
}

async fn metrics_of(gateway: &Router) -> String {
    let response = gateway
        .clone()
        .oneshot(request(Method::GET, "/metrics"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    String::from_utf8(body_of(response).await.to_vec()).unwrap()
}

fn requests_total(method: &str, route: &str, status: u16, count: u64) -> String {
    format!(
        "http_server_requests_total{{method=\"{method}\",route=\"{route}\",status=\"{status}\"}} {count}\n"
    )
}

#[tokio::test]
async fn proxied_requests_are_counted_by_route_template_and_upstream_status() {
    let upstream = Upstream::start(Reply::json(StatusCode::NOT_FOUND, "{}")).await;
    let gateway = gateway(&upstream.url(), 1_000);

    for uri in ["/api/tasks/1", "/api/tasks/2?fields=id", "/api/tasks"] {
        gateway
            .clone()
            .oneshot(request(Method::GET, uri))
            .await
            .unwrap();
    }

    let text = metrics_of(&gateway).await;
    assert!(
        text.contains(&requests_total("GET", "/api/tasks/{id}", 404, 2)),
        "{text}"
    );
    assert!(
        text.contains(&requests_total("GET", "/api/tasks", 404, 1)),
        "{text}"
    );
    assert!(!text.contains("/api/tasks/1"), "{text}");
    // The scrape itself is answered by the gateway and not proxied.
    assert_eq!(upstream.request_count(), 3);
}

#[tokio::test]
async fn the_answers_of_the_gateway_itself_are_counted_as_errors() {
    let slow =
        Upstream::start(Reply::json(StatusCode::OK, "[]").after(Duration::from_secs(5))).await;
    let timing_out = gateway(&slow.url(), 100);
    let unreachable = gateway(&refusing_url().await, 1_000);

    timing_out
        .clone()
        .oneshot(request(Method::GET, "/api/tasks"))
        .await
        .unwrap();
    unreachable
        .clone()
        .oneshot(request(Method::POST, "/api/tasks"))
        .await
        .unwrap();
    unreachable
        .clone()
        .oneshot(request(Method::GET, "/somewhere/else"))
        .await
        .unwrap();

    let text = metrics_of(&timing_out).await;
    assert!(
        text.contains(&requests_total("GET", "/api/tasks", 504, 1)),
        "{text}"
    );
    // The request was cut at the timeout of 100 ms: it took longer than 0.1 s.
    let bucket = |le: &str| {
        format!(
            "http_server_request_duration_seconds_bucket{{method=\"GET\",route=\"/api/tasks\",status=\"504\",le=\"{le}\"}}"
        )
    };
    assert!(text.contains(&format!("{} 0\n", bucket("0.1"))), "{text}");
    assert!(text.contains(&format!("{} 1\n", bucket("+Inf"))), "{text}");

    let text = metrics_of(&unreachable).await;
    assert!(
        text.contains(&requests_total("POST", "/api/tasks", 502, 1)),
        "{text}"
    );
    assert!(
        text.contains(&requests_total("GET", "unmatched", 404, 1)),
        "{text}"
    );
}

#[tokio::test]
async fn probes_and_scrapes_do_not_appear_in_the_request_metrics() {
    let upstream = Upstream::start(Reply::new(StatusCode::OK, "")).await;
    let gateway = gateway(&upstream.url(), 1_000);

    for uri in ["/healthz", "/readyz", "/metrics"] {
        let response = gateway
            .clone()
            .oneshot(request(Method::GET, uri))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
    }

    let text = metrics_of(&gateway).await;
    assert!(!text.contains("http_server_requests_total{"), "{text}");
}

#[tokio::test]
async fn an_upstream_failure_is_logged_with_the_request_id() {
    let output = MemoryWriter::new();
    let dispatch = logging::dispatch("gateway", &LogConfig::default(), output.clone());
    let _guard = tracing::dispatcher::set_default(&dispatch);

    gateway(&refusing_url().await, 1_000)
        .oneshot(
            Request::builder()
                .uri("/api/tasks/42?token=hidden")
                .header(REQUEST_ID_HEADER, "down-7")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let lines: Vec<Value> = output
        .lines()
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0]["message"], "upstream call failed");
    assert_eq!(lines[0]["timeout_ms"], 1_000);
    assert!(lines[0]["error"]
        .as_str()
        .unwrap()
        .starts_with("the tasks service could not be reached"));
    assert_eq!(lines[1]["message"], "request completed");
    assert_eq!(lines[1]["status"], 502);
    for line in &lines {
        assert_eq!(line["level"], "WARN");
        assert_eq!(line["service"], "gateway");
        assert_eq!(line["request_id"], "down-7");
        assert_eq!(line["method"], "GET");
        assert_eq!(line["route"], "/api/tasks/{id}");
    }
    // The query string of a request never reaches the logs.
    assert!(!output.lines().join("\n").contains("hidden"));
}

/// The gateway in front of the copies `peers` of `tasks`, called one by one.
fn gateway_with_peers(peers: &[&Upstream]) -> Router {
    let pool = Arc::new(gateway::peers::PeerPool::default());
    pool.set_peers(peers.iter().map(|peer| peer.addr).collect());
    let tasks = TasksClient::new(
        peers[0].url().parse().unwrap(),
        Duration::from_millis(2_000),
    )
    .unwrap()
    .with_peers(pool);
    app(tasks, Duration::from_millis(1_000))
}

#[tokio::test]
async fn with_peers_a_failing_copy_is_set_aside_and_the_other_answers() {
    let broken = Upstream::start(Reply::json(StatusCode::INTERNAL_SERVER_ERROR, "{}")).await;
    let healthy = Upstream::start(Reply::json(StatusCode::OK, "[]")).await;
    let router = gateway_with_peers(&[&broken, &healthy]);

    for _ in 0..6 {
        let response = router
            .clone()
            .oneshot(request(Method::GET, "/api/tasks"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
    // Tried once, then left aside.
    assert_eq!(broken.request_count(), 1);
    assert_eq!(healthy.request_count(), 6);
}

#[tokio::test]
async fn with_peers_a_slow_copy_is_given_up_quickly() {
    let slow =
        Upstream::start(Reply::json(StatusCode::OK, "[]").after(Duration::from_secs(5))).await;
    let healthy = Upstream::start(Reply::json(StatusCode::OK, "[]")).await;
    let router = gateway_with_peers(&[&slow, &healthy]);

    let started = Instant::now();
    for _ in 0..4 {
        let response = router
            .clone()
            .oneshot(request(Method::GET, "/api/tasks"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}
