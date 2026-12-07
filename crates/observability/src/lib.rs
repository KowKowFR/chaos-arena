//! Target app: what the `gateway`, `tasks` and `notifier` services share to
//! be observable. `docs/observability.md` is the contract seen from outside.
//!
//! - [`probes`]: `GET /healthz` and `GET /readyz`.
//! - [`metrics`]: `GET /metrics`, with the count and the duration of the
//!   requests by method, route and status.
//!
//! A service builds its router, then hands it to [`instrument`].

mod http;
pub mod metrics;
pub mod probes;

use axum::{middleware, Router};

pub use metrics::{
    method_label, Metrics, CLIENT_CLOSED_REQUEST, DURATION_BUCKETS, METRICS_PATH, OTHER_METHOD,
    REQUESTS_TOTAL, REQUEST_DURATION_SECONDS, UNMATCHED_ROUTE,
};

pub use probes::{
    parse_readiness_timeout, CheckError, Readiness, ReadinessCheck, ReadinessReport,
    DEFAULT_READINESS_TIMEOUT, HEALTH_PATH, READINESS_CACHE, READINESS_TIMEOUT_VAR, READY_PATH,
};

/// Makes the router of `service` observable.
///
/// - Every request to a route of `router`, or to no route at all, is counted
///   and timed in a metrics registry that belongs to the returned router.
/// - `GET /healthz`, `GET /readyz` and `GET /metrics` are added. They are not
///   counted: probes and scrapes would drown the traffic of the service.
///
/// `service` is the name of the service, for example `gateway`. `readiness`
/// holds the checks of the dependencies the service cannot work without.
///
/// The layers `router` already has keep covering its routes and its
/// fallback, and do not cover the added routes.
///
/// # Panics
///
/// Panics when `router` already has a route on one of the added paths.
pub fn instrument(service: &'static str, router: Router, readiness: Readiness) -> Router {
    let metrics = Metrics::new();
    let router = router.layer(middleware::from_fn_with_state(metrics.clone(), http::track));
    let router = probes::add_routes(router, service, readiness);
    metrics::add_route(router, metrics)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use axum::body::{to_bytes, Body};
    use axum::extract::Request;
    use axum::http::StatusCode;
    use axum::middleware::{self, Next};
    use axum::response::Response;
    use axum::routing::get;
    use tokio::io::AsyncWriteExt;
    use tokio::net::{TcpListener, TcpStream};
    use tower::ServiceExt;

    use super::*;

    async fn send(router: &Router, path: &str) -> Response {
        let request = Request::builder().uri(path).body(Body::empty()).unwrap();
        router.clone().oneshot(request).await.unwrap()
    }

    async fn status_of(router: &Router, path: &str) -> StatusCode {
        send(router, path).await.status()
    }

    async fn mark(request: Request, next: Next) -> Response {
        let mut response = next.run(request).await;
        response
            .headers_mut()
            .insert("x-layered", "yes".parse().unwrap());
        response
    }

    #[tokio::test]
    async fn the_probes_are_added_next_to_the_routes_of_the_service() {
        let router = Router::new().route("/work", get(|| async { "done" }));

        let router = instrument("notifier", router, Readiness::always());

        assert_eq!(status_of(&router, "/work").await, StatusCode::OK);
        assert_eq!(status_of(&router, HEALTH_PATH).await, StatusCode::OK);
        assert_eq!(status_of(&router, READY_PATH).await, StatusCode::OK);
        assert_eq!(status_of(&router, "/other").await, StatusCode::NOT_FOUND);
    }

    /// A service with one parameterised route and one slow route.
    fn service() -> Router {
        let router = Router::new()
            .route(
                "/items/{id}",
                get(|| async { "item" }).post(|| async { "made" }),
            )
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    StatusCode::BAD_GATEWAY
                }),
            );
        instrument("tasks", router, Readiness::always())
    }

    async fn metrics_of(router: &Router) -> String {
        let response = send(router, METRICS_PATH).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "text/plain; version=0.0.4; charset=utf-8"
        );
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn requests_are_counted_under_the_route_template_not_the_path() {
        let router = service();

        for path in ["/items/1", "/items/2", "/items/3?verbose=true"] {
            assert_eq!(status_of(&router, path).await, StatusCode::OK);
        }

        let text = metrics_of(&router).await;
        assert!(
            text.contains(
                "http_server_requests_total{method=\"GET\",route=\"/items/{id}\",status=\"200\"} 3\n"
            ),
            "{text}"
        );
        assert!(!text.contains("/items/1"), "{text}");
    }

    #[tokio::test]
    async fn requests_that_match_no_route_share_one_label() {
        let router = service();

        for path in ["/nowhere", "/items", "/items/1/2", "/.env"] {
            assert_eq!(status_of(&router, path).await, StatusCode::NOT_FOUND);
        }

        let text = metrics_of(&router).await;
        assert!(
            text.contains(
                "http_server_requests_total{method=\"GET\",route=\"unmatched\",status=\"404\"} 4\n"
            ),
            "{text}"
        );
        assert_eq!(text.matches("http_server_requests_total{").count(), 1);
    }

    #[tokio::test]
    async fn the_method_and_the_status_are_labels() {
        let router = service();
        for method in ["POST", "DELETE", "PURGE"] {
            let request = Request::builder()
                .method(method)
                .uri("/items/7")
                .body(Body::empty())
                .unwrap();
            router.clone().oneshot(request).await.unwrap();
        }

        let text = metrics_of(&router).await;

        for labels in [
            r#"method="POST",route="/items/{id}",status="200""#,
            r#"method="DELETE",route="/items/{id}",status="405""#,
            r#"method="OTHER",route="/items/{id}",status="405""#,
        ] {
            assert!(
                text.contains(&format!("http_server_requests_total{{{labels}}} 1\n")),
                "{labels}: {text}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_duration_of_a_request_is_observed_in_seconds() {
        let router = service();

        assert_eq!(status_of(&router, "/slow").await, StatusCode::BAD_GATEWAY);

        let text = metrics_of(&router).await;
        let labels = r#"method="GET",route="/slow",status="502""#;
        let name = "http_server_request_duration_seconds";
        assert!(
            text.contains(&format!("{name}_bucket{{{labels},le=\"0.25\"}} 0\n")),
            "{text}"
        );
        assert!(
            text.contains(&format!("{name}_bucket{{{labels},le=\"0.5\"}} 1\n")),
            "{text}"
        );
        assert!(
            text.contains(&format!("{name}_sum{{{labels}}} 0.3\n")),
            "{text}"
        );
    }

    #[tokio::test]
    async fn probes_and_scrapes_are_not_counted() {
        let router = service();

        for _ in 0..5 {
            for path in [HEALTH_PATH, READY_PATH, METRICS_PATH] {
                assert_eq!(status_of(&router, path).await, StatusCode::OK);
            }
        }

        let text = metrics_of(&router).await;
        assert!(!text.contains("http_server_requests_total{"), "{text}");
        assert!(!text.contains("_bucket{"), "{text}");
    }

    #[tokio::test]
    async fn a_request_abandoned_by_its_client_is_counted_as_499() {
        let router = Router::new().route(
            "/slow",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(60)).await;
                "late"
            }),
        );
        let router = instrument("tasks", router, Readiness::always());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let served = router.clone();
        tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });

        // The client sends its request, waits a little and hangs up.
        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(b"GET /slow HTTP/1.1\r\nhost: tasks\r\n\r\n")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(client);

        let expected =
            "http_server_requests_total{method=\"GET\",route=\"/slow\",status=\"499\"} 1\n";
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let text = metrics_of(&router).await;
            if text.contains(expected) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the request was never recorded: {text}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn the_layers_of_the_service_keep_covering_its_routes_and_its_fallback() {
        let router = Router::new()
            .route("/work", get(|| async { "done" }))
            .layer(middleware::from_fn(mark));

        let router = instrument("notifier", router, Readiness::always());

        for (path, layered) in [
            ("/work", true),
            ("/other", true),
            (HEALTH_PATH, false),
            (READY_PATH, false),
            (METRICS_PATH, false),
        ] {
            let response = send(&router, path).await;
            assert_eq!(
                response.headers().contains_key("x-layered"),
                layered,
                "{path}"
            );
        }
    }
}
