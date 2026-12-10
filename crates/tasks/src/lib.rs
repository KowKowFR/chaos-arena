//! Target app: tasks REST API backed by PostgreSQL.
//!
//! # Routes
//!
//! | Route                    | Success          | Errors                    |
//! |--------------------------|------------------|---------------------------|
//! | `GET /api/tasks`         | `200` task array | `400`, `422`, `500`       |
//! | `POST /api/tasks`        | `201` task       | `400`, `415`, `422`, `500`, `502`, `504` |
//! | `GET /api/tasks/{id}`    | `200` task       | `400`, `404`, `500`       |
//! | `DELETE /api/tasks/{id}` | `204`            | `400`, `404`, `500`       |
//!
//! Every error answers with the JSON body `{"error": "<message>"}`.
//!
//! # Notifier
//!
//! `POST /api/tasks` stores the task, then tells the `notifier` service about
//! it and waits for the answer before it responds. When that call fails, the
//! request fails too: `504 Gateway Timeout` if the notifier did not answer
//! within the configured timeout, `502 Bad Gateway` for any other failure.
//! The task stays stored and the notification is not retried: a notifier
//! outage is visible in the status of every create request, nothing more.
//!
//! # Probes
//!
//! `GET /healthz` answers `200` as long as the service serves HTTP.
//! `GET /readyz` answers `200` when PostgreSQL answers a `SELECT 1` within
//! the readiness timeout and `503` otherwise. The notifier is not part of the
//! readiness: without it the service still serves every read and delete, and
//! taking the service out of rotation would turn failed creates into a full
//! outage.
//!
//! # Metrics
//!
//! `GET /metrics` exposes the count and the duration of the requests in the
//! Prometheus text format, by method, route template and status. Probes and
//! scrapes are not counted.
//!
//! # Logs and request ids
//!
//! Logs are one JSON object per line, or readable text with
//! `LOG_FORMAT=text`. A request keeps the `x-request-id` it arrives with (the
//! gateway sets it) and gets a new one otherwise; the id is echoed on the
//! response, written on every log line of the request and forwarded to the
//! notifier. The connection string of the database is never logged.

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::header::LOCATION;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use observability::{
    defences, parse_readiness_timeout, LogConfig, Readiness, LOG_FORMAT_VAR, LOG_LEVEL_VAR,
    READINESS_TIMEOUT_VAR,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::migrate::Migrator;
use sqlx::PgPool;
use uuid::Uuid;

use crate::notifier::{Notifier, NotifyError};

pub mod notifier;
mod store;

pub use observability::DEFAULT_READINESS_TIMEOUT;

/// Name of the service in its probes and in its logs.
pub const SERVICE: &str = "tasks";

/// Migrations of the service, embedded at compile time from `migrations/`.
pub static MIGRATOR: Migrator = sqlx::migrate!();

/// Address the service listens on when `LISTEN_ADDR` is not set.
pub const DEFAULT_LISTEN_ADDR: &str = "0.0.0.0:8080";
/// Timeout of the notifier call when `NOTIFIER_TIMEOUT_MS` is not set.
pub const DEFAULT_NOTIFIER_TIMEOUT: Duration = Duration::from_millis(2000);

/// Longest accepted title, in characters.
pub const MAX_TITLE_CHARS: usize = 200;
/// Longest accepted description, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 2000;
/// Number of tasks listed when `limit` is not given.
pub const DEFAULT_LIST_LIMIT: u32 = 50;
/// Largest accepted `limit`.
pub const MAX_LIST_LIMIT: u32 = 100;

/// Settings of the service, read from environment variables.
#[derive(Clone, PartialEq, Eq)]
pub struct Config {
    /// `LISTEN_ADDR`: socket address of the HTTP server.
    pub listen_addr: SocketAddr,
    /// `DATABASE_URL`: PostgreSQL connection string.
    pub database_url: String,
    /// `NOTIFIER_URL`: base URL of the notifier service.
    pub notifier_url: String,
    /// `NOTIFIER_TIMEOUT_MS`: how long a create request waits for the notifier.
    pub notifier_timeout: Duration,
    /// `NOTIFY_QUEUE=on`: notifications are sent after the answer, through
    /// [`notifier::QueuedNotifier`].
    pub notify_queue: bool,
    /// `READINESS_TIMEOUT_MS`: how long PostgreSQL may take to answer the
    /// readiness check.
    pub readiness_timeout: Duration,
    /// `LOG_FORMAT` (`json` or `text`) and `LOG_LEVEL`: the log output.
    pub log: LogConfig,
}

/// The connection string holds a password: keep it out of logs.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("listen_addr", &self.listen_addr)
            .field("database_url", &"<redacted>")
            .field("notifier_url", &self.notifier_url)
            .field("notifier_timeout", &self.notifier_timeout)
            .field("notify_queue", &self.notify_queue)
            .field("readiness_timeout", &self.readiness_timeout)
            .field("log", &self.log)
            .finish()
    }
}

/// Why the configuration could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// A variable without default is not set.
    #[error("the environment variable {0} is required")]
    Missing(&'static str),
    /// A variable holds a value that cannot be used.
    #[error("the environment variable {name} is invalid: {reason}")]
    Invalid {
        /// Name of the variable.
        name: &'static str,
        /// What is wrong with its value.
        reason: String,
    },
}

impl Config {
    /// Loads the configuration from the environment of the process.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Loads the configuration from `lookup`, which returns the value of a
    /// variable. An empty value counts as not set.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |name: &str| lookup(name).filter(|value| !value.trim().is_empty());
        let required = |name: &'static str| get(name).ok_or(ConfigError::Missing(name));

        let listen_addr = get("LISTEN_ADDR")
            .unwrap_or_else(|| DEFAULT_LISTEN_ADDR.to_owned())
            .parse()
            .map_err(|error: std::net::AddrParseError| ConfigError::Invalid {
                name: "LISTEN_ADDR",
                reason: error.to_string(),
            })?;

        let notifier_timeout = match get("NOTIFIER_TIMEOUT_MS") {
            None => DEFAULT_NOTIFIER_TIMEOUT,
            Some(value) => match value.trim().parse::<u64>() {
                Ok(millis) if millis > 0 => Duration::from_millis(millis),
                _ => {
                    return Err(ConfigError::Invalid {
                        name: "NOTIFIER_TIMEOUT_MS",
                        reason: "expected a positive number of milliseconds".to_owned(),
                    })
                }
            },
        };

        let guard = defences::switched_on(get(defences::CONFIG_GUARD_VAR).as_deref());
        let notifier_timeout =
            defences::guard_timeout(guard, notifier_timeout, DEFAULT_NOTIFIER_TIMEOUT);

        let readiness_timeout = match get(READINESS_TIMEOUT_VAR) {
            None => DEFAULT_READINESS_TIMEOUT,
            Some(value) => {
                parse_readiness_timeout(&value).map_err(|reason| ConfigError::Invalid {
                    name: READINESS_TIMEOUT_VAR,
                    reason,
                })?
            }
        };

        Ok(Self {
            listen_addr,
            database_url: required("DATABASE_URL")?,
            notifier_url: required("NOTIFIER_URL")?,
            notifier_timeout,
            notify_queue: defences::switched_on(get(defences::NOTIFY_QUEUE_VAR).as_deref()),
            readiness_timeout,
            log: Self::log_from_lookup(&lookup)?,
        })
    }

    /// Reads `LOG_FORMAT` and `LOG_LEVEL` from `lookup`. An empty value
    /// counts as not set.
    ///
    /// `main` calls it on its own when the rest of the configuration is
    /// invalid, so the error is still logged in the format that was asked for.
    pub fn log_from_lookup(
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<LogConfig, ConfigError> {
        let get = |name: &str| lookup(name).filter(|value| !value.trim().is_empty());
        LogConfig::from_values(
            get(LOG_FORMAT_VAR).as_deref(),
            get(LOG_LEVEL_VAR).as_deref(),
        )
        .map_err(|error| ConfigError::Invalid {
            name: error.name,
            reason: error.reason,
        })
    }

    /// Where the database is, without the credentials of the connection
    /// string: `host:port/database`. This is what the logs may show.
    ///
    /// Anything that is not a `postgres://` URL with a host gives
    /// `<unknown>`: no part of a string that cannot be understood is shown.
    pub fn database_location(&self) -> String {
        const UNKNOWN: &str = "<unknown>";

        let Ok(url) = reqwest::Url::parse(&self.database_url) else {
            return UNKNOWN.to_owned();
        };
        match (url.scheme(), url.host_str()) {
            ("postgres" | "postgresql", Some(host)) => {
                format!("{host}:{}{}", url.port().unwrap_or(5432), url.path())
            }
            _ => UNKNOWN.to_owned(),
        }
    }
}

/// A stored task, as returned by the API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct Task {
    /// Identifier generated by the database.
    pub id: Uuid,
    /// Short text describing the task.
    pub title: String,
    /// Optional details.
    pub description: Option<String>,
    /// Creation time, RFC 3339 in UTC with microseconds.
    pub created_at: String,
}

/// Body of `POST /api/tasks`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CreateTask {
    /// Required; see [`CreateTask::validate`].
    pub title: String,
    /// Optional; see [`CreateTask::validate`].
    #[serde(default)]
    pub description: Option<String>,
}

/// A create request that passed validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTask {
    /// Title without surrounding whitespace.
    pub title: String,
    /// Description, stored as received.
    pub description: Option<String>,
}

/// A rule broken by a request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    /// The title is empty or holds only whitespace.
    #[error("title must not be blank")]
    BlankTitle,
    /// The title is longer than [`MAX_TITLE_CHARS`].
    #[error("title must be at most {MAX_TITLE_CHARS} characters long")]
    TitleTooLong,
    /// The description is longer than [`MAX_DESCRIPTION_CHARS`].
    #[error("description must be at most {MAX_DESCRIPTION_CHARS} characters long")]
    DescriptionTooLong,
    /// `limit` is outside `1..=MAX_LIST_LIMIT`.
    #[error("limit must be between 1 and {MAX_LIST_LIMIT}")]
    LimitOutOfRange,
}

impl CreateTask {
    /// Checks the request and normalises it.
    ///
    /// The title is trimmed and must then hold 1 to [`MAX_TITLE_CHARS`]
    /// characters. The description is optional and limited to
    /// [`MAX_DESCRIPTION_CHARS`] characters.
    pub fn validate(self) -> Result<NewTask, ValidationError> {
        let title = self.title.trim();
        if title.is_empty() {
            return Err(ValidationError::BlankTitle);
        }
        if title.chars().count() > MAX_TITLE_CHARS {
            return Err(ValidationError::TitleTooLong);
        }
        if let Some(description) = &self.description {
            if description.chars().count() > MAX_DESCRIPTION_CHARS {
                return Err(ValidationError::DescriptionTooLong);
            }
        }
        Ok(NewTask {
            title: title.to_owned(),
            description: self.description,
        })
    }
}

/// Query string of `GET /api/tasks`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub struct ListParams {
    /// Maximum number of tasks returned.
    pub limit: Option<u32>,
}

impl ListParams {
    /// Returns the number of tasks to list: `limit` when it is within
    /// `1..=MAX_LIST_LIMIT`, [`DEFAULT_LIST_LIMIT`] when it is absent.
    pub fn limit(self) -> Result<u32, ValidationError> {
        match self.limit {
            None => Ok(DEFAULT_LIST_LIMIT),
            Some(limit) if (1..=MAX_LIST_LIMIT).contains(&limit) => Ok(limit),
            Some(_) => Err(ValidationError::LimitOutOfRange),
        }
    }
}

/// A failed request and the status it maps to.
#[derive(Debug, thiserror::Error)]
enum ApiError {
    /// The request could not be read: bad JSON, path or query string.
    #[error("{message}")]
    Rejected { status: StatusCode, message: String },
    #[error(transparent)]
    Validation(#[from] ValidationError),
    #[error("task not found")]
    NotFound,
    #[error("database error")]
    Database(#[from] sqlx::Error),
    #[error("the task was stored but the notifier call failed: {0}")]
    Notifier(#[from] NotifyError),
}

impl ApiError {
    fn status(&self) -> StatusCode {
        match self {
            Self::Rejected { status, .. } => *status,
            Self::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Notifier(NotifyError::Timeout) => StatusCode::GATEWAY_TIMEOUT,
            Self::Notifier(_) => StatusCode::BAD_GATEWAY,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match &self {
            Self::Database(error) => tracing::error!(%error, "database error"),
            Self::Notifier(error) => tracing::warn!(%error, "notifier call failed"),
            Self::Rejected { .. } | Self::Validation(_) | Self::NotFound => {}
        }
        let body = Json(json!({ "error": self.to_string() }));
        (self.status(), body).into_response()
    }
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Self::Rejected {
            status: rejection.status(),
            message: rejection.body_text(),
        }
    }
}

impl From<PathRejection> for ApiError {
    fn from(rejection: PathRejection) -> Self {
        Self::Rejected {
            status: rejection.status(),
            message: rejection.body_text(),
        }
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self::Rejected {
            status: rejection.status(),
            message: rejection.body_text(),
        }
    }
}

#[derive(Clone)]
struct AppState {
    pool: PgPool,
    notifier: Arc<dyn Notifier>,
}

/// Builds the router of the service: the task routes, the probes and the
/// metrics endpoint.
///
/// `pool` must point at a database on which [`MIGRATOR`] has run. `notifier`
/// is called once for every task created. `readiness_timeout` is how long
/// PostgreSQL may take to answer the readiness check.
pub fn app(pool: PgPool, notifier: Arc<dyn Notifier>, readiness_timeout: Duration) -> Router {
    let readiness = Readiness::new(
        vec![Arc::new(store::PostgresCheck::new(pool.clone()))],
        readiness_timeout,
    );
    let router = Router::new()
        .route("/api/tasks", get(list_tasks).post(create_task))
        .route("/api/tasks/{id}", get(get_task).delete(delete_task))
        .with_state(AppState { pool, notifier });
    observability::instrument(SERVICE, router, readiness)
}

async fn list_tasks(
    State(state): State<AppState>,
    params: Result<Query<ListParams>, QueryRejection>,
) -> Result<Json<Vec<Task>>, ApiError> {
    let Query(params) = params?;
    let tasks = store::list(&state.pool, params.limit()?).await?;
    Ok(Json(tasks))
}

async fn create_task(
    State(state): State<AppState>,
    body: Result<Json<CreateTask>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(body) = body?;
    let new_task = body.validate()?;
    let task = store::insert(&state.pool, &new_task).await?;
    // Awaited on purpose: latency and failures of the notifier must surface here.
    state.notifier.task_created(&task).await?;

    let location = format!("/api/tasks/{}", task.id);
    Ok((StatusCode::CREATED, [(LOCATION, location)], Json(task)).into_response())
}

async fn get_task(
    State(state): State<AppState>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<Task>, ApiError> {
    let Path(id) = id?;
    let task = store::find(&state.pool, id).await?;
    task.map(Json).ok_or(ApiError::NotFound)
}

async fn delete_task(
    State(state): State<AppState>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let Path(id) = id?;
    if store::delete(&state.pool, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use axum::body::{to_bytes, Body};
    use axum::http::header::CONTENT_TYPE;
    use axum::http::{Method, Request};
    use observability::LogFormat;
    use serde_json::Value;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    use super::*;

    fn config(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        Config::from_lookup(|name| vars.get(name).cloned())
    }

    const REQUIRED: [(&str, &str); 2] = [
        ("DATABASE_URL", "postgres://user:secret@db:5432/tasks"),
        ("NOTIFIER_URL", "http://notifier:8080"),
    ];

    fn with_required<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        REQUIRED.iter().chain(extra).copied().collect()
    }

    #[test]
    fn the_config_guard_replaces_an_absurd_notifier_timeout() {
        let wrong = config(&with_required(&[("NOTIFIER_TIMEOUT_MS", "1")])).unwrap();
        assert_eq!(wrong.notifier_timeout, Duration::from_millis(1));

        let guarded = config(&with_required(&[
            ("NOTIFIER_TIMEOUT_MS", "1"),
            ("CONFIG_GUARD", "on"),
        ]))
        .unwrap();
        assert_eq!(guarded.notifier_timeout, DEFAULT_NOTIFIER_TIMEOUT);
    }

    #[test]
    fn config_uses_defaults() {
        let config = config(&REQUIRED).unwrap();

        assert_eq!(config.listen_addr, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(config.database_url, "postgres://user:secret@db:5432/tasks");
        assert_eq!(config.notifier_url, "http://notifier:8080");
        assert_eq!(config.notifier_timeout, Duration::from_millis(2000));
        assert_eq!(config.readiness_timeout, Duration::from_millis(1000));
        assert_eq!(config.log, LogConfig::default());
        assert_eq!(config.log.format, LogFormat::Json);
    }

    #[test]
    fn config_reads_every_variable() {
        let config = config(&with_required(&[
            ("LISTEN_ADDR", "127.0.0.1:9000"),
            ("NOTIFIER_TIMEOUT_MS", "250"),
            ("READINESS_TIMEOUT_MS", "400"),
            ("LOG_FORMAT", "text"),
            ("LOG_LEVEL", "warn"),
        ]))
        .unwrap();

        assert_eq!(config.listen_addr, "127.0.0.1:9000".parse().unwrap());
        assert_eq!(config.notifier_timeout, Duration::from_millis(250));
        assert_eq!(config.readiness_timeout, Duration::from_millis(400));
        assert_eq!(config.log.format, LogFormat::Text);
        assert_eq!(config.log.level, tracing::Level::WARN);
    }

    #[test]
    fn config_requires_the_database_and_notifier_urls() {
        assert_eq!(
            config(&[("NOTIFIER_URL", "http://notifier:8080")]),
            Err(ConfigError::Missing("DATABASE_URL"))
        );
        assert_eq!(
            config(&[("DATABASE_URL", "postgres://db/tasks")]),
            Err(ConfigError::Missing("NOTIFIER_URL"))
        );
    }

    #[test]
    fn config_treats_an_empty_value_as_not_set() {
        let config = config(&with_required(&[
            ("LISTEN_ADDR", ""),
            ("NOTIFIER_TIMEOUT_MS", " "),
            ("READINESS_TIMEOUT_MS", ""),
            ("LOG_FORMAT", ""),
            ("LOG_LEVEL", " "),
        ]))
        .unwrap();

        assert_eq!(config.listen_addr, DEFAULT_LISTEN_ADDR.parse().unwrap());
        assert_eq!(config.notifier_timeout, DEFAULT_NOTIFIER_TIMEOUT);
        assert_eq!(config.readiness_timeout, DEFAULT_READINESS_TIMEOUT);
        assert_eq!(config.log, LogConfig::default());
    }

    #[test]
    fn config_rejects_invalid_values() {
        for (name, value) in [
            ("LISTEN_ADDR", "localhost"),
            ("NOTIFIER_TIMEOUT_MS", "0"),
            ("NOTIFIER_TIMEOUT_MS", "-5"),
            ("NOTIFIER_TIMEOUT_MS", "2s"),
            ("READINESS_TIMEOUT_MS", "0"),
            ("READINESS_TIMEOUT_MS", "soon"),
            ("LOG_FORMAT", "xml"),
            ("LOG_LEVEL", "loud"),
        ] {
            let error = config(&with_required(&[(name, value)])).unwrap_err();
            assert!(
                matches!(error, ConfigError::Invalid { name: invalid, .. } if invalid == name),
                "{name}={value}: {error:?}"
            );
        }
    }

    #[test]
    fn config_debug_hides_the_database_url() {
        let debug = format!("{:?}", config(&REQUIRED).unwrap());

        assert!(!debug.contains("secret"), "{debug}");
        assert!(debug.contains("http://notifier:8080"), "{debug}");
    }

    #[test]
    fn the_log_settings_can_be_read_without_the_rest_of_the_configuration() {
        let log = Config::log_from_lookup(|name| (name == "LOG_FORMAT").then(|| "text".to_owned()))
            .unwrap();

        assert_eq!(log.format, LogFormat::Text);
        assert_eq!(log.level, tracing::Level::INFO);
    }

    #[test]
    fn the_database_location_has_no_credentials() {
        let location = |url: &str| {
            config(&[
                ("DATABASE_URL", url),
                ("NOTIFIER_URL", "http://notifier:8080"),
            ])
            .unwrap()
            .database_location()
        };

        assert_eq!(
            location("postgres://user:secret@db.arena.svc:6432/tasks?sslmode=disable"),
            "db.arena.svc:6432/tasks"
        );
        assert_eq!(
            location("postgresql://user:secret@db/tasks"),
            "db:5432/tasks"
        );
        for unusable in [
            "user:secret@db/tasks",
            "secret",
            "postgres:secret",
            "mysql://user:secret@db/tasks",
        ] {
            assert_eq!(location(unusable), "<unknown>", "{unusable}");
        }
    }

    fn create(title: &str, description: Option<&str>) -> CreateTask {
        CreateTask {
            title: title.to_owned(),
            description: description.map(str::to_owned),
        }
    }

    #[test]
    fn validate_trims_the_title_and_keeps_the_description() {
        let task = create("  Buy milk \n", Some(" two litres ")).validate();

        assert_eq!(
            task,
            Ok(NewTask {
                title: "Buy milk".to_owned(),
                description: Some(" two litres ".to_owned()),
            })
        );
    }

    #[test]
    fn validate_rejects_a_blank_title() {
        for title in ["", "   ", "\t\n"] {
            assert_eq!(
                create(title, None).validate(),
                Err(ValidationError::BlankTitle),
                "{title:?}"
            );
        }
    }

    #[test]
    fn validate_limits_the_title_length_in_characters() {
        // Multi-byte characters count once each.
        let longest = "é".repeat(MAX_TITLE_CHARS);
        assert!(create(&longest, None).validate().is_ok());

        let too_long = "é".repeat(MAX_TITLE_CHARS + 1);
        assert_eq!(
            create(&too_long, None).validate(),
            Err(ValidationError::TitleTooLong)
        );
    }

    #[test]
    fn validate_limits_the_description_length() {
        let longest = "d".repeat(MAX_DESCRIPTION_CHARS);
        assert!(create("title", Some(&longest)).validate().is_ok());

        let too_long = "d".repeat(MAX_DESCRIPTION_CHARS + 1);
        assert_eq!(
            create("title", Some(&too_long)).validate(),
            Err(ValidationError::DescriptionTooLong)
        );
    }

    #[test]
    fn list_limit_defaults_and_bounds() {
        let limit = |limit| ListParams { limit }.limit();

        assert_eq!(limit(None), Ok(DEFAULT_LIST_LIMIT));
        assert_eq!(limit(Some(1)), Ok(1));
        assert_eq!(limit(Some(MAX_LIST_LIMIT)), Ok(MAX_LIST_LIMIT));
        assert_eq!(limit(Some(0)), Err(ValidationError::LimitOutOfRange));
        assert_eq!(
            limit(Some(MAX_LIST_LIMIT + 1)),
            Err(ValidationError::LimitOutOfRange)
        );
    }

    /// Counts the calls and always succeeds.
    #[derive(Default)]
    struct CountingNotifier {
        calls: AtomicUsize,
    }

    #[async_trait]
    impl Notifier for CountingNotifier {
        async fn task_created(&self, _task: &Task) -> Result<(), NotifyError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    /// An app whose database is unreachable: the pool connects on first use,
    /// to a port where nothing listens.
    fn app_without_database() -> (Router, Arc<CountingNotifier>) {
        let pool = PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(200))
            .connect_lazy("postgres://arena:arena@127.0.0.1:1/arena")
            .unwrap();
        let notifier = Arc::new(CountingNotifier::default());
        let app = app(pool, notifier.clone(), Duration::from_millis(500));
        (app, notifier)
    }

    async fn send(
        app: Router,
        method: Method,
        uri: &str,
        body: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        if body.is_some() {
            request = request.header(CONTENT_TYPE, "application/json");
        }
        let request = request
            .body(Body::from(body.unwrap_or_default().to_owned()))
            .unwrap();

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

    fn error_message(body: &Value) -> &str {
        body["error"].as_str().unwrap()
    }

    #[tokio::test]
    async fn create_rejects_malformed_json() {
        let (app, notifier) = app_without_database();

        let (status, body) = send(app, Method::POST, "/api/tasks", Some("{not json")).await;

        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(!error_message(&body).is_empty());
        assert_eq!(notifier.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn create_rejects_a_body_without_json_content_type() {
        let (app, _) = app_without_database();
        let request = Request::builder()
            .method(Method::POST)
            .uri("/api/tasks")
            .body(Body::from(r#"{"title":"Buy milk"}"#))
            .unwrap();

        let response = app.oneshot(request).await.unwrap();

        assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[tokio::test]
    async fn create_rejects_a_missing_or_mistyped_title() {
        for body in [r#"{}"#, r#"{"title":42}"#, r#"{"title":null}"#] {
            let (app, _) = app_without_database();

            let (status, response) = send(app, Method::POST, "/api/tasks", Some(body)).await;

            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
            assert!(!error_message(&response).is_empty(), "{body}");
        }
    }

    #[tokio::test]
    async fn create_rejects_an_invalid_task_before_storing_or_notifying() {
        let (app, notifier) = app_without_database();

        let (status, body) = send(app, Method::POST, "/api/tasks", Some(r#"{"title":"  "}"#)).await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error_message(&body), "title must not be blank");
        assert_eq!(notifier.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn task_routes_reject_an_id_that_is_not_a_uuid() {
        for method in [Method::GET, Method::DELETE] {
            let (app, _) = app_without_database();

            let (status, body) = send(app, method.clone(), "/api/tasks/42", None).await;

            assert_eq!(status, StatusCode::BAD_REQUEST, "{method}");
            assert!(!error_message(&body).is_empty(), "{method}");
        }
    }

    #[tokio::test]
    async fn list_rejects_an_invalid_limit() {
        for (uri, expected) in [
            ("/api/tasks?limit=abc", StatusCode::BAD_REQUEST),
            ("/api/tasks?limit=-1", StatusCode::BAD_REQUEST),
            ("/api/tasks?limit=0", StatusCode::UNPROCESSABLE_ENTITY),
            ("/api/tasks?limit=101", StatusCode::UNPROCESSABLE_ENTITY),
        ] {
            let (app, _) = app_without_database();

            let (status, body) = send(app, Method::GET, uri, None).await;

            assert_eq!(status, expected, "{uri}");
            assert!(!error_message(&body).is_empty(), "{uri}");
        }
    }

    #[tokio::test]
    async fn an_unreachable_database_answers_500_without_notifying() {
        let requests = [
            (Method::GET, "/api/tasks", None),
            (Method::POST, "/api/tasks", Some(r#"{"title":"Buy milk"}"#)),
            (
                Method::GET,
                "/api/tasks/7b0e7f0e-9a4f-4c58-8f0e-2f6f0c6f1a11",
                None,
            ),
            (
                Method::DELETE,
                "/api/tasks/7b0e7f0e-9a4f-4c58-8f0e-2f6f0c6f1a11",
                None,
            ),
        ];
        for (method, uri, body) in requests {
            let (app, notifier) = app_without_database();

            let (status, response) = send(app, method.clone(), uri, body).await;

            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{method} {uri}");
            assert_eq!(error_message(&response), "database error");
            assert_eq!(notifier.calls.load(Ordering::SeqCst), 0);
        }
    }

    #[tokio::test]
    async fn the_service_is_alive_without_its_database() {
        let (app, _) = app_without_database();

        let (status, body) = send(app, Method::GET, "/healthz", None).await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({ "status": "ok", "service": "tasks" }));
    }

    #[tokio::test]
    async fn the_service_is_not_ready_without_its_database() {
        let (app, _) = app_without_database();

        let (status, body) = send(app, Method::GET, "/readyz", None).await;

        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["status"], "not_ready");
        let reason = body["checks"]["postgres"].as_str().unwrap();
        assert!(
            ["connection failed", "no connection available"].contains(&reason),
            "{body}"
        );
        assert_eq!(body["error"], format!("postgres: {reason}"));
    }

    #[tokio::test]
    async fn requests_are_counted_by_route_template_and_status() {
        let (app, _) = app_without_database();
        let id = "7b0e7f0e-9a4f-4c58-8f0e-2f6f0c6f1a11";

        let requests = [
            (Method::GET, format!("/api/tasks/{id}"), None),
            (Method::DELETE, format!("/api/tasks/{id}"), None),
            (
                Method::POST,
                "/api/tasks".to_owned(),
                Some(r#"{"title":" "}"#),
            ),
            (Method::GET, "/api/unknown".to_owned(), None),
            (Method::GET, "/healthz".to_owned(), None),
        ];
        for (method, uri, body) in requests {
            send(app.clone(), method, &uri, body).await;
        }

        let request = Request::builder()
            .uri("/metrics")
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();

        for labels in [
            r#"method="GET",route="/api/tasks/{id}",status="500""#,
            r#"method="DELETE",route="/api/tasks/{id}",status="500""#,
            r#"method="POST",route="/api/tasks",status="422""#,
            r#"method="GET",route="unmatched",status="404""#,
        ] {
            assert!(
                text.contains(&format!("http_server_requests_total{{{labels}}} 1\n")),
                "{labels}: {text}"
            );
        }
        assert!(!text.contains(id), "{text}");
        assert!(!text.contains("healthz"), "{text}");
    }

    #[test]
    fn notifier_errors_map_to_gateway_statuses() {
        let status = |error: NotifyError| ApiError::from(error).status();

        assert_eq!(status(NotifyError::Timeout), StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(status(NotifyError::Status(500)), StatusCode::BAD_GATEWAY);
        assert_eq!(
            status(NotifyError::Unreachable("connection refused".to_owned())),
            StatusCode::BAD_GATEWAY
        );
    }
}
