//! Client side of the `notifier` service.
//!
//! The service is an external system: handlers only see the [`Notifier`] trait,
//! so tests replace the HTTP client with a fake.
//!
//! The HTTP client forwards the id of the request being handled in the
//! `x-request-id` header, so the notifier logs the same id as the gateway
//! and this service.

use std::time::Duration;

use async_trait::async_trait;
use observability::{request_id, REQUEST_ID_HEADER};
use serde::Serialize;
use uuid::Uuid;

use crate::Task;

/// Name of the event sent when a task is created.
pub const TASK_CREATED_EVENT: &str = "task.created";

/// Why the notifier could not be told about an event.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotifyError {
    /// No complete answer arrived within the configured timeout.
    #[error("the notifier did not answer in time")]
    Timeout,
    /// The notifier answered with something other than a success status.
    #[error("the notifier answered with status {0}")]
    Status(u16),
    /// The request could not be sent or the answer could not be read.
    #[error("the notifier is unreachable: {0}")]
    Unreachable(String),
}

/// Why the HTTP client of the notifier could not be built.
#[derive(Debug, thiserror::Error)]
pub enum NotifierSetupError {
    /// The base URL is not an absolute `http` or `https` URL.
    #[error("invalid notifier URL {url:?}: {reason}")]
    InvalidUrl {
        /// The rejected value.
        url: String,
        /// What is wrong with it.
        reason: String,
    },
    /// The underlying HTTP client could not be created.
    #[error("cannot build the HTTP client: {0}")]
    Client(#[from] reqwest::Error),
}

/// Something that wants to know about task events.
#[async_trait]
pub trait Notifier: Send + Sync {
    /// Reports that `task` was created.
    async fn task_created(&self, task: &Task) -> Result<(), NotifyError>;
}

/// Body of `POST /events`.
#[derive(Debug, Serialize)]
struct Event<'a> {
    event: &'static str,
    task: EventTask<'a>,
}

#[derive(Debug, Serialize)]
struct EventTask<'a> {
    id: Uuid,
    title: &'a str,
}

/// [`Notifier`] that calls the `notifier` service over HTTP.
///
/// It sends `POST {base_url}/events` with the body
/// `{"event": "task.created", "task": {"id": "<uuid>", "title": "<title>"}}`
/// and expects a success status (the service answers `202 Accepted`). The
/// call carries the `x-request-id` of the request being handled, if any.
#[derive(Debug, Clone)]
pub struct HttpNotifier {
    client: reqwest::Client,
    events_url: reqwest::Url,
}

impl HttpNotifier {
    /// Builds a client for the notifier at `base_url`.
    ///
    /// `timeout` bounds the whole call, from connecting to reading the answer.
    pub fn new(base_url: &str, timeout: Duration) -> Result<Self, NotifierSetupError> {
        let events_url = events_url(base_url)?;
        let client = reqwest::Client::builder()
            .timeout(timeout)
            // The notifier is a neighbour service: never route the call through a proxy.
            .no_proxy()
            .build()?;
        Ok(Self { client, events_url })
    }
}

/// Appends `/events` to the base URL of the notifier.
fn events_url(base_url: &str) -> Result<reqwest::Url, NotifierSetupError> {
    let invalid = |reason: String| NotifierSetupError::InvalidUrl {
        url: base_url.to_owned(),
        reason,
    };

    let url = format!("{}/events", base_url.trim_end_matches('/'));
    let url = reqwest::Url::parse(&url).map_err(|error| invalid(error.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("the scheme must be http or https".to_owned()));
    }
    Ok(url)
}

#[async_trait]
impl Notifier for HttpNotifier {
    async fn task_created(&self, task: &Task) -> Result<(), NotifyError> {
        let event = Event {
            event: TASK_CREATED_EVENT,
            task: EventTask {
                id: task.id,
                title: &task.title,
            },
        };

        let mut request = self.client.post(self.events_url.clone()).json(&event);
        if let Some(id) = request_id::current() {
            request = request.header(REQUEST_ID_HEADER, id.header_value());
        }

        let response = request.send().await.map_err(|error| {
            if error.is_timeout() {
                NotifyError::Timeout
            } else {
                NotifyError::Unreachable(error.to_string())
            }
        })?;

        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(NotifyError::Status(status.as_u16()))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};

    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::routing::post;
    use axum::{Json, Router};
    use observability::RequestId;
    use serde_json::{json, Value};
    use tokio::net::TcpListener;

    use super::*;

    const TASK_ID: &str = "7b0e7f0e-9a4f-4c58-8f0e-2f6f0c6f1a11";

    fn task() -> Task {
        Task {
            id: TASK_ID.parse().unwrap(),
            title: "Water the plants".to_owned(),
            description: Some("Not part of the event".to_owned()),
            created_at: "2026-01-01T00:00:00.000000Z".to_owned(),
        }
    }

    /// Serves `router` on a free local port and returns its base URL.
    async fn serve(router: Router) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr: SocketAddr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{addr}")
    }

    /// A notifier stub that answers `/events` with `status` after `delay`
    /// and records the bodies it received.
    async fn stub(status: StatusCode, delay: Duration) -> (String, Arc<Mutex<Vec<Value>>>) {
        let received = Arc::new(Mutex::new(Vec::new()));
        let recorder = Arc::clone(&received);
        let router = Router::new().route(
            "/events",
            post(move |Json(body): Json<Value>| async move {
                recorder.lock().unwrap().push(body);
                tokio::time::sleep(delay).await;
                status
            }),
        );
        (serve(router).await, received)
    }

    #[tokio::test]
    async fn sends_the_task_created_event() {
        let (url, received) = stub(StatusCode::ACCEPTED, Duration::ZERO).await;
        let notifier = HttpNotifier::new(&url, Duration::from_secs(5)).unwrap();

        notifier.task_created(&task()).await.unwrap();

        assert_eq!(
            *received.lock().unwrap(),
            vec![json!({
                "event": "task.created",
                "task": { "id": TASK_ID, "title": "Water the plants" }
            })]
        );
    }

    /// A notifier stub that records the request id of every call.
    async fn id_recorder() -> (String, Arc<Mutex<Vec<Option<String>>>>) {
        let received = Arc::new(Mutex::new(Vec::new()));
        let recorder = Arc::clone(&received);
        let router = Router::new().route(
            "/events",
            post(move |headers: HeaderMap| async move {
                let id = headers
                    .get(REQUEST_ID_HEADER)
                    .map(|value| value.to_str().unwrap().to_owned());
                recorder.lock().unwrap().push(id);
                StatusCode::ACCEPTED
            }),
        );
        (serve(router).await, received)
    }

    #[tokio::test]
    async fn forwards_the_id_of_the_request_being_handled() {
        let (url, received) = id_recorder().await;
        let notifier = HttpNotifier::new(&url, Duration::from_secs(5)).unwrap();
        let id = RequestId::parse(&HeaderValue::from_static("abc-123")).unwrap();

        request_id::scope(id, notifier.task_created(&task()))
            .await
            .unwrap();

        assert_eq!(*received.lock().unwrap(), [Some("abc-123".to_owned())]);
    }

    #[tokio::test]
    async fn sends_no_request_id_outside_a_request() {
        let (url, received) = id_recorder().await;
        let notifier = HttpNotifier::new(&url, Duration::from_secs(5)).unwrap();

        notifier.task_created(&task()).await.unwrap();

        assert_eq!(*received.lock().unwrap(), [None]);
    }

    #[tokio::test]
    async fn accepts_a_base_url_with_a_trailing_slash() {
        let (url, received) = stub(StatusCode::ACCEPTED, Duration::ZERO).await;
        let notifier = HttpNotifier::new(&format!("{url}/"), Duration::from_secs(5)).unwrap();

        notifier.task_created(&task()).await.unwrap();

        assert_eq!(received.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn reports_an_error_status() {
        let (url, _) = stub(StatusCode::INTERNAL_SERVER_ERROR, Duration::ZERO).await;
        let notifier = HttpNotifier::new(&url, Duration::from_secs(5)).unwrap();

        let error = notifier.task_created(&task()).await.unwrap_err();

        assert_eq!(error, NotifyError::Status(500));
    }

    #[tokio::test]
    async fn reports_a_timeout_when_the_notifier_is_slow() {
        let (url, _) = stub(StatusCode::ACCEPTED, Duration::from_secs(30)).await;
        let notifier = HttpNotifier::new(&url, Duration::from_millis(100)).unwrap();

        let error = notifier.task_created(&task()).await.unwrap_err();

        assert_eq!(error, NotifyError::Timeout);
    }

    #[tokio::test]
    async fn reports_an_unreachable_notifier() {
        // Bind a port, then free it: nothing listens there any more.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let notifier =
            HttpNotifier::new(&format!("http://{addr}"), Duration::from_secs(5)).unwrap();

        let error = notifier.task_created(&task()).await.unwrap_err();

        assert!(matches!(error, NotifyError::Unreachable(_)), "{error:?}");
    }

    #[test]
    fn builds_the_events_url() {
        let url = |base| events_url(base).unwrap().to_string();

        assert_eq!(url("http://notifier:8080"), "http://notifier:8080/events");
        assert_eq!(url("http://notifier:8080/"), "http://notifier:8080/events");
        assert_eq!(url("http://notifier/base"), "http://notifier/base/events");
    }

    #[test]
    fn rejects_an_invalid_base_url() {
        for base in ["", "notifier:8080", "not a url", "ftp://notifier"] {
            let error = HttpNotifier::new(base, Duration::from_secs(1)).unwrap_err();
            assert!(
                matches!(error, NotifierSetupError::InvalidUrl { .. }),
                "{base:?}: {error:?}"
            );
        }
    }
}
