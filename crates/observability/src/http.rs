//! Middleware that observes every request of the routes of a service.

use std::time::Duration;

use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::Response;
use tokio::time::Instant;

use crate::metrics::{method_label, Metrics, CLIENT_CLOSED_REQUEST, UNMATCHED_ROUTE};

/// Records the request in the metrics of the service, whatever its outcome.
pub(crate) async fn track(
    State(metrics): State<Metrics>,
    request: Request,
    next: Next,
) -> Response {
    let in_flight = InFlight::start(metrics, &request);
    let response = next.run(request).await;
    in_flight.finish(response.status().as_u16());
    response
}

/// A request being handled. It is recorded exactly once: by
/// [`InFlight::finish`] when a response was produced, on drop otherwise.
///
/// The server drops the handler when the client closes the connection before
/// the response is ready. Without the drop path such a request would vanish
/// from the metrics, and those are the slowest ones: a caller that gave up
/// after its own timeout.
struct InFlight {
    metrics: Metrics,
    method: &'static str,
    route: String,
    started: Instant,
    recorded: bool,
}

impl InFlight {
    fn start(metrics: Metrics, request: &Request) -> Self {
        let route = request
            .extensions()
            .get::<MatchedPath>()
            .map_or(UNMATCHED_ROUTE, MatchedPath::as_str)
            .to_owned();
        Self {
            metrics,
            method: method_label(request.method()),
            route,
            started: Instant::now(),
            recorded: false,
        }
    }

    fn finish(mut self, status: u16) {
        self.record(status, self.started.elapsed());
    }

    fn record(&mut self, status: u16, duration: Duration) {
        self.recorded = true;
        self.metrics
            .record_request(self.method, &self.route, status, duration);
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        if self.recorded {
            return;
        }
        // A panicking handler produces no response either: that is a server
        // error, not a client that left.
        let status = if std::thread::panicking() {
            500
        } else {
            CLIENT_CLOSED_REQUEST
        };
        self.record(status, self.started.elapsed());
    }
}
