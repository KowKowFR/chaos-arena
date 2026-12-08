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
//! [`SloThresholds::health`] says the same with the two other cases the
//! scoring needs ([`crate::scoring`]): red (a value above its threshold, or
//! nothing served) and a sample that says nothing. The state machine and the
//! score read one rule, with the same thresholds.
//!
//! # Prometheus
//!
//! [`PrometheusSlo`] sends its one query through the client of the tools
//! ([`Prometheus`], shared with Blue's `promql` tool) and only decodes the
//! answer ([`decode`]). The referee gives it a client of its own with a
//! short evaluation timeout ([`QUERY_TIMEOUT`]), so that a reading never
//! waits behind the 10 s a query of Blue may take.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use common::{Service, SloSample, Timestamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::tools::prometheus::{
    Labels, Prometheus, PrometheusError, QueryData, QueryResult, SampleValue,
};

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

/// The evaluation timeout of a reading, for the client the referee gives
/// [`PrometheusSlo`] (`HttpPrometheus::with_timeout`). The client adds its
/// transport margin: a reading that does not answer delays the next one,
/// due 2 s later, by a few seconds at most.
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(1);

/// Why there is no reading of the SLOs.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SloError {
    /// Prometheus did not answer the query: unreachable, too slow, or it
    /// refused it.
    #[error(transparent)]
    Prometheus(#[from] PrometheusError),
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

/// What one sample of the SLO series says about the target application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SloHealth {
    /// The gateway error rate and the gateway latency are both measured, and
    /// both at most their thresholds.
    Green,
    /// A value above its threshold, or nothing served: an error rate without
    /// a latency.
    Red,
    /// The sample has no error rate, or a value that is not a number: it
    /// says nothing about the game, neither green nor red.
    NoReading,
}

/// The thresholds of green. Provisional; see the module documentation.
///
/// Stored with each tournament among its scoring rules, as
/// `{ "max_error_rate": 0.01, "max_latency_p95_ms": 150.0 }`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
        self.health(sample) == SloHealth::Green
    }

    /// What `sample` says: green exactly when [`is_green`](Self::is_green);
    /// otherwise red, or no reading when the error rate is missing or a
    /// value is not a number. Only the two gateway series count.
    #[must_use]
    pub fn health(&self, sample: &SloSample) -> SloHealth {
        let not_a_number = |value: Option<f64>| value.is_some_and(f64::is_nan);
        let error_rate = sample.gateway_error_rate;
        let latency = sample.gateway_latency_p95_ms;
        if error_rate.is_none() || not_a_number(error_rate) || not_a_number(latency) {
            return SloHealth::NoReading;
        }

        let within = |value: Option<f64>, max: f64| {
            value.is_some_and(|value| value.is_finite() && value <= max)
        };
        if within(error_rate, self.max_error_rate) && within(latency, self.max_latency_p95_ms) {
            SloHealth::Green
        } else {
            SloHealth::Red
        }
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

/// [`SloSource`] on Prometheus: one instant query per reading ([`QUERY`]),
/// sent through the client of the tools, and decoded by [`decode`].
#[derive(Clone)]
pub struct PrometheusSlo {
    prometheus: Arc<dyn Prometheus>,
}

impl PrometheusSlo {
    /// A reader that queries `prometheus`: in the referee, an
    /// `HttpPrometheus` with the evaluation timeout [`QUERY_TIMEOUT`].
    #[must_use]
    pub fn new(prometheus: Arc<dyn Prometheus>) -> Self {
        Self { prometheus }
    }
}

#[async_trait]
impl SloSource for PrometheusSlo {
    async fn read(&self) -> Result<SloSample, SloError> {
        let answer = self.prometheus.query(QUERY).await?;
        decode(&answer)
    }
}

/// Reads the answer to [`QUERY`].
///
/// The newest sample of each series counts: the error rate as it is, the
/// percentiles in milliseconds, a series without a sample or with a value
/// that is not a finite number as missing. A per-service series whose
/// `service` is not one of the three is ignored. An instant vector is read
/// the same way, one sample per series.
///
/// # Errors
///
/// [`SloError::NoReading`] when the error rate has no value.
pub fn decode(answer: &QueryResult) -> Result<SloSample, SloError> {
    let newest: Vec<(&Labels, Option<f64>)> = match &answer.data {
        QueryData::Matrix(series) => series
            .iter()
            .map(|series| {
                let value = series.points.last().and_then(|point| finite(point.value));
                (&series.labels, value)
            })
            .collect(),
        QueryData::Vector(samples) => samples
            .iter()
            .map(|sample| (&sample.labels, finite(sample.value)))
            .collect(),
        QueryData::Scalar(_) | QueryData::String(_) => Vec::new(),
    };

    let mut sample = SloSample::default();
    for (labels, value) in newest {
        let Some(value) = value else {
            continue;
        };
        match labels.get("__name__").map(String::as_str) {
            Some(ERROR_RATE) => sample.gateway_error_rate = Some(value),
            Some(LATENCY_P95) => sample.gateway_latency_p95_ms = Some(value * 1000.0),
            Some(SERVICE_LATENCY_P95) => {
                let service = labels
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

/// The value of a sample, when it is a finite number.
fn finite(value: SampleValue) -> Option<f64> {
    match value {
        SampleValue::Float(value) if value.is_finite() => Some(value),
        SampleValue::Float(_) | SampleValue::Histogram { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::Duration;

    use common::{Service, SloSample, Timestamp};
    use serde_json::json;
    use url::Url;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{
        calm, decode, failing, FakeSlo, GreenStreak, PrometheusSlo, SloError, SloSource,
        SloThresholds, QUERY, QUERY_TIMEOUT,
    };
    use crate::tools::prometheus::{
        FakePrometheus, HttpPrometheus, Labels, Point, PrometheusError, QueryData, QueryResult,
        RangeSeries, Sample, SampleValue,
    };

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_timestamp(1_796_654_700 + seconds, 0).unwrap()
    }

    fn labels(pairs: &[(&str, &str)]) -> Labels {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    /// A series of the matrix of [`QUERY`], with its samples oldest first.
    fn series(name: &str, values: &[f64]) -> RangeSeries {
        RangeSeries {
            labels: labels(&[("__name__", name)]),
            points: values
                .iter()
                .enumerate()
                .map(|(index, value)| Point {
                    at: 1_796_654_700.0 + index as f64,
                    value: SampleValue::Float(*value),
                })
                .collect(),
        }
    }

    fn per_service(service: &str, value: f64) -> RangeSeries {
        RangeSeries {
            labels: labels(&[
                ("__name__", "slo:service_latency_p95:30s"),
                ("service", service),
            ]),
            points: vec![Point {
                at: 1_796_654_700.0,
                value: SampleValue::Float(value),
            }],
        }
    }

    fn matrix(series: Vec<RangeSeries>) -> QueryResult {
        QueryResult {
            data: QueryData::Matrix(series),
            ..QueryResult::default()
        }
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
    fn health_of_each_kind_of_sample() {
        use super::SloHealth::{Green, NoReading, Red};

        let thresholds = SloThresholds::default();
        let sample = |error_rate, p95| SloSample {
            gateway_error_rate: error_rate,
            gateway_latency_p95_ms: p95,
            service_latency_p95_ms: BTreeMap::new(),
        };
        // The cases of the recording rules' README, with the default
        // thresholds: an error rate above 0.01 or a p95 above 150 ms is red.
        let table = [
            ("calm traffic", Some(0.0), Some(69.0), Green),
            ("at both thresholds", Some(0.01), Some(150.0), Green),
            ("errors just above", Some(0.0101), Some(69.0), Red),
            ("latency just above", Some(0.0), Some(150.1), Red),
            ("creates failing, fast", Some(0.2), Some(4.7), Red),
            ("every request failed, measured", Some(1.0), Some(2.0), Red),
            ("nothing served", Some(1.0), None, Red),
            ("latency missing alone", Some(0.0), None, Red),
            ("infinite latency", Some(0.0), Some(f64::INFINITY), Red),
            ("infinite error rate", Some(f64::INFINITY), Some(69.0), Red),
            (
                "negative infinity",
                Some(f64::NEG_INFINITY),
                Some(69.0),
                Red,
            ),
            ("no error rate", None, None, NoReading),
            ("no error rate, a latency", None, Some(69.0), NoReading),
            (
                "error rate not a number",
                Some(f64::NAN),
                Some(69.0),
                NoReading,
            ),
            ("latency not a number", Some(0.0), Some(f64::NAN), NoReading),
        ];

        for (case, error_rate, p95, health) in table {
            let sample = sample(error_rate, p95);

            assert_eq!(thresholds.health(&sample), health, "{case}");
            assert_eq!(thresholds.is_green(&sample), health == Green, "{case}");
        }
        assert_eq!(thresholds.health(&calm()), Green);
        assert_eq!(thresholds.health(&failing()), Red);
    }

    #[test]
    fn health_follows_the_thresholds() {
        let strict = SloThresholds {
            max_error_rate: 0.001,
            max_latency_p95_ms: 50.0,
        };

        assert_eq!(strict.health(&calm()), super::SloHealth::Red);
        let quick = SloSample {
            gateway_latency_p95_ms: Some(49.0),
            ..calm()
        };
        assert_eq!(strict.health(&quick), super::SloHealth::Green);
    }

    #[test]
    fn thresholds_are_stored_as_json() {
        let thresholds = SloThresholds::default();
        let stored = serde_json::to_value(thresholds).unwrap();

        assert_eq!(
            stored,
            json!({ "max_error_rate": 0.01, "max_latency_p95_ms": 150.0 })
        );
        assert_eq!(
            serde_json::from_value::<SloThresholds>(stored).unwrap(),
            thresholds
        );
        assert!(serde_json::from_value::<SloThresholds>(json!({ "max_error": 0.02 })).is_err());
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
        let answer = matrix(vec![
            series("slo:gateway_error_rate:30s", &[0.0]),
            series("slo:gateway_latency_p95:30s", &[0.0695, 0.069]),
            per_service("gateway", 0.069),
            per_service("tasks", 0.066),
            per_service("notifier", 0.073_75),
        ]);

        let sample = decode(&answer).unwrap();

        assert_eq!(sample.gateway_error_rate, Some(0.0));
        let p95 = sample.gateway_latency_p95_ms.unwrap();
        assert!((p95 - 69.0).abs() < 1e-9, "{p95}");
        assert_eq!(sample.service_latency_p95_ms.len(), 3);
        let notifier = sample.service_latency_p95_ms[&Service::Notifier];
        assert!((notifier - 73.75).abs() < 1e-9, "{notifier}");
    }

    #[test]
    fn the_newest_sample_of_a_series_counts() {
        let answer = matrix(vec![series("slo:gateway_error_rate:30s", &[0.0, 0.2, 1.0])]);

        assert_eq!(decode(&answer).unwrap().gateway_error_rate, Some(1.0));
    }

    #[test]
    fn nothing_served_reads_an_error_rate_of_one_and_no_percentile() {
        let answer = matrix(vec![series("slo:gateway_error_rate:30s", &[1.0])]);

        let sample = decode(&answer).unwrap();

        assert_eq!(sample.gateway_error_rate, Some(1.0));
        assert_eq!(sample.gateway_latency_p95_ms, None);
        assert!(sample.service_latency_p95_ms.is_empty());
        assert!(!SloThresholds::default().is_green(&sample));
    }

    #[test]
    fn without_an_error_rate_there_is_no_reading() {
        let only_latency = matrix(vec![series("slo:gateway_latency_p95:30s", &[0.069])]);
        let stopped = matrix(vec![series("slo:gateway_error_rate:30s", &[])]);

        assert_eq!(decode(&only_latency), Err(SloError::NoReading));
        assert_eq!(decode(&stopped), Err(SloError::NoReading));
        assert_eq!(decode(&matrix(vec![])), Err(SloError::NoReading));
        assert_eq!(decode(&QueryResult::scalar(0.0)), Err(SloError::NoReading));
    }

    #[test]
    fn values_that_are_not_finite_numbers_are_missing() {
        let answer = matrix(vec![
            series("slo:gateway_error_rate:30s", &[f64::NAN]),
            series("slo:gateway_latency_p95:30s", &[f64::INFINITY]),
        ]);
        let histogram = matrix(vec![RangeSeries {
            labels: labels(&[("__name__", "slo:gateway_error_rate:30s")]),
            points: vec![Point {
                at: 1.0,
                value: SampleValue::Histogram {
                    count: 3.0,
                    sum: 1.5,
                },
            }],
        }]);

        assert_eq!(decode(&answer), Err(SloError::NoReading));
        assert_eq!(decode(&histogram), Err(SloError::NoReading));
    }

    #[test]
    fn unknown_series_and_services_are_ignored() {
        let answer = matrix(vec![
            series("slo:gateway_error_rate:30s", &[0.0]),
            series("up", &[1.0]),
            per_service("postgres", 0.5),
        ]);

        let sample = decode(&answer).unwrap();

        assert!(sample.service_latency_p95_ms.is_empty());
    }

    #[test]
    fn an_instant_vector_is_read_too() {
        let answer = QueryResult::vector(vec![Sample::float(
            &[("__name__", "slo:gateway_error_rate:30s")],
            0.5,
        )]);

        assert_eq!(decode(&answer).unwrap().gateway_error_rate, Some(0.5));
    }

    // --- The reader --------------------------------------------------------------

    #[tokio::test]
    async fn a_reading_is_one_query_of_the_three_series() {
        let prometheus = Arc::new(FakePrometheus::new());
        prometheus.answer(
            QUERY,
            matrix(vec![
                series("slo:gateway_error_rate:30s", &[0.0]),
                series("slo:gateway_latency_p95:30s", &[0.069]),
            ]),
        );
        let slo = PrometheusSlo::new(prometheus.clone());

        let sample = slo.read().await.unwrap();

        assert_eq!(sample.gateway_error_rate, Some(0.0));
        assert_eq!(prometheus.queries(), [QUERY]);
    }

    #[tokio::test]
    async fn a_query_prometheus_does_not_answer_is_no_reading() {
        let prometheus = Arc::new(FakePrometheus::new());
        let failure = PrometheusError::Unreachable("connection refused".to_owned());
        prometheus.fail_next(failure.clone());
        let slo = PrometheusSlo::new(prometheus);

        let error = slo.read().await.unwrap_err();

        assert_eq!(error, SloError::Prometheus(failure));
        assert_eq!(
            error.to_string(),
            "cannot reach Prometheus: connection refused"
        );
    }

    #[tokio::test]
    async fn rules_that_are_not_loaded_give_no_reading() {
        // An unknown series is an empty answer, not an error.
        let slo = PrometheusSlo::new(Arc::new(FakePrometheus::new()));

        assert_eq!(slo.read().await, Err(SloError::NoReading));
    }

    #[tokio::test]
    async fn a_reading_over_http_sends_the_query_and_decodes_the_matrix() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/query"))
            .and(body_string_contains("query=%7B__name__%3D%7E%22slo%3A"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "success",
                "data": {
                    "resultType": "matrix",
                    "result": [
                        {
                            "metric": { "__name__": "slo:gateway_error_rate:30s" },
                            "values": [[1796654700.0, "0.002"], [1796654701.0, "0"]]
                        },
                        {
                            "metric": { "__name__": "slo:gateway_latency_p95:30s" },
                            "values": [[1796654701.0, "0.069"]]
                        },
                        {
                            "metric": { "__name__": "slo:service_latency_p95:30s", "service": "tasks" },
                            "values": [[1796654701.0, "NaN"]]
                        }
                    ]
                }
            })))
            .expect(1)
            .mount(&server)
            .await;
        let url: Url = server.uri().parse().unwrap();
        let client = HttpPrometheus::new(&url)
            .unwrap()
            .with_timeout(QUERY_TIMEOUT);
        let slo = PrometheusSlo::new(Arc::new(client));

        let sample = slo.read().await.unwrap();

        assert_eq!(
            sample,
            SloSample {
                gateway_error_rate: Some(0.0),
                gateway_latency_p95_ms: Some(69.0),
                service_latency_p95_ms: BTreeMap::new(),
            }
        );
        assert!(SloThresholds::default().is_green(&sample));
    }

    #[test]
    fn a_reading_waits_less_than_the_time_between_two() {
        assert!(QUERY_TIMEOUT < Duration::from_secs(2));
    }
}
