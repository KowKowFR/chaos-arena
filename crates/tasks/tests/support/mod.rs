//! Runs a service of the target application the way it runs in production,
//! as far as its logs go: alone on its own thread, with its own runtime and
//! its own log output. Several services can then live in one test process
//! without sharing a log stream.

use std::future::Future;

use axum::Router;
use observability::logging::{self, MemoryWriter};
use observability::LogConfig;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

/// A service that is being served. It stops when the value is dropped.
pub struct Served {
    /// Base URL of the service.
    pub url: String,
    logs: MemoryWriter,
    _stop: oneshot::Sender<()>,
}

impl Served {
    /// Every log line the service wrote so far, parsed. Panics when a line
    /// is not a JSON object: that is the contract of the log output.
    pub fn lines(&self) -> Vec<Value> {
        self.logs
            .lines()
            .iter()
            .map(|line| {
                let value: Value = serde_json::from_str(line)
                    .unwrap_or_else(|error| panic!("not a JSON line ({error}): {line}"));
                assert!(value.is_object(), "not a JSON object: {line}");
                value
            })
            .collect()
    }

    /// The log lines of the service that carry `request_id`.
    pub fn lines_of(&self, request_id: &str) -> Vec<Value> {
        self.lines()
            .into_iter()
            .filter(|line| line["request_id"] == request_id)
            .collect()
    }
}

/// Serves the router returned by `build` on a free local port, as the
/// service named `service`.
///
/// `build` runs on the thread of the service, inside its runtime: what it
/// creates there (a database pool, an HTTP client) belongs to that runtime.
pub fn serve_alone<F, Fut>(service: &'static str, build: F) -> Served
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = Router>,
{
    // Bound here, so the URL is known and connections queue up while the
    // service starts.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());

    let logs = MemoryWriter::new();
    let dispatch = logging::dispatch(service, &LogConfig::default(), logs.clone());
    let (stop, stopped) = oneshot::channel::<()>();

    std::thread::spawn(move || {
        // Everything logged on this thread, and so by every task of the
        // runtime below, goes to the output of this service.
        let _guard = tracing::dispatcher::set_default(&dispatch);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let router = build().await;
            let listener = TcpListener::from_std(listener).unwrap();
            axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    // Resolves when the `Served` value is dropped.
                    let _ = stopped.await;
                })
                .await
                .unwrap();
        });
    });

    Served {
        url,
        logs,
        _stop: stop,
    }
}

/// Asserts that `lines` holds exactly one line closing a request, with the
/// given route and status, and returns it.
pub fn completed(lines: &[Value], service: &str, route: &str, status: u16) -> Value {
    let closing: Vec<&Value> = lines
        .iter()
        .filter(|line| line["message"] == "request completed")
        .collect();
    assert_eq!(closing.len(), 1, "{service}: {lines:?}");
    let line = closing[0];
    assert_eq!(line["service"], service, "{line}");
    assert_eq!(line["route"], route, "{line}");
    assert_eq!(line["status"], status, "{line}");
    assert!(line["duration_ms"].is_number(), "{line}");
    assert!(line["timestamp"].is_string(), "{line}");
    line.clone()
}
