//! Target app: what the `gateway`, `tasks` and `notifier` services share to
//! be observable. `docs/observability.md` is the contract seen from outside.
//!
//! - [`probes`]: `GET /healthz` and `GET /readyz`.
//!
//! A service builds its router, then hands it to [`instrument`].

pub mod probes;

use axum::Router;

pub use probes::{
    parse_readiness_timeout, CheckError, Readiness, ReadinessCheck, ReadinessReport,
    DEFAULT_READINESS_TIMEOUT, HEALTH_PATH, READINESS_CACHE, READINESS_TIMEOUT_VAR, READY_PATH,
};

/// Makes the router of `service` observable: adds the probes next to its
/// routes.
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
    probes::add_routes(router, service, readiness)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use axum::middleware::{self, Next};
    use axum::response::Response;
    use axum::routing::get;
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
