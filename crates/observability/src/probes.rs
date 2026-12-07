//! Liveness and readiness probes.
//!
//! - `GET /healthz` answers `200` as long as the process serves HTTP. It
//!   never looks at a dependency, so a dependency outage cannot get the
//!   process restarted.
//! - `GET /readyz` answers `200` when every dependency of the service passed
//!   its check and `503` otherwise.
//!
//! A probe must never become a load generator: the result of the checks is
//! reused for [`READINESS_CACHE`], concurrent probes wait for the same run
//! instead of starting their own, and every check is cut off after the
//! configured timeout.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tokio::time::Instant;

/// Path of the liveness probe.
pub const HEALTH_PATH: &str = "/healthz";
/// Path of the readiness probe.
pub const READY_PATH: &str = "/readyz";

/// Upper bound, in milliseconds, for one dependency check: `READINESS_TIMEOUT_MS`.
pub const READINESS_TIMEOUT_VAR: &str = "READINESS_TIMEOUT_MS";
/// Value of `READINESS_TIMEOUT_MS` when the variable is not set.
pub const DEFAULT_READINESS_TIMEOUT: Duration = Duration::from_millis(1000);
/// How long the result of the checks is reused: however often `/readyz` is
/// called, a dependency is checked at most once per second.
pub const READINESS_CACHE: Duration = Duration::from_secs(1);

/// Parses a value of `READINESS_TIMEOUT_MS`: a positive number of
/// milliseconds. The error is the reason the value was rejected.
pub fn parse_readiness_timeout(value: &str) -> Result<Duration, String> {
    match value.trim().parse::<u64>() {
        Ok(0) => Err("the timeout must be greater than zero".to_owned()),
        Ok(millis) => Ok(Duration::from_millis(millis)),
        Err(error) => Err(error.to_string()),
    }
}

/// Why a dependency is not usable.
///
/// The text is returned by `/readyz` and written to the logs: keep it short
/// and never put a credential or a connection string in it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CheckError(String);

impl CheckError {
    /// Builds an error from the reason the check failed.
    pub fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

/// A dependency the service cannot work without.
#[async_trait]
pub trait ReadinessCheck: Send + Sync {
    /// Name of the dependency, as shown by `/readyz` and in the logs.
    fn dependency(&self) -> &'static str;

    /// Checks that the dependency answers. It must be cheap: one round trip.
    async fn check(&self) -> Result<(), CheckError>;
}

/// Outcome of the checks of every dependency.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadinessReport {
    checks: Vec<(&'static str, Result<(), CheckError>)>,
}

impl ReadinessReport {
    /// True when every dependency passed its check.
    pub fn is_ready(&self) -> bool {
        self.checks.iter().all(|(_, outcome)| outcome.is_ok())
    }

    /// The dependencies that failed, with the reason, as `name: reason`
    /// separated by `; `. Empty when the service is ready.
    pub fn failures(&self) -> String {
        let failures: Vec<String> = self
            .checks
            .iter()
            .filter_map(|(name, outcome)| {
                let error = outcome.as_ref().err()?;
                Some(format!("{name}: {error}"))
            })
            .collect();
        failures.join("; ")
    }

    /// The JSON body of `/readyz`.
    fn body(&self) -> Value {
        let checks: BTreeMap<&str, String> = self
            .checks
            .iter()
            .map(|(name, outcome)| {
                let state = match outcome {
                    Ok(()) => "ok".to_owned(),
                    Err(error) => error.to_string(),
                };
                (*name, state)
            })
            .collect();
        if self.is_ready() {
            json!({ "status": "ready", "checks": checks })
        } else {
            json!({ "status": "not_ready", "checks": checks, "error": self.failures() })
        }
    }
}

impl IntoResponse for ReadinessReport {
    fn into_response(self) -> Response {
        let status = if self.is_ready() {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        };
        (status, Json(self.body())).into_response()
    }
}

/// The readiness of a service: its dependency checks, run on demand and
/// cached. Cloning is cheap and every clone shares the same cache.
#[derive(Clone)]
pub struct Readiness {
    inner: Arc<Inner>,
}

struct Inner {
    checks: Vec<Arc<dyn ReadinessCheck>>,
    timeout: Duration,
    /// The last run of the checks. The lock is held while they run, so
    /// concurrent probes share one run.
    last: Mutex<Option<(Instant, ReadinessReport)>>,
}

impl Readiness {
    /// The readiness of a service without dependencies: ready as soon as it
    /// serves HTTP.
    pub fn always() -> Self {
        Self::new(Vec::new(), DEFAULT_READINESS_TIMEOUT)
    }

    /// The readiness of a service that needs every dependency of `checks`.
    /// A check that gives no answer within `timeout` counts as failed.
    pub fn new(checks: Vec<Arc<dyn ReadinessCheck>>, timeout: Duration) -> Self {
        Self {
            inner: Arc::new(Inner {
                checks,
                timeout,
                last: Mutex::new(None),
            }),
        }
    }

    /// Returns the state of every dependency, from the last run when it is
    /// younger than [`READINESS_CACHE`], from a new run otherwise.
    ///
    /// A change of state is logged once: a warning when the service stops
    /// being ready, an information when it is ready again.
    pub async fn report(&self) -> ReadinessReport {
        if self.inner.checks.is_empty() {
            return ReadinessReport::default();
        }

        let mut last = self.inner.last.lock().await;
        if let Some((at, report)) = last.as_ref() {
            if at.elapsed() < READINESS_CACHE {
                return report.clone();
            }
        }

        let report = self.run_checks().await;
        let was_ready = last.as_ref().map(|(_, previous)| previous.is_ready());
        match (was_ready, report.is_ready()) {
            (None | Some(true), false) => {
                tracing::warn!(failed = %report.failures(), "not ready: a dependency is down");
            }
            (Some(false), true) => tracing::info!("ready again: every dependency answers"),
            _ => {}
        }
        *last = Some((Instant::now(), report.clone()));
        report
    }

    async fn run_checks(&self) -> ReadinessReport {
        let timeout = self.inner.timeout;
        let mut checks = Vec::with_capacity(self.inner.checks.len());
        for check in &self.inner.checks {
            let outcome = match tokio::time::timeout(timeout, check.check()).await {
                Ok(outcome) => outcome,
                Err(_) => Err(CheckError::new(format!(
                    "no answer within {} ms",
                    timeout.as_millis()
                ))),
            };
            checks.push((check.dependency(), outcome));
        }
        ReadinessReport { checks }
    }
}

/// Adds the two probes of `service` to `router`.
///
/// The routes are added one by one instead of merging a second router:
/// a merge would replace the fallback of `router` and lose its layers.
pub(crate) fn add_routes(router: Router, service: &'static str, readiness: Readiness) -> Router {
    router
        .route(
            HEALTH_PATH,
            get(move || async move { Json(json!({ "status": "ok", "service": service })) }),
        )
        .route(
            READY_PATH,
            get(move || async move { readiness.report().await }),
        )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use tower::ServiceExt;

    use super::*;

    /// A dependency that can be switched off and made slow, and counts its checks.
    struct FakeDependency {
        name: &'static str,
        up: AtomicBool,
        delay: Duration,
        checks: AtomicUsize,
    }

    impl FakeDependency {
        fn new(name: &'static str) -> Arc<Self> {
            Self::slow(name, Duration::ZERO)
        }

        fn slow(name: &'static str, delay: Duration) -> Arc<Self> {
            Arc::new(Self {
                name,
                up: AtomicBool::new(true),
                delay,
                checks: AtomicUsize::new(0),
            })
        }

        fn set_up(&self, up: bool) {
            self.up.store(up, Ordering::SeqCst);
        }

        fn checks(&self) -> usize {
            self.checks.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl ReadinessCheck for FakeDependency {
        fn dependency(&self) -> &'static str {
            self.name
        }

        async fn check(&self) -> Result<(), CheckError> {
            self.checks.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(self.delay).await;
            if self.up.load(Ordering::SeqCst) {
                Ok(())
            } else {
                Err(CheckError::new("connection refused"))
            }
        }
    }

    fn readiness(dependencies: &[&Arc<FakeDependency>]) -> Readiness {
        let checks = dependencies
            .iter()
            .map(|dependency| Arc::clone(dependency) as Arc<dyn ReadinessCheck>)
            .collect();
        Readiness::new(checks, Duration::from_millis(500))
    }

    async fn get_json(router: &Router, path: &str) -> (StatusCode, Value) {
        let request = Request::builder().uri(path).body(Body::empty()).unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[test]
    fn the_timeout_is_a_positive_number_of_milliseconds() {
        assert_eq!(
            parse_readiness_timeout("250"),
            Ok(Duration::from_millis(250))
        );
        assert_eq!(
            parse_readiness_timeout(" 1000 "),
            Ok(Duration::from_secs(1))
        );
        for value in ["", "0", "-5", "1.5", "2s"] {
            assert!(parse_readiness_timeout(value).is_err(), "{value:?}");
        }
    }

    #[tokio::test]
    async fn a_service_without_dependencies_is_always_ready() {
        let report = Readiness::always().report().await;

        assert!(report.is_ready());
        assert_eq!(report.failures(), "");
        assert_eq!(report.body(), json!({ "status": "ready", "checks": {} }));
    }

    #[tokio::test(start_paused = true)]
    async fn readiness_follows_the_dependency() {
        let postgres = FakeDependency::new("postgres");
        let readiness = readiness(&[&postgres]);

        assert!(readiness.report().await.is_ready());

        postgres.set_up(false);
        tokio::time::advance(READINESS_CACHE).await;
        let report = readiness.report().await;
        assert!(!report.is_ready());
        assert_eq!(report.failures(), "postgres: connection refused");

        postgres.set_up(true);
        tokio::time::advance(READINESS_CACHE).await;
        assert!(readiness.report().await.is_ready());
    }

    #[tokio::test(start_paused = true)]
    async fn one_failed_dependency_is_enough_to_be_not_ready() {
        let postgres = FakeDependency::new("postgres");
        let cache = FakeDependency::new("cache");
        cache.set_up(false);

        let report = readiness(&[&postgres, &cache]).report().await;

        assert!(!report.is_ready());
        assert_eq!(report.failures(), "cache: connection refused");
        assert_eq!(
            report.body(),
            json!({
                "status": "not_ready",
                "checks": { "cache": "connection refused", "postgres": "ok" },
                "error": "cache: connection refused"
            })
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_check_that_does_not_answer_in_time_fails() {
        let slow = FakeDependency::slow("tasks", Duration::from_secs(30));
        let started = Instant::now();

        let report = readiness(&[&slow]).report().await;

        assert_eq!(report.failures(), "tasks: no answer within 500 ms");
        assert_eq!(started.elapsed(), Duration::from_millis(500));
    }

    #[tokio::test(start_paused = true)]
    async fn the_result_is_reused_for_the_cache_duration() {
        let postgres = FakeDependency::new("postgres");
        let readiness = readiness(&[&postgres]);

        for _ in 0..50 {
            readiness.report().await;
        }
        assert_eq!(postgres.checks(), 1);

        // A failure is cached as well, and seen once the cache expired.
        postgres.set_up(false);
        tokio::time::advance(READINESS_CACHE - Duration::from_millis(1)).await;
        assert!(readiness.report().await.is_ready());
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(!readiness.report().await.is_ready());
        assert!(!readiness.report().await.is_ready());
        assert_eq!(postgres.checks(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_probes_share_one_run_of_the_checks() {
        let slow = FakeDependency::slow("postgres", Duration::from_millis(100));
        let readiness = readiness(&[&slow]);

        let reports = tokio::join!(
            readiness.report(),
            readiness.report(),
            readiness.report(),
            readiness.report()
        );

        assert!(reports.0.is_ready() && reports.3.is_ready());
        assert_eq!(slow.checks(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn liveness_never_depends_on_a_dependency() {
        let postgres = FakeDependency::new("postgres");
        postgres.set_up(false);
        let router = add_routes(Router::new(), "tasks", readiness(&[&postgres]));

        let (status, body) = get_json(&router, HEALTH_PATH).await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({ "status": "ok", "service": "tasks" }));
        assert_eq!(postgres.checks(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn the_readiness_probe_answers_200_or_503() {
        let postgres = FakeDependency::new("postgres");
        let router = add_routes(Router::new(), "tasks", readiness(&[&postgres]));

        let (status, body) = get_json(&router, READY_PATH).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({ "status": "ready", "checks": { "postgres": "ok" } })
        );

        postgres.set_up(false);
        tokio::time::advance(READINESS_CACHE).await;
        let (status, body) = get_json(&router, READY_PATH).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["status"], "not_ready");
        assert_eq!(body["error"], "postgres: connection refused");
    }
}
