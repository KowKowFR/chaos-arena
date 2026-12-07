//! Target app: receives task events and simulates notifications.
//!
//! The service exposes a single endpoint, `POST /events`. It validates the
//! event, pretends to send a notification by waiting for a configurable delay,
//! then answers `202 Accepted` with an empty body. The delay is awaited inside
//! the request on purpose: latency and failures injected on this service must
//! be visible to its caller.
//!
//! `GET /healthz` and `GET /readyz` both answer `200` as long as the service
//! serves HTTP: it has no dependency. `GET /metrics` exposes the count and
//! the duration of the requests in the Prometheus text format, by method,
//! route template and status; the simulated delay is part of the duration.

use std::env::VarError;
use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::rejection::JsonRejection;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use observability::Readiness;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Name of the service in its probes.
pub const SERVICE: &str = "notifier";

/// Environment variable holding the address the server listens on.
pub const LISTEN_ADDR_VAR: &str = "LISTEN_ADDR";
/// Environment variable holding the simulated notification delay, in milliseconds.
pub const NOTIFY_DELAY_MS_VAR: &str = "NOTIFY_DELAY_MS";
/// Simulated notification delay used when `NOTIFY_DELAY_MS` is not set.
pub const DEFAULT_NOTIFY_DELAY: Duration = Duration::from_millis(50);

/// Name of the event that announces a new task and must carry it.
const TASK_CREATED: &str = "task.created";

/// Runtime configuration, read from environment variables only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Address the HTTP server binds to (`LISTEN_ADDR`, default `0.0.0.0:8080`).
    pub listen_addr: SocketAddr,
    /// How long sending one notification takes (`NOTIFY_DELAY_MS`, default 50 ms).
    pub notify_delay: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen_addr: SocketAddr::from(([0, 0, 0, 0], 8080)),
            notify_delay: DEFAULT_NOTIFY_DELAY,
        }
    }
}

/// A configuration variable that cannot be used.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    /// The variable is set but its value cannot be parsed.
    #[error("invalid {name}={value:?}: {reason}")]
    Invalid {
        name: &'static str,
        value: String,
        reason: String,
    },
    /// The variable is set to something that is not valid Unicode.
    #[error("{name} is not valid Unicode")]
    NotUnicode { name: &'static str },
}

impl Config {
    /// Reads the configuration from the process environment.
    ///
    /// # Errors
    ///
    /// Returns an error when a variable is set to a value that cannot be parsed.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| match std::env::var(name) {
            Ok(value) => Ok(Some(value)),
            Err(VarError::NotPresent) => Ok(None),
            Err(VarError::NotUnicode(_)) => Err(ConfigError::NotUnicode { name }),
        })
    }

    /// Builds the configuration from `lookup`, which returns the value of a
    /// variable or `None` when it is not set. Unset variables keep their default.
    ///
    /// # Errors
    ///
    /// Returns an error when `lookup` fails or a value cannot be parsed.
    pub fn from_lookup(
        lookup: impl Fn(&'static str) -> Result<Option<String>, ConfigError>,
    ) -> Result<Self, ConfigError> {
        let mut config = Self::default();

        if let Some(value) = lookup(LISTEN_ADDR_VAR)? {
            config.listen_addr =
                value
                    .parse()
                    .map_err(|error: std::net::AddrParseError| ConfigError::Invalid {
                        name: LISTEN_ADDR_VAR,
                        value: value.clone(),
                        reason: error.to_string(),
                    })?;
        }

        if let Some(value) = lookup(NOTIFY_DELAY_MS_VAR)? {
            let millis: u64 =
                value
                    .parse()
                    .map_err(|error: std::num::ParseIntError| ConfigError::Invalid {
                        name: NOTIFY_DELAY_MS_VAR,
                        value: value.clone(),
                        reason: error.to_string(),
                    })?;
            config.notify_delay = Duration::from_millis(millis);
        }

        Ok(config)
    }
}

/// Body of `POST /events`. Unknown fields are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Event {
    /// Event name, for example `task.created`.
    pub event: String,
    /// The task the event is about. Required for `task.created`.
    pub task: Option<Task>,
}

/// The part of a task the notifier needs. Unknown fields are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Task {
    pub id: Uuid,
    pub title: String,
}

/// An event that is well-formed JSON but cannot be accepted.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EventError {
    #[error("`event` must not be empty")]
    EmptyEvent,
    #[error("`task` is required for `{event}` events")]
    MissingTask { event: String },
}

impl Event {
    /// Checks the rules that the JSON shape alone does not enforce.
    ///
    /// # Errors
    ///
    /// Returns an error when the event name is blank, or when a
    /// `task.created` event does not carry its task.
    pub fn validate(&self) -> Result<(), EventError> {
        if self.event.trim().is_empty() {
            return Err(EventError::EmptyEvent);
        }
        if self.event == TASK_CREATED && self.task.is_none() {
            return Err(EventError::MissingTask {
                event: self.event.clone(),
            });
        }
        Ok(())
    }
}

/// Simulates sending the notification for `event`: waits for `delay`, then logs it.
pub async fn notify(event: &Event, delay: Duration) {
    tokio::time::sleep(delay).await;
    tracing::info!(
        event = %event.event,
        task_id = event.task.as_ref().map(|task| tracing::field::display(task.id)),
        delay_ms = delay.as_millis(),
        "notification sent"
    );
}

#[derive(Debug, Clone)]
struct AppState {
    notify_delay: Duration,
}

/// Builds the HTTP router of the service: the event route, the probes and
/// the metrics endpoint.
pub fn app(config: &Config) -> Router {
    let router = Router::new()
        .route("/events", post(receive_event))
        .with_state(AppState {
            notify_delay: config.notify_delay,
        });
    observability::instrument(SERVICE, router, Readiness::always())
}

/// A request that is answered with a 4xx status and a JSON error body.
#[derive(Debug, Error)]
enum ApiError {
    /// The body is not the expected JSON document.
    #[error("{}", .0.body_text())]
    Body(#[from] JsonRejection),
    /// The body is well-formed but the event is not acceptable.
    #[error(transparent)]
    Event(#[from] EventError),
}

/// JSON body of every error response: `{"error": "<message>"}`.
#[derive(Debug, Serialize)]
struct ErrorBody {
    error: String,
}

impl ApiError {
    fn status(&self) -> StatusCode {
        match self {
            Self::Body(rejection) => rejection.status(),
            Self::Event(_) => StatusCode::UNPROCESSABLE_ENTITY,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorBody {
            error: self.to_string(),
        };
        (self.status(), Json(body)).into_response()
    }
}

async fn receive_event(
    State(state): State<AppState>,
    payload: Result<Json<Event>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(event) = payload?;
    event.validate()?;
    notify(&event, state.notify_delay).await;
    Ok(StatusCode::ACCEPTED)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASK_ID: &str = "7f0c3c0e-3f0a-4a53-9a55-0d1c6f3b2a10";

    fn lookup_from(
        vars: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&'static str) -> Result<Option<String>, ConfigError> {
        move |name| {
            Ok(vars
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned()))
        }
    }

    fn task_created() -> Event {
        Event {
            event: "task.created".to_owned(),
            task: Some(Task {
                id: TASK_ID.parse().unwrap(),
                title: "Write the report".to_owned(),
            }),
        }
    }

    #[test]
    fn config_defaults_when_nothing_is_set() {
        let config = Config::from_lookup(lookup_from(&[])).unwrap();

        assert_eq!(config, Config::default());
        assert_eq!(config.listen_addr.to_string(), "0.0.0.0:8080");
        assert_eq!(config.notify_delay, Duration::from_millis(50));
    }

    #[test]
    fn config_reads_both_variables() {
        let config = Config::from_lookup(lookup_from(&[
            ("LISTEN_ADDR", "127.0.0.1:9090"),
            ("NOTIFY_DELAY_MS", "250"),
        ]))
        .unwrap();

        assert_eq!(config.listen_addr.to_string(), "127.0.0.1:9090");
        assert_eq!(config.notify_delay, Duration::from_millis(250));
    }

    #[test]
    fn config_accepts_a_zero_delay() {
        let config = Config::from_lookup(lookup_from(&[("NOTIFY_DELAY_MS", "0")])).unwrap();

        assert_eq!(config.notify_delay, Duration::ZERO);
    }

    #[test]
    fn config_rejects_an_invalid_listen_address() {
        let error = Config::from_lookup(lookup_from(&[("LISTEN_ADDR", "localhost")])).unwrap_err();

        assert!(matches!(
            &error,
            ConfigError::Invalid { name: "LISTEN_ADDR", value, .. } if value == "localhost"
        ));
        assert!(error.to_string().starts_with("invalid LISTEN_ADDR="));
    }

    #[test]
    fn config_rejects_an_invalid_delay() {
        for value in ["soon", "-5", "1.5", ""] {
            let lookup = move |name| Ok((name == NOTIFY_DELAY_MS_VAR).then(|| value.to_owned()));
            let error = Config::from_lookup(lookup).unwrap_err();

            assert!(
                matches!(
                    &error,
                    ConfigError::Invalid { name: "NOTIFY_DELAY_MS", value: got, .. } if got == value
                ),
                "unexpected error for {value:?}: {error}"
            );
        }
    }

    #[test]
    fn config_propagates_lookup_errors() {
        let error = Config::from_lookup(|name| Err(ConfigError::NotUnicode { name })).unwrap_err();

        assert_eq!(
            error,
            ConfigError::NotUnicode {
                name: LISTEN_ADDR_VAR
            }
        );
    }

    // Changes the process environment: no other test in this binary reads it.
    #[test]
    fn config_from_env_reads_the_process_environment() {
        std::env::set_var(LISTEN_ADDR_VAR, "127.0.0.1:7070");
        std::env::set_var(NOTIFY_DELAY_MS_VAR, "5");
        let config = Config::from_env().unwrap();
        assert_eq!(config.listen_addr.to_string(), "127.0.0.1:7070");
        assert_eq!(config.notify_delay, Duration::from_millis(5));

        std::env::set_var(NOTIFY_DELAY_MS_VAR, "later");
        assert!(matches!(
            Config::from_env(),
            Err(ConfigError::Invalid {
                name: "NOTIFY_DELAY_MS",
                ..
            })
        ));

        std::env::remove_var(LISTEN_ADDR_VAR);
        std::env::remove_var(NOTIFY_DELAY_MS_VAR);
        assert_eq!(Config::from_env().unwrap(), Config::default());
    }

    #[test]
    fn event_deserializes_the_shared_contract() {
        let body = format!(
            r#"{{"event":"task.created","task":{{"id":"{TASK_ID}","title":"Write the report"}}}}"#
        );

        let event: Event = serde_json::from_str(&body).unwrap();

        assert_eq!(event, task_created());
    }

    #[test]
    fn event_ignores_unknown_fields() {
        let body = format!(
            r#"{{"event":"task.created","sent_at":"2026-01-01T00:00:00Z",
                "task":{{"id":"{TASK_ID}","title":"Write the report","done":false}}}}"#
        );

        let event: Event = serde_json::from_str(&body).unwrap();

        assert_eq!(event, task_created());
    }

    #[test]
    fn event_rejects_a_task_id_that_is_not_a_uuid() {
        let body = r#"{"event":"task.created","task":{"id":"42","title":"Write the report"}}"#;

        assert!(serde_json::from_str::<Event>(body).is_err());
    }

    #[test]
    fn validate_accepts_task_created_with_its_task() {
        assert_eq!(task_created().validate(), Ok(()));
    }

    #[test]
    fn validate_accepts_other_events_without_a_task() {
        let event = Event {
            event: "task.deleted".to_owned(),
            task: None,
        };

        assert_eq!(event.validate(), Ok(()));
    }

    #[test]
    fn validate_rejects_a_blank_event_name() {
        for name in ["", "   "] {
            let event = Event {
                event: name.to_owned(),
                ..task_created()
            };

            assert_eq!(event.validate(), Err(EventError::EmptyEvent));
        }
    }

    #[test]
    fn validate_rejects_task_created_without_a_task() {
        let event = Event {
            task: None,
            ..task_created()
        };

        assert_eq!(
            event.validate(),
            Err(EventError::MissingTask {
                event: "task.created".to_owned()
            })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn notify_waits_for_the_delay() {
        let delay = Duration::from_millis(300);
        let started = tokio::time::Instant::now();

        notify(&task_created(), delay).await;

        assert_eq!(started.elapsed(), delay);
    }

    #[tokio::test(start_paused = true)]
    async fn notify_returns_at_once_without_a_delay() {
        let started = tokio::time::Instant::now();

        notify(&task_created(), Duration::ZERO).await;

        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    #[test]
    fn event_errors_map_to_unprocessable_entity() {
        let response = ApiError::from(EventError::EmptyEvent).into_response();

        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
}
