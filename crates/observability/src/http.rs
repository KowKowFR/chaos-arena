//! Middleware that observes every request of the routes of a service.

use std::time::Duration;

use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::Response;
use tokio::time::Instant;
use tracing::{Instrument, Span};

use crate::metrics::{method_label, Metrics, CLIENT_CLOSED_REQUEST, UNMATCHED_ROUTE};
use crate::request_id::{self, RequestId, REQUEST_ID_HEADER};

/// Follows one request from its arrival to its response:
///
/// - gives it a request id (the one it came with when usable, a new one
///   otherwise), sets it on the request, so a proxy forwards it, and on the
///   response, whoever produced it;
/// - runs the rest of the stack inside a span that carries the request id,
///   the method and the route, so every log line written meanwhile has them;
/// - counts and times the request, and writes the line that closes it.
pub(crate) async fn track(
    State(metrics): State<Metrics>,
    mut request: Request,
    next: Next,
) -> Response {
    let id = RequestId::from_headers(request.headers());
    request
        .headers_mut()
        .insert(REQUEST_ID_HEADER, id.header_value());

    let method = method_label(request.method());
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or(UNMATCHED_ROUTE, MatchedPath::as_str)
        .to_owned();
    // An error-level span is never filtered out, whatever `LOG_LEVEL` is:
    // the lines of the request keep their fields.
    let span = tracing::error_span!("request", request_id = %id, method, route = %route);
    let in_flight = InFlight {
        metrics,
        method,
        route,
        span: span.clone(),
        started: Instant::now(),
        recorded: false,
    };

    let mut response = request_id::scope(id.clone(), next.run(request))
        .instrument(span)
        .await;
    in_flight.finish(response.status().as_u16());
    response
        .headers_mut()
        .insert(REQUEST_ID_HEADER, id.header_value());
    response
}

/// A request being handled. It is recorded exactly once: by
/// [`InFlight::finish`] when a response was produced, on drop otherwise.
///
/// The server drops the handler when the client closes the connection before
/// the response is ready. Without the drop path such a request would vanish
/// from the metrics and from the logs, and those are the slowest ones: a
/// caller that gave up after its own timeout.
struct InFlight {
    metrics: Metrics,
    method: &'static str,
    route: String,
    span: Span,
    started: Instant,
    recorded: bool,
}

impl InFlight {
    fn finish(mut self, status: u16) {
        let duration = self.record(status);
        let duration_ms = milliseconds(duration);
        let _entered = self.span.enter();
        if status >= 500 {
            tracing::warn!(status, duration_ms, "request completed");
        } else {
            tracing::info!(status, duration_ms, "request completed");
        }
    }

    fn record(&mut self, status: u16) -> Duration {
        let duration = self.started.elapsed();
        self.recorded = true;
        self.metrics
            .record_request(self.method, &self.route, status, duration);
        duration
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        if self.recorded {
            return;
        }
        // A panicking handler produces no response either: that is a server
        // error, not a client that left.
        let panicking = std::thread::panicking();
        let status = if panicking {
            500
        } else {
            CLIENT_CLOSED_REQUEST
        };
        let duration_ms = milliseconds(self.record(status));
        let _entered = self.span.enter();
        if panicking {
            tracing::error!(status, duration_ms, "request aborted by a panic");
        } else {
            tracing::warn!(
                status,
                duration_ms,
                "request abandoned: the client closed the connection"
            );
        }
    }
}

/// A duration in milliseconds, rounded to the microsecond.
fn milliseconds(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 1_000_000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_logged_in_milliseconds() {
        assert_eq!(milliseconds(Duration::ZERO), 0.0);
        assert_eq!(milliseconds(Duration::from_micros(3_210)), 3.21);
        assert_eq!(milliseconds(Duration::from_nanos(1_234_567)), 1.235);
        assert_eq!(milliseconds(Duration::from_secs(2)), 2000.0);
    }
}
