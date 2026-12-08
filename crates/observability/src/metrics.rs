//! Prometheus metrics of the HTTP server, exposed on `GET /metrics`.
//!
//! | Metric                                 | Type      | Labels                      |
//! |----------------------------------------|-----------|-----------------------------|
//! | `http_server_requests_total`           | counter   | `method`, `route`, `status` |
//! | `http_server_request_duration_seconds` | histogram | `method`, `route`, `status` |
//!
//! - `method` is the HTTP method in upper case, or `OTHER` for a method that
//!   is not a standard one.
//! - `route` is the template of the matched route, for example
//!   `/api/tasks/{id}`, never the path of the request. A request that matches
//!   no route is counted under `unmatched`.
//! - `status` is the status code of the response. `499` stands for a request
//!   whose client went away before the response was ready.
//!
//! Every service owns its registry: nothing is installed process-wide, so
//! several services can live in one process, as they do in the tests.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::http::header::CONTENT_TYPE;
use axum::http::Method;
use axum::routing::get;
use axum::Router;
use metrics::{counter, describe_counter, describe_histogram, histogram, Unit};
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle, PrometheusRecorder};

/// Path of the metrics endpoint.
pub const METRICS_PATH: &str = "/metrics";

/// Counter of the requests served.
pub const REQUESTS_TOTAL: &str = "http_server_requests_total";
/// Histogram of the time taken to produce a response, in seconds.
pub const REQUEST_DURATION_SECONDS: &str = "http_server_request_duration_seconds";

/// Upper bounds of the histogram buckets, in seconds.
///
/// They follow the latencies of the application: a read takes a few
/// milliseconds, a create waits about 50 ms for the notifier, a latency fault
/// adds hundreds of milliseconds, the gateway and the notifier client give up
/// after 2 s (a request cut there falls between `2.0` and `2.5`) and the
/// database pool after 3 s.
pub const DURATION_BUCKETS: [f64; 17] = [
    0.005, 0.01, 0.025, 0.05, 0.075, 0.1, 0.15, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 2.5, 3.0, 5.0, 10.0,
];

/// Value of the `route` label for a request that matches no route.
pub const UNMATCHED_ROUTE: &str = "unmatched";
/// Value of the `method` label for a method that is not a standard one.
pub const OTHER_METHOD: &str = "OTHER";
/// Value of the `status` label for a request whose client closed the
/// connection before the response was ready. No response carries it.
pub const CLIENT_CLOSED_REQUEST: u16 = 499;

/// Content type of the Prometheus text exposition format.
const TEXT_FORMAT: &str = "text/plain; version=0.0.4; charset=utf-8";

/// The recorder keeps raw histogram samples until they are folded into the
/// buckets, on a scrape or on upkeep. Upkeep runs every this many requests,
/// so memory stays bounded when nothing scrapes the service.
const UPKEEP_EVERY: u64 = 256;

/// The metrics registry of one service. Cloning is cheap and every clone
/// shares the same registry.
#[derive(Clone)]
pub struct Metrics {
    inner: Arc<Inner>,
}

struct Inner {
    recorder: PrometheusRecorder,
    handle: PrometheusHandle,
    recorded: AtomicU64,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    /// Creates an empty registry with the two metrics described.
    pub fn new() -> Self {
        // `set_buckets` only fails on an empty list, which `DURATION_BUCKETS`
        // is not; a test checks that the buckets are rendered.
        let builder = PrometheusBuilder::new()
            .set_buckets(&DURATION_BUCKETS)
            .unwrap_or_else(|_| PrometheusBuilder::new());
        let recorder = builder.build_recorder();
        let handle = recorder.handle();
        metrics::with_local_recorder(&recorder, || {
            describe_counter!(REQUESTS_TOTAL, Unit::Count, "Requests served.");
            describe_histogram!(
                REQUEST_DURATION_SECONDS,
                Unit::Seconds,
                "Time taken to produce the response, in seconds."
            );
        });
        Self {
            inner: Arc::new(Inner {
                recorder,
                handle,
                recorded: AtomicU64::new(0),
            }),
        }
    }

    /// Counts one request and records how long its response took.
    ///
    /// `method` and `route` must come from a bounded set: see
    /// [`method_label`] and [`UNMATCHED_ROUTE`].
    pub fn record_request(
        &self,
        method: &'static str,
        route: &str,
        status: u16,
        duration: Duration,
    ) {
        metrics::with_local_recorder(&self.inner.recorder, || {
            let labels = [
                ("method", method.to_owned()),
                ("route", route.to_owned()),
                ("status", status.to_string()),
            ];
            counter!(REQUESTS_TOTAL, &labels).increment(1);
            histogram!(REQUEST_DURATION_SECONDS, &labels).record(duration.as_secs_f64());
        });
        if self.inner.recorded.fetch_add(1, Ordering::Relaxed) % UPKEEP_EVERY == UPKEEP_EVERY - 1 {
            self.inner.handle.run_upkeep();
        }
    }

    /// Renders every metric in the Prometheus text exposition format.
    pub fn render(&self) -> String {
        self.inner.handle.render()
    }
}

/// Returns the `method` label of a request: the method itself when it is a
/// standard one, [`OTHER_METHOD`] otherwise, so a client cannot create
/// series by inventing methods.
pub fn method_label(method: &Method) -> &'static str {
    match method.as_str() {
        "GET" => "GET",
        "HEAD" => "HEAD",
        "POST" => "POST",
        "PUT" => "PUT",
        "DELETE" => "DELETE",
        "PATCH" => "PATCH",
        "OPTIONS" => "OPTIONS",
        "CONNECT" => "CONNECT",
        "TRACE" => "TRACE",
        _ => OTHER_METHOD,
    }
}

/// Adds the metrics endpoint to `router`.
pub(crate) fn add_route(router: Router, metrics: Metrics) -> Router {
    router.route(
        METRICS_PATH,
        get(move || async move { ([(CONTENT_TYPE, TEXT_FORMAT)], metrics.render()) }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LABELS: &str = r#"method="GET",route="/api/tasks",status="200""#;

    #[test]
    fn a_request_is_counted_with_its_method_route_and_status() {
        let metrics = Metrics::new();

        metrics.record_request("GET", "/api/tasks", 200, Duration::from_millis(3));
        metrics.record_request("GET", "/api/tasks", 200, Duration::from_millis(4));
        metrics.record_request("POST", "/api/tasks", 502, Duration::from_millis(60));

        let text = metrics.render();
        assert!(
            text.contains(&format!("http_server_requests_total{{{LABELS}}} 2\n")),
            "{text}"
        );
        assert!(
            text.contains(
                "http_server_requests_total{method=\"POST\",route=\"/api/tasks\",status=\"502\"} 1\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn durations_fall_into_the_documented_buckets() {
        let metrics = Metrics::new();

        metrics.record_request("GET", "/api/tasks", 200, Duration::from_millis(3));
        metrics.record_request("GET", "/api/tasks", 200, Duration::from_millis(60));
        metrics.record_request("GET", "/api/tasks", 200, Duration::from_millis(2001));

        let text = metrics.render();
        let name = "http_server_request_duration_seconds";
        for (le, count) in [
            ("0.005", 1),
            ("0.05", 1),
            ("0.075", 2),
            ("2", 2),
            ("2.5", 3),
            ("10", 3),
            ("+Inf", 3),
        ] {
            assert!(
                text.contains(&format!("{name}_bucket{{{LABELS},le=\"{le}\"}} {count}\n")),
                "le={le}: {text}"
            );
        }
        assert!(
            text.contains(&format!("{name}_count{{{LABELS}}} 3\n")),
            "{text}"
        );
        assert!(
            text.contains(&format!("{name}_sum{{{LABELS}}} 2.064")),
            "{text}"
        );
        // One line per bound, plus `+Inf`.
        let buckets = text.matches(&format!("{name}_bucket{{")).count();
        assert_eq!(buckets, DURATION_BUCKETS.len() + 1);
    }

    #[test]
    fn the_metrics_are_typed_and_described() {
        let metrics = Metrics::new();
        metrics.record_request("GET", "/api/tasks", 200, Duration::from_millis(3));

        let text = metrics.render();

        assert!(
            text.contains("# TYPE http_server_requests_total counter\n"),
            "{text}"
        );
        assert!(
            text.contains("# TYPE http_server_request_duration_seconds histogram\n"),
            "{text}"
        );
        assert!(
            text.contains("# HELP http_server_requests_total "),
            "{text}"
        );
        assert!(
            text.contains("# HELP http_server_request_duration_seconds "),
            "{text}"
        );
    }

    #[test]
    fn the_buckets_are_sorted_and_cover_the_two_second_timeouts() {
        assert!(DURATION_BUCKETS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(DURATION_BUCKETS.contains(&2.0));
        assert!(DURATION_BUCKETS
            .iter()
            .any(|bound| *bound > 2.0 && *bound < 3.0));
    }

    #[test]
    fn every_registry_is_independent() {
        let gateway = Metrics::new();
        let tasks = Metrics::new();

        gateway.record_request("GET", "/api/tasks", 200, Duration::from_millis(3));

        assert!(gateway.render().contains("http_server_requests_total{"));
        assert!(!tasks.render().contains("http_server_requests_total{"));
    }

    #[test]
    fn counts_stay_exact_across_upkeep_runs() {
        let metrics = Metrics::new();
        let requests = UPKEEP_EVERY * 3 + 5;

        for _ in 0..requests {
            metrics.record_request("GET", "/api/tasks", 200, Duration::from_millis(3));
        }

        let text = metrics.render();
        assert!(
            text.contains(&format!(
                "http_server_requests_total{{{LABELS}}} {requests}\n"
            )),
            "{text}"
        );
        assert!(
            text.contains(&format!(
                "http_server_request_duration_seconds_count{{{LABELS}}} {requests}\n"
            )),
            "{text}"
        );
    }

    #[test]
    fn standard_methods_keep_their_name_and_the_others_share_one_label() {
        for method in [
            Method::GET,
            Method::HEAD,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::PATCH,
            Method::OPTIONS,
            Method::CONNECT,
            Method::TRACE,
        ] {
            assert_eq!(method_label(&method), method.as_str());
        }
        let invented = Method::from_bytes(b"PURGE-42").unwrap();
        assert_eq!(method_label(&invented), OTHER_METHOD);
    }
}
