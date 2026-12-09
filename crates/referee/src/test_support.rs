//! Helpers shared by the unit tests of this crate.
//!
//! When `AppState` gains a field, give it a fake here so that every test
//! keeps building its state with [`state`].

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Method, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use common::Service;
use serde_json::Value;
use tower::ServiceExt;

use crate::auth::AgentKeys;
use crate::bus::{EventBus, DEFAULT_TEXT_WINDOW};
use crate::cluster::FakeCluster;
use crate::config::{
    Config, LogConfig, LogFormat, DEFAULT_AGENTS_LISTEN_ADDR, DEFAULT_LISTEN_ADDR,
    DEFAULT_PROMETHEUS_URL,
};
use crate::engine::{
    Clock, Deps, Engine, FakeSlo, LogOnlySync, MemoryGameStore, NoScoring, Settings, SloThresholds,
};
use crate::faults::Catalogue;
use crate::state::AppState;
use crate::tools::prometheus::FakePrometheus;

/// The key of Red in [`config`].
pub(crate) const RED_KEY: &str = "red-0123456789abcdef0123456789abcdef0123456789";
/// The key of Blue in [`config`].
pub(crate) const BLUE_KEY: &str = "blue-0123456789abcdef0123456789abcdef012345678";

/// A valid configuration that points at nothing real.
pub(crate) fn config() -> Config {
    Config {
        listen_addr: DEFAULT_LISTEN_ADDR,
        agents_listen_addr: DEFAULT_AGENTS_LISTEN_ADDR,
        log: LogConfig {
            format: LogFormat::Text,
            level: tracing::Level::INFO,
        },
        database_url: "postgres://arena:arena@127.0.0.1:5432/arena"
            .parse()
            .unwrap(),
        text_batch_window: DEFAULT_TEXT_WINDOW,
        agent_keys: Some(AgentKeys::new(RED_KEY, BLUE_KEY).unwrap()),
        prometheus_url: DEFAULT_PROMETHEUS_URL.parse().unwrap(),
        slo_thresholds: SloThresholds::default(),
        api_credits: None,
        arena_sync: crate::config::ArenaSyncConfig::Off,
    }
}

/// The parts of an engine on fakes, for a test that drives it: a healthy
/// target with its load generator, green SLOs, an empty record.
pub(crate) fn deps(events: EventBus) -> Deps {
    let cluster = FakeCluster::healthy();
    let mut load_generator = FakeCluster::running_pod(Service::Gateway, "k6-6d8f9c7b5-x2x7q");
    load_generator.containers[0].name = "k6".to_owned();
    cluster.put_pod(None, load_generator);
    Deps {
        store: Arc::new(MemoryGameStore::new()),
        cluster: Arc::new(cluster),
        prometheus: Arc::new(FakePrometheus::new()),
        slo: Arc::new(FakeSlo::green()),
        sync: Arc::new(LogOnlySync),
        scoring: Arc::new(NoScoring),
        events,
        clock: Clock::system(),
        settings: Settings::default(),
        thresholds: SloThresholds::default(),
        catalogue: Catalogue::standard(),
    }
}

/// An engine on fakes with no tournament, publishing on `events`. Needs a
/// Tokio runtime.
pub(crate) fn idle_engine(events: EventBus) -> Engine {
    Engine::idle(deps(events))
}

/// An application state for tests.
///
/// Its pool points at nothing and connects only when a query needs it: enough
/// for handlers that do not touch the database. Code that queries is tested
/// against a real PostgreSQL, in `tests/postgres.rs`. Needs a Tokio runtime:
/// call it from a `#[tokio::test]`.
///
/// Its event bus keeps the events in memory ([`EventBus::in_memory`]). A test
/// that looks at what was published builds its own with [`state_with`] and
/// keeps the store.
pub(crate) fn state() -> AppState {
    state_with(EventBus::in_memory().0)
}

/// [`state`] with the given event bus.
pub(crate) fn state_with(events: EventBus) -> AppState {
    state_with_engine(events.clone(), idle_engine(events))
}

/// [`state`] with the given event bus and engine.
pub(crate) fn state_with_engine(events: EventBus, engine: Engine) -> AppState {
    let config = config();
    let db = crate::db::connect_lazy(&config.database_url).unwrap();
    AppState::new(config, db, events, engine)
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

/// Sends a request with these headers and this body to `app` and returns the
/// status and the JSON body of the response (`null` when it has none).
pub(crate) async fn send(
    app: Router,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request.body(Body::from(body.to_owned())).unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

/// Splits a response into its status and its JSON body.
pub(crate) async fn read_json(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap();
    (status, body)
}
