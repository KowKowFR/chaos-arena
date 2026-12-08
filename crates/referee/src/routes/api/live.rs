//! `GET /api/live`: the events of the game as Server-Sent Events.
//!
//! The contract is the one the web client wrote down in
//! `web/src/live/contract.ts`:
//!
//! - `200`, `Content-Type: text/event-stream`, sent at once: the response
//!   starts with a comment, before there is any event to send.
//! - One message per event, `id: <seq>` and `data: <the event as JSON>`, in
//!   `seq` order without a duplicate or a hole ([`LiveStream`]).
//! - `?after=<seq>` and `Last-Event-ID: <seq>` resume after that event; the
//!   larger wins. Without either, the round being played from its
//!   `round.opened`. A position ahead of the newest event counts as none.
//! - `event: ping` every 15 s.
//!
//! What the contract leaves open:
//!
//! - An `after` that is not a sequence number is a `400`: it can only be a
//!   bug of the caller. A `Last-Event-ID` that is not one is ignored, as
//!   browsers send it on their own.
//! - When the table cannot be read to find where to start, or when the
//!   referee is shutting down, the answer is a `503` and no stream: the
//!   client retries with its backoff, which an empty `200` would reset.
//! - Once a stream is open, a failure to read the table ends the response.
//!
//! # Secrecy
//!
//! The stream shows Red's attack in clear and is for spectators; Red's
//! reasoning only reaches it once its round is over ([`crate::bus`]). This
//! route is under `/api`, which nothing here authenticates: what keeps the
//! agents out is that they only hold the client of `/agents`, and the
//! network policy of the cluster. Never mount it under `/agents`, and never
//! let an agent key open it.

use std::convert::Infallible;

use axum::body::Body;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::header::{HeaderName, CACHE_CONTROL, CONTENT_TYPE};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures::stream::{self, StreamExt};
use serde::Deserialize;

use crate::bus::{LiveStream, OPEN_FRAME};
use crate::error::ApiError;
use crate::state::AppState;

/// Tells nginx-like proxies not to hold the response back.
const X_ACCEL_BUFFERING: HeaderName = HeaderName::from_static("x-accel-buffering");

/// What a browser sends when it reconnects by itself: the `id` of the last
/// message it received.
const LAST_EVENT_ID: HeaderName = HeaderName::from_static("last-event-id");

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/live", get(live))
}

#[derive(Debug, Deserialize)]
struct LiveQuery {
    /// The last `seq` the client has applied.
    after: Option<String>,
}

async fn live(
    State(state): State<AppState>,
    query: Result<Query<LiveQuery>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let Query(query) =
        query.map_err(|_| ApiError::BadRequest("the query string cannot be read".to_owned()))?;
    let last_event_id = headers
        .get(LAST_EVENT_ID)
        .and_then(|value| value.to_str().ok());
    let last_seq = client_position(query.after.as_deref(), last_event_id)?;

    let stream = state
        .events
        .open_stream(last_seq)
        .await
        .map_err(ApiError::unavailable)?;
    Ok(event_stream(stream))
}

/// The last `seq` the client says it has: the larger of `after` and
/// `Last-Event-ID`, `None` when it gives neither.
///
/// A browser that retries by itself repeats the URL of its first connection
/// and adds the header, so the header is the newer of the two; a client that
/// builds its own URL sends only `after`.
fn client_position(
    after: Option<&str>,
    last_event_id: Option<&str>,
) -> Result<Option<u64>, ApiError> {
    let after = after
        .map(|value| {
            value.parse::<u64>().map_err(|_| {
                ApiError::BadRequest(
                    "`after` must be the sequence number of an event, a non-negative integer"
                        .to_owned(),
                )
            })
        })
        .transpose()?;
    let last_event_id = last_event_id.and_then(|value| value.trim().parse::<u64>().ok());
    Ok(after.max(last_event_id))
}

/// The response whose body is `live`, for as long as it lasts.
fn event_stream(live: LiveStream) -> Response {
    let opening = stream::once(async { OPEN_FRAME.to_owned() });
    let events = stream::unfold(live, |mut live| async move {
        live.next_chunk().await.map(|chunk| (chunk, live))
    });
    let body = Body::from_stream(opening.chain(events).map(Ok::<_, Infallible>));

    (
        [
            (CONTENT_TYPE, "text/event-stream"),
            // `no-transform`: a proxy must not compress the stream, which
            // would hold events back until its buffer is full.
            (CACHE_CONTROL, "no-cache, no-transform"),
            (X_ACCEL_BUFFERING, "no"),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::body::BodyDataStream;
    use axum::http::{Method, Request, StatusCode};
    use common::{Event, Phase, Side};
    use serde_json::json;
    use tokio::time::timeout;
    use tower::ServiceExt;

    use super::*;
    use crate::bus::testing::{at, opened, phase, round_id};
    use crate::bus::{EventBus, MemoryEventStore, Settings, PING_FRAME};
    use crate::test_support::{read_json, request, state_with};

    const DEADLINE: Duration = Duration::from_secs(5);

    fn bus() -> (EventBus, std::sync::Arc<MemoryEventStore>) {
        EventBus::in_memory_with(Settings {
            replay_page: 2,
            ..Settings::default()
        })
    }

    async fn get_live(events: &EventBus, uri: &str, last_event_id: Option<&str>) -> Response {
        let mut request = Request::builder().method(Method::GET).uri(uri);
        if let Some(id) = last_event_id {
            request = request.header("Last-Event-ID", id);
        }
        crate::app(state_with(events.clone()))
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    /// The events of the next chunks of `body`, until `count` were read.
    async fn read_events(body: &mut BodyDataStream, count: usize) -> Vec<Event> {
        let mut events = Vec::new();
        while events.len() < count {
            let chunk = timeout(DEADLINE, body.next())
                .await
                .expect("the stream sent nothing")
                .expect("the stream ended")
                .unwrap();
            let chunk = std::str::from_utf8(&chunk).unwrap();
            for message in chunk.split_terminator("\n\n") {
                let Some((id, data)) = message.split_once('\n') else {
                    assert_eq!(message, OPEN_FRAME.trim_end());
                    continue;
                };
                let event: Event = serde_json::from_str(data.strip_prefix("data: ").unwrap())
                    .unwrap_or_else(|error| panic!("{error}: {message}"));
                assert_eq!(id, format!("id: {}", event.seq));
                events.push(event);
            }
        }
        events
    }

    fn seqs(events: &[Event]) -> Vec<u64> {
        events.iter().map(|event| event.seq).collect()
    }

    async fn publish(events: &EventBus, count: u32) -> Vec<Event> {
        let mut published = Vec::new();
        for _ in 0..count {
            let payload = phase(Phase::Attack);
            let event = events
                .publish(round_id(1), at("2026-12-07T14:45:08Z"), payload)
                .await
                .unwrap();
            published.push(event);
        }
        published
    }

    #[test]
    fn the_position_is_the_larger_of_after_and_last_event_id() {
        let position = |after, last_event_id| client_position(after, last_event_id).unwrap();

        assert_eq!(position(None, None), None);
        assert_eq!(position(Some("0"), None), Some(0));
        assert_eq!(position(Some("42"), None), Some(42));
        assert_eq!(position(None, Some("42")), Some(42));
        assert_eq!(position(Some("7"), Some("42")), Some(42));
        assert_eq!(position(Some("42"), Some("7")), Some(42));
        assert_eq!(position(Some("18446744073709551615"), None), Some(u64::MAX));
    }

    #[test]
    fn a_last_event_id_that_is_not_a_number_is_ignored() {
        for id in ["", "abc", "-1", "1.5"] {
            assert_eq!(client_position(None, Some(id)).unwrap(), None, "{id:?}");
            assert_eq!(client_position(Some("3"), Some(id)).unwrap(), Some(3));
        }
        assert_eq!(client_position(None, Some(" 12 ")).unwrap(), Some(12));
    }

    #[test]
    fn an_after_that_is_not_a_number_is_refused() {
        for after in ["", "abc", "-1", "1.5", " 3", "18446744073709551616"] {
            let error = client_position(Some(after), Some("5")).unwrap_err();

            assert!(matches!(error, ApiError::BadRequest(_)), "{after:?}");
        }
    }

    #[tokio::test]
    async fn answers_with_an_event_stream_before_there_is_any_event() {
        let (events, _store) = bus();

        let response = timeout(DEADLINE, get_live(&events, "/api/live", None))
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers();
        assert_eq!(headers["content-type"], "text/event-stream");
        assert_eq!(headers["cache-control"], "no-cache, no-transform");
        assert_eq!(headers["x-accel-buffering"], "no");
        assert!(!headers.contains_key("content-encoding"));
        assert!(!headers.contains_key("content-length"));
        // The first bytes do not wait for an event either.
        let mut body = response.into_body().into_data_stream();
        let first = timeout(DEADLINE, body.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(first, OPEN_FRAME);
        let idle = timeout(Duration::from_millis(50), body.next()).await;
        assert!(idle.is_err(), "{idle:?}");
    }

    #[tokio::test]
    async fn replays_what_follows_the_cursor_then_sends_the_live_events() {
        let (events, _store) = bus();
        let published = publish(&events, 5).await;

        let response = get_live(&events, "/api/live?after=2", None).await;
        let mut body = response.into_body().into_data_stream();

        assert_eq!(read_events(&mut body, 3).await, published[2..]);
        let live = publish(&events, 2).await;
        assert_eq!(read_events(&mut body, 2).await, live);
    }

    #[tokio::test]
    async fn last_event_id_resumes_too_and_the_larger_position_wins() {
        let (events, _store) = bus();
        publish(&events, 6).await;

        for (uri, last_event_id, first) in [
            ("/api/live", Some("4"), 5),
            ("/api/live?after=1", Some("4"), 5),
            ("/api/live?after=4", Some("1"), 5),
            ("/api/live?after=0", None, 1),
            ("/api/live?after=5", Some("soon"), 6),
        ] {
            let response = get_live(&events, uri, last_event_id).await;
            let mut body = response.into_body().into_data_stream();

            let replayed = read_events(&mut body, 1).await;
            assert_eq!(replayed[0].seq, first, "{uri} {last_event_id:?}");
        }
    }

    #[tokio::test]
    async fn without_a_position_replays_the_round_being_played_from_its_opening() {
        let (events, _store) = bus();
        let instant = at("2026-12-07T14:45:08Z");
        for round in [1, 2] {
            events
                .publish(round_id(round), instant, opened(round))
                .await
                .unwrap();
            events
                .text(round_id(round), Side::Blue, "thinking")
                .await
                .unwrap();
            events
                .publish(round_id(round), instant, phase(Phase::Attack))
                .await
                .unwrap();
        }

        for uri in ["/api/live", "/api/live?after=7", "/api/live?after=1000"] {
            let response = get_live(&events, uri, None).await;
            let mut body = response.into_body().into_data_stream();

            let replayed = read_events(&mut body, 3).await;
            assert_eq!(seqs(&replayed), [4, 5, 6], "{uri}");
            assert_eq!(replayed[0].payload, opened(2), "{uri}");
            assert!(replayed.iter().all(|event| event.round_id == round_id(2)));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn sends_a_heartbeat_when_nothing_happens() {
        let (events, _store) = bus();
        let response = get_live(&events, "/api/live", None).await;
        let mut body = response.into_body().into_data_stream();
        assert_eq!(body.next().await.unwrap().unwrap(), OPEN_FRAME);
        let opened = tokio::time::Instant::now();

        let heartbeat = body.next().await.unwrap().unwrap();

        assert_eq!(heartbeat, PING_FRAME);
        assert_eq!(opened.elapsed(), Duration::from_secs(15));
    }

    #[tokio::test]
    async fn the_response_ends_when_the_streams_are_closed() {
        let (events, _store) = bus();
        let response = get_live(&events, "/api/live", None).await;
        let mut body = response.into_body().into_data_stream();
        assert_eq!(body.next().await.unwrap().unwrap(), OPEN_FRAME);

        events.close_streams();

        let end = timeout(DEADLINE, body.next()).await.unwrap();
        assert!(end.is_none(), "{end:?}");
    }

    #[tokio::test]
    async fn an_after_that_is_not_a_sequence_number_is_a_400() {
        let (events, _store) = bus();

        for uri in [
            "/api/live?after=abc",
            "/api/live?after=-1",
            "/api/live?after=",
        ] {
            let (status, body) = read_json(get_live(&events, uri, None).await).await;

            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
            assert_eq!(
                body,
                json!({
                    "error": {
                        "code": "bad_request",
                        "message": "`after` must be the sequence number of an event, \
                                    a non-negative integer"
                    }
                }),
                "{uri}"
            );
        }
    }

    #[tokio::test]
    async fn answers_503_instead_of_a_stream_when_the_events_cannot_be_read() {
        let (events, store) = bus();
        store.set_available(false);

        for uri in ["/api/live", "/api/live?after=3"] {
            let (status, body) = read_json(get_live(&events, uri, None).await).await;

            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{uri}");
            assert_eq!(
                body,
                json!({ "error": { "code": "unavailable", "message": "service unavailable" } })
            );
        }
    }

    #[tokio::test]
    async fn answers_503_once_the_streams_are_closed() {
        let (events, _store) = bus();
        events.close_streams();

        let (status, _) = read_json(get_live(&events, "/api/live", None).await).await;

        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn only_get_is_accepted() {
        let (events, _store) = bus();
        let app = crate::app(state_with(events));

        let (status, _) = request(app, Method::POST, "/api/live").await;

        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn the_stream_is_not_served_to_the_agents_routes() {
        let (events, _store) = bus();

        for uri in ["/agents/live", "/live", "/api/live/blue"] {
            let (status, _) = read_json(get_live(&events, uri, None).await).await;

            assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        }
    }
}
