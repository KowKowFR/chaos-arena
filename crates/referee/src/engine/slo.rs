//! Reading the SLO series, and the rule that says they are green.
//!
//! The engine reads the SLOs every 2 s while a tournament runs: to confirm
//! that the target is calm before Red's turn, to see it recover after a
//! correct diagnosis, and to wait for green between two rounds. It sees them
//! through [`SloSource`], so that tests script the readings with
//! [`FakeSlo`]; [`PrometheusSlo`] reads them from Prometheus.
//!
//! # The series
//!
//! The recording rules of `arena-deploy` (`arena/slo-rules/`) are the
//! contract:
//!
//! | Series | Unit | Value |
//! | --- | --- | --- |
//! | `slo:gateway_error_rate:30s` | ratio, 0 to 1 | always present, never NaN; 1 when the gateway served nothing |
//! | `slo:gateway_latency_p95:30s` | seconds | absent when the gateway served nothing |
//! | `slo:service_latency_p95:30s{service}` | seconds | one series per service; absent for a service that served nothing |
//!
//! A reading is a [`SloSample`], latencies in milliseconds. When the error
//! rate is missing or older than 3 s there is **no reading**
//! ([`SloError::NoReading`]): the rules are not loaded or Prometheus is
//! down. That is not a state of the game: it is never green, and the engine
//! publishes nothing for it.
//!
//! # Green
//!
//! [`SloThresholds::is_green`]: the error rate at most its threshold, **and**
//! the gateway p95 present and at most its threshold. A missing value is
//! never green; the per-service percentiles are information, not part of
//! green. The thresholds come from the environment; the defaults are the
//! ones the rules propose (0.01 and 150 ms), both provisional.
//!
//! # Overlap with the `promql` tool
//!
//! [`PrometheusSlo`] is a client of the Prometheus HTTP API reduced to the
//! one query the engine needs. Blue's `promql` tool (M3-07) has its own,
//! general one: when both are merged, this reader should become a caller of
//! that client and keep only [`decode`].

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use common::{Service, SloSample, Timestamp};
use serde::Deserialize;
use thiserror::Error;
use url::Url;

/// The recorded series of the gateway error rate.
pub const ERROR_RATE: &str = "slo:gateway_error_rate:30s";
/// The recorded series of the gateway latency p95, in seconds.
pub const LATENCY_P95: &str = "slo:gateway_latency_p95:30s";
/// The recorded series of the latency p95 of each service, in seconds, with
/// the label `service`.
pub const SERVICE_LATENCY_P95: &str = "slo:service_latency_p95:30s";

/// The one query of a reading: the samples of the three series of the last
/// 3 s. The rules are evaluated every second, so a series that has no sample
/// in that window has stopped: for the error rate, that is no reading.
pub const QUERY: &str =
    r#"{__name__=~"slo:(gateway_error_rate|gateway_latency_p95|service_latency_p95):30s"}[3s]"#;

/// How long a reading may take before it counts as failed: under the 2 s
/// between two readings.
pub const READ_TIMEOUT: Duration = Duration::from_millis(1_500);

/// Why there is no reading of the SLOs.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SloError {
    /// Prometheus could not be reached, or did not answer in time.
    #[error("Prometheus cannot be reached: {0}")]
    Unreachable(String),
    /// Prometheus answered with an error.
    #[error("Prometheus refused the query: {0}")]
    Refused(String),
    /// The answer is not what the Prometheus API returns.
    #[error("the answer of Prometheus cannot be read: {0}")]
    Malformed(String),
    /// The error rate has no recent sample: the recording rules are not
    /// loaded, or not evaluated.
    #[error("`{ERROR_RATE}` has no sample in the last 3 s: the SLO rules are not evaluated")]
    NoReading,
}

/// What the engine reads the SLOs from.
#[async_trait]
pub trait SloSource: Send + Sync {
    /// The SLOs now.
    ///
    /// # Errors
    ///
    /// When there is no reading; see [`SloError`].
    async fn read(&self) -> Result<SloSample, SloError>;
}

/// The thresholds of green. Provisional; see the module documentation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SloThresholds {
    /// The highest gateway error rate that is green, as a ratio.
    pub max_error_rate: f64,
    /// The highest gateway latency p95 that is green, in milliseconds.
    pub max_latency_p95_ms: f64,
}

impl SloThresholds {
    /// Default of [`max_error_rate`](Self::max_error_rate): 1 %, the
    /// threshold the SLO rules propose. Calm traffic has no failure; the
    /// weakest fault the rules must catch (`pod_kill` on `notifier`) reads
    /// 0.013 to 0.033.
    pub const DEFAULT_MAX_ERROR_RATE: f64 = 0.01;
    /// Default of [`max_latency_p95_ms`](Self::max_latency_p95_ms): 150 ms,
    /// the threshold the SLO rules propose, on a bound of the latency
    /// histogram. Calm traffic reads about 69 ms; the weakest latency fault
    /// (200 ms) is far above.
    pub const DEFAULT_MAX_LATENCY_P95_MS: f64 = 150.0;

    /// Whether `sample` is green: the error rate at most its threshold, and
    /// the gateway p95 present and at most its threshold. A missing or
    /// invalid value is never green.
    #[must_use]
    pub fn is_green(&self, sample: &SloSample) -> bool {
        let within = |value: Option<f64>, max: f64| {
            value.is_some_and(|value| value.is_finite() && value <= max)
        };
        within(sample.gateway_error_rate, self.max_error_rate)
            && within(sample.gateway_latency_p95_ms, self.max_latency_p95_ms)
    }

    /// Whether a reading is green; no reading never is.
    #[must_use]
    pub fn is_green_reading(&self, reading: &Result<SloSample, SloError>) -> bool {
        reading.as_ref().is_ok_and(|sample| self.is_green(sample))
    }
}

impl Default for SloThresholds {
    fn default() -> Self {
        Self {
            max_error_rate: Self::DEFAULT_MAX_ERROR_RATE,
            max_latency_p95_ms: Self::DEFAULT_MAX_LATENCY_P95_MS,
        }
    }
}

/// How long the SLOs have been green, reading after reading.
///
/// The streak starts with the first green reading and ends with the first
/// one that is not green, or with no reading. "Green for 60 s" is a streak
/// that started 60 s or more before the current reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GreenStreak {
    since: Option<Timestamp>,
}

impl GreenStreak {
    /// Takes a reading made at `at` into account.
    pub fn observe(&mut self, at: Timestamp, green: bool) {
        if !green {
            self.since = None;
        } else if self.since.is_none() {
            self.since = Some(at);
        }
    }

    /// The instant of the first green reading of the current streak, if the
    /// SLOs are green.
    #[must_use]
    pub const fn since(&self) -> Option<Timestamp> {
        self.since
    }

    /// Whether the SLOs have been green for at least `period` at `at`.
    #[must_use]
    pub fn reached(&self, at: Timestamp, period: Duration) -> bool {
        self.since
            .is_some_and(|since| (at - since).to_std().is_ok_and(|held| held >= period))
    }
}

/// A [`SloSource`] for tests: it returns the reading a test set, and counts
/// the reads.
#[derive(Debug)]
pub struct FakeSlo {
    state: Mutex<FakeState>,
}

#[derive(Debug)]
struct FakeState {
    reading: Result<SloSample, SloError>,
    reads: u64,
}

impl FakeSlo {
    /// A source whose every reading is `reading`, until another is set.
    #[must_use]
    pub fn new(reading: Result<SloSample, SloError>) -> Self {
        Self {
            state: Mutex::new(FakeState { reading, reads: 0 }),
        }
    }

    /// A source that reads [`calm`].
    #[must_use]
    pub fn green() -> Self {
        Self::new(Ok(calm()))
    }

    /// Sets what the next readings return.
    pub fn set(&self, reading: Result<SloSample, SloError>) {
        self.lock().reading = reading;
    }

    /// The next readings are [`calm`].
    pub fn set_green(&self) {
        self.set(Ok(calm()));
    }

    /// The next readings are [`failing`].
    pub fn set_red(&self) {
        self.set(Ok(failing()));
    }

    /// How many readings were taken.
    #[must_use]
    pub fn reads(&self) -> u64 {
        self.lock().reads
    }

    fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl SloSource for FakeSlo {
    async fn read(&self) -> Result<SloSample, SloError> {
        let mut state = self.lock();
        state.reads += 1;
        state.reading.clone()
    }
}

/// The SLOs of calm traffic, as the rules were measured: no failure, a
/// gateway p95 of 69 ms.
#[must_use]
pub fn calm() -> SloSample {
    SloSample {
        gateway_error_rate: Some(0.0),
        gateway_latency_p95_ms: Some(69.0),
        service_latency_p95_ms: BTreeMap::from([
            (Service::Gateway, 69.0),
            (Service::Tasks, 66.0),
            (Service::Notifier, 73.75),
        ]),
    }
}

/// The SLOs of a broken target: a fifth of the requests fail.
#[must_use]
pub fn failing() -> SloSample {
    SloSample {
        gateway_error_rate: Some(0.2),
        gateway_latency_p95_ms: Some(4.7),
        service_latency_p95_ms: BTreeMap::from([(Service::Gateway, 4.7)]),
    }
}

/// [`SloSource`] on the HTTP API of Prometheus: one instant query per
/// reading ([`QUERY`]), decoded by [`decode`].
#[derive(Debug, Clone)]
pub struct PrometheusSlo {
    http: reqwest::Client,
    query_url: Url,
}

impl PrometheusSlo {
    /// A reader of the Prometheus at `base`, e.g.
    /// `http://kube-prometheus-stack-prometheus.monitoring.svc.cluster.local:9090`.
    ///
    /// # Errors
    ///
    /// [`SloError::Unreachable`] when the HTTP client cannot be built.
    pub fn new(base: &Url) -> Result<Self, SloError> {
        let http = reqwest::Client::builder()
            .timeout(READ_TIMEOUT)
            .build()
            .map_err(|error| SloError::Unreachable(error.to_string()))?;

        let mut query_url = base.clone();
        let path = format!("{}/api/v1/query", base.path().trim_end_matches('/'));
        query_url.set_path(&path);
        query_url.set_fragment(None);
        query_url
            .query_pairs_mut()
            .clear()
            .append_pair("query", QUERY);

        Ok(Self { http, query_url })
    }
}

#[async_trait]
impl SloSource for PrometheusSlo {
    async fn read(&self) -> Result<SloSample, SloError> {
        let response = self
            .http
            .get(self.query_url.clone())
            .send()
            .await
            .map_err(|error| SloError::Unreachable(without_url(&error)))?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|error| SloError::Unreachable(without_url(&error)))?;

        if !status.is_success() {
            // Prometheus explains a refused query in the same JSON shape.
            let reason = serde_json::from_slice::<Answer>(&body)
                .ok()
                .and_then(|answer| answer.error)
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(SloError::Refused(reason));
        }
        decode(&body)
    }
}

/// The error of a request, without the URL `reqwest` adds to it.
fn without_url(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    if let Some(url) = error.url() {
        text = text.replace(url.as_str(), "Prometheus");
    }
    if error.is_timeout() {
        format!("no answer within {} ms", READ_TIMEOUT.as_millis())
    } else {
        text
    }
}

/// The JSON envelope of the Prometheus API.
#[derive(Debug, Deserialize)]
struct Answer {
    status: String,
    data: Option<Data>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Data {
    result: Vec<Series>,
}

/// One series of a `matrix` (`values`) or a `vector` (`value`) result.
#[derive(Debug, Deserialize)]
struct Series {
    #[serde(default)]
    metric: BTreeMap<String, String>,
    #[serde(default)]
    values: Vec<(f64, String)>,
    value: Option<(f64, String)>,
}

impl Series {
    /// The newest value of the series, when it is a finite number.
    fn newest(&self) -> Option<f64> {
        let (_, text) = self.values.last().or(self.value.as_ref())?;
        text.parse::<f64>().ok().filter(|value| value.is_finite())
    }
}

/// Reads the answer of Prometheus to [`QUERY`].
///
/// The newest sample of each series counts: the error rate as it is, the
/// percentiles in milliseconds, a series without a sample or with a value
/// that is not a finite number as missing. A per-service series whose
/// `service` is not one of the three is ignored.
///
/// # Errors
///
/// [`SloError::Malformed`] when the body is not an answer of the Prometheus
/// API, [`SloError::Refused`] when it reports an error, and
/// [`SloError::NoReading`] when the error rate has no value.
pub fn decode(body: &[u8]) -> Result<SloSample, SloError> {
    let answer: Answer =
        serde_json::from_slice(body).map_err(|error| SloError::Malformed(error.to_string()))?;
    if answer.status != "success" {
        return Err(SloError::Refused(
            answer.error.unwrap_or_else(|| answer.status.clone()),
        ));
    }
    let data = answer
        .data
        .ok_or_else(|| SloError::Malformed("the answer has no `data`".to_owned()))?;

    let mut sample = SloSample::default();
    for series in &data.result {
        let Some(value) = series.newest() else {
            continue;
        };
        match series.metric.get("__name__").map(String::as_str) {
            Some(ERROR_RATE) => sample.gateway_error_rate = Some(value),
            Some(LATENCY_P95) => sample.gateway_latency_p95_ms = Some(value * 1000.0),
            Some(SERVICE_LATENCY_P95) => {
                let service = series
                    .metric
                    .get("service")
                    .and_then(|service| service.parse::<Service>().ok());
                if let Some(service) = service {
                    sample
                        .service_latency_p95_ms
                        .insert(service, value * 1000.0);
                }
            }
            _ => {}
        }
    }

    if sample.gateway_error_rate.is_none() {
        return Err(SloError::NoReading);
    }
    Ok(sample)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axum::extract::{Query, State};
    use axum::http::StatusCode;
    use axum::routing::get;
    use axum::Router;
    use common::{Service, SloSample, Timestamp};
    use serde_json::{json, Value};
    use url::Url;

    use super::{
        calm, decode, failing, FakeSlo, GreenStreak, PrometheusSlo, SloError, SloSource,
        SloThresholds, QUERY,
    };

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_timestamp(1_796_654_700 + seconds, 0).unwrap()
    }

    fn matrix(series: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "status": "success",
            "data": { "resultType": "matrix", "result": series }
        }))
        .unwrap()
    }

    fn series(name: &str, values: &[&str]) -> Value {
        let values: Vec<Value> = values
            .iter()
            .enumerate()
            .map(|(index, value)| json!([1_796_654_700.0 + index as f64, value]))
            .collect();
        json!({ "metric": { "__name__": name }, "values": values })
    }

    fn per_service(service: &str, value: &str) -> Value {
        json!({
            "metric": { "__name__": "slo:service_latency_p95:30s", "service": service },
            "values": [[1_796_654_700.0, value]]
        })
    }

    // --- Green -------------------------------------------------------------

    #[test]
    fn calm_traffic_is_green_and_failures_are_not() {
        let thresholds = SloThresholds::default();

        assert!(thresholds.is_green(&calm()));
        assert!(!thresholds.is_green(&failing()));
    }

    #[test]
    fn green_is_both_values_at_most_their_threshold() {
        let thresholds = SloThresholds::default();
        let sample = |error_rate, p95| SloSample {
            gateway_error_rate: error_rate,
            gateway_latency_p95_ms: p95,
            service_latency_p95_ms: BTreeMap::new(),
        };

        assert!(thresholds.is_green(&sample(Some(0.01), Some(150.0))));
        assert!(!thresholds.is_green(&sample(Some(0.0101), Some(69.0))));
        assert!(!thresholds.is_green(&sample(Some(0.0), Some(150.1))));
    }

    #[test]
    fn a_missing_or_invalid_value_is_never_green() {
        let thresholds = SloThresholds::default();
        let sample = |error_rate, p95| SloSample {
            gateway_error_rate: error_rate,
            gateway_latency_p95_ms: p95,
            service_latency_p95_ms: BTreeMap::new(),
        };

        // "Nothing served": the error rate reads 1 and the p95 is absent.
        assert!(!thresholds.is_green(&sample(Some(1.0), None)));
        assert!(!thresholds.is_green(&sample(Some(0.0), None)));
        assert!(!thresholds.is_green(&sample(None, Some(69.0))));
        assert!(!thresholds.is_green(&sample(Some(f64::NAN), Some(69.0))));
        assert!(!thresholds.is_green(&sample(Some(0.0), Some(f64::NAN))));
        assert!(!thresholds.is_green_reading(&Err(SloError::NoReading)));
        assert!(thresholds.is_green_reading(&Ok(calm())));
    }

    #[test]
    fn the_default_thresholds_are_the_ones_the_rules_propose() {
        let thresholds = SloThresholds::default();

        assert!((thresholds.max_error_rate - 0.01).abs() < f64::EPSILON);
        assert!((thresholds.max_latency_p95_ms - 150.0).abs() < f64::EPSILON);
    }

    // --- Streak ------------------------------------------------------------

    #[test]
    fn a_streak_starts_with_the_first_green_reading() {
        let mut streak = GreenStreak::default();

        streak.observe(at(0), false);
        assert_eq!(streak.since(), None);
        streak.observe(at(2), true);
        streak.observe(at(4), true);

        assert_eq!(streak.since(), Some(at(2)));
        assert!(!streak.reached(at(11), Duration::from_secs(10)));
        assert!(streak.reached(at(12), Duration::from_secs(10)));
    }

    #[test]
    fn a_reading_that_is_not_green_ends_the_streak() {
        let mut streak = GreenStreak::default();
        streak.observe(at(0), true);
        streak.observe(at(58), false);
        streak.observe(at(60), true);

        assert!(!streak.reached(at(60), Duration::from_secs(60)));
        assert!(streak.reached(at(120), Duration::from_secs(60)));
    }

    #[test]
    fn no_streak_reaches_anything() {
        assert!(!GreenStreak::default().reached(at(1_000), Duration::ZERO));
    }

    // --- Fake --------------------------------------------------------------

    #[tokio::test]
    async fn the_fake_returns_what_was_set_and_counts_the_reads() {
        let slo = FakeSlo::green();

        assert_eq!(slo.read().await, Ok(calm()));
        slo.set_red();
        assert_eq!(slo.read().await, Ok(failing()));
        slo.set(Err(SloError::NoReading));
        assert_eq!(slo.read().await, Err(SloError::NoReading));
        assert_eq!(slo.reads(), 3);
    }

    // --- Decoding ----------------------------------------------------------

    #[test]
    fn a_calm_answer_is_decoded_in_milliseconds() {
        let body = matrix(json!([
            series("slo:gateway_error_rate:30s", &["0"]),
            series("slo:gateway_latency_p95:30s", &["0.0695", "0.069"]),
            per_service("gateway", "0.069"),
            per_service("tasks", "0.066"),
            per_service("notifier", "0.07375"),
        ]));

        let sample = decode(&body).unwrap();

        assert_eq!(sample.gateway_error_rate, Some(0.0));
        let p95 = sample.gateway_latency_p95_ms.unwrap();
        assert!((p95 - 69.0).abs() < 1e-9, "{p95}");
        assert_eq!(sample.service_latency_p95_ms.len(), 3);
        let notifier = sample.service_latency_p95_ms[&Service::Notifier];
        assert!((notifier - 73.75).abs() < 1e-9, "{notifier}");
    }

    #[test]
    fn the_newest_sample_of_a_series_counts() {
        let body = matrix(json!([series(
            "slo:gateway_error_rate:30s",
            &["0", "0.2", "1"]
        )]));

        assert_eq!(decode(&body).unwrap().gateway_error_rate, Some(1.0));
    }

    #[test]
    fn nothing_served_reads_an_error_rate_of_one_and_no_percentile() {
        let body = matrix(json!([series("slo:gateway_error_rate:30s", &["1"])]));

        let sample = decode(&body).unwrap();

        assert_eq!(sample.gateway_error_rate, Some(1.0));
        assert_eq!(sample.gateway_latency_p95_ms, None);
        assert!(sample.service_latency_p95_ms.is_empty());
        assert!(!SloThresholds::default().is_green(&sample));
    }

    #[test]
    fn without_an_error_rate_there_is_no_reading() {
        let body = matrix(json!([series("slo:gateway_latency_p95:30s", &["0.069"])]));

        assert_eq!(decode(&body), Err(SloError::NoReading));
        assert_eq!(decode(&matrix(json!([]))), Err(SloError::NoReading));
    }

    #[test]
    fn values_that_are_not_finite_numbers_are_missing() {
        let body = matrix(json!([
            series("slo:gateway_error_rate:30s", &["NaN"]),
            series("slo:gateway_latency_p95:30s", &["+Inf"]),
        ]));

        assert_eq!(decode(&body), Err(SloError::NoReading));
    }

    #[test]
    fn unknown_series_and_services_are_ignored() {
        let body = matrix(json!([
            series("slo:gateway_error_rate:30s", &["0"]),
            series("up", &["1"]),
            per_service("postgres", "0.5"),
        ]));

        let sample = decode(&body).unwrap();

        assert!(sample.service_latency_p95_ms.is_empty());
    }

    #[test]
    fn an_instant_vector_is_read_too() {
        let body = serde_json::to_vec(&json!({
            "status": "success",
            "data": {
                "resultType": "vector",
                "result": [{ "metric": { "__name__": "slo:gateway_error_rate:30s" }, "value": [1.0, "0.5"] }]
            }
        }))
        .unwrap();

        assert_eq!(decode(&body).unwrap().gateway_error_rate, Some(0.5));
    }

    #[test]
    fn an_error_answer_or_a_body_of_another_shape_is_refused() {
        let error = json!({ "status": "error", "errorType": "bad_data", "error": "parse error" });

        assert_eq!(
            decode(&serde_json::to_vec(&error).unwrap()),
            Err(SloError::Refused("parse error".to_owned()))
        );
        assert!(matches!(decode(b"<html>"), Err(SloError::Malformed(_))));
        assert!(matches!(
            decode(br#"{"status":"success"}"#),
            Err(SloError::Malformed(_))
        ));
    }

    // --- Against a local fake Prometheus ------------------------------------

    /// What the fake Prometheus answers, and the queries it received.
    #[derive(Clone)]
    struct Prometheus {
        answer: Arc<Mutex<(StatusCode, Vec<u8>)>>,
        queries: Arc<Mutex<Vec<String>>>,
    }

    async fn prometheus(status: StatusCode, body: Vec<u8>) -> (Url, Prometheus) {
        let fake = Prometheus {
            answer: Arc::new(Mutex::new((status, body))),
            queries: Arc::new(Mutex::new(Vec::new())),
        };
        let app = Router::new()
            .route(
                "/prefix/api/v1/query",
                get(
                    |State(fake): State<Prometheus>,
                     Query(query): Query<BTreeMap<String, String>>| async move {
                        fake.queries
                            .lock()
                            .unwrap()
                            .push(query.get("query").cloned().unwrap_or_default());
                        fake.answer.lock().unwrap().clone()
                    },
                ),
            )
            .with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}/prefix/").parse().unwrap(), fake)
    }

    #[tokio::test]
    async fn a_reading_is_one_instant_query_of_the_three_series() {
        let body = matrix(json!([
            series("slo:gateway_error_rate:30s", &["0"]),
            series("slo:gateway_latency_p95:30s", &["0.069"]),
        ]));
        let (url, fake) = prometheus(StatusCode::OK, body).await;
        let slo = PrometheusSlo::new(&url).unwrap();

        let sample = slo.read().await.unwrap();

        assert_eq!(sample.gateway_error_rate, Some(0.0));
        assert_eq!(*fake.queries.lock().unwrap(), [QUERY]);
    }

    #[tokio::test]
    async fn a_refused_query_is_no_reading() {
        let body = serde_json::to_vec(&json!({
            "status": "error", "errorType": "timeout", "error": "query timed out"
        }))
        .unwrap();
        let (url, _) = prometheus(StatusCode::SERVICE_UNAVAILABLE, body).await;
        let slo = PrometheusSlo::new(&url).unwrap();

        assert_eq!(
            slo.read().await,
            Err(SloError::Refused("query timed out".to_owned()))
        );
    }

    #[tokio::test]
    async fn an_error_status_without_a_json_body_is_refused_with_the_status() {
        let (url, _) = prometheus(StatusCode::BAD_GATEWAY, b"bad gateway".to_vec()).await;
        let slo = PrometheusSlo::new(&url).unwrap();

        assert_eq!(
            slo.read().await,
            Err(SloError::Refused("HTTP 502".to_owned()))
        );
    }

    #[tokio::test]
    async fn rules_that_are_not_loaded_give_no_reading() {
        let (url, _) = prometheus(StatusCode::OK, matrix(json!([]))).await;
        let slo = PrometheusSlo::new(&url).unwrap();

        assert_eq!(slo.read().await, Err(SloError::NoReading));
    }

    #[tokio::test]
    async fn an_unreachable_prometheus_gives_no_reading() {
        // A port that was free a moment ago: the connection is refused.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url: Url = format!("http://127.0.0.1:{port}").parse().unwrap();
        let slo = PrometheusSlo::new(&url).unwrap();

        let error = slo.read().await.unwrap_err();

        assert!(matches!(error, SloError::Unreachable(_)), "{error:?}");
        assert!(!error.to_string().contains("127.0.0.1"), "{error}");
    }
}
