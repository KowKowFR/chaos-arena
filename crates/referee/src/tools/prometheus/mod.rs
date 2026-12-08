//! The referee's access to Prometheus: instant queries.
//!
//! Everything goes through the [`Prometheus`] trait:
//!
//! - [`HttpPrometheus`] is the real client, on `reqwest`, for the
//!   `/api/v1/query` endpoint of the Prometheus HTTP API.
//! - [`FakePrometheus`] answers from a script, for tests.
//!
//! The client is general: Blue's `promql` tool uses it, and so can the round
//! engine to read the SLO series ([`QueryResult::single_value`] for
//! `slo:gateway_error_rate:30s`, [`QueryResult::values_by`] for
//! `slo:service_latency_p95:30s`).
//!
//! # Limits
//!
//! Prometheus in the cluster stops a query after 30 s or 5 million samples
//! (`arena-deploy`, `platform/kube-prometheus-stack`). The client tightens
//! both for every query it sends:
//!
//! - an evaluation timeout ([`HttpPrometheus::DEFAULT_TIMEOUT`], 10 s), sent
//!   as the `timeout` parameter so that Prometheus itself abandons the
//!   query, and enforced on the HTTP request with a small margin;
//! - at most [`HttpPrometheus::MAX_SERIES`] series, sent as the `limit`
//!   parameter (Prometheus 3); a longer answer is cut by the client too and
//!   flagged with [`QueryResult::truncated`];
//! - at most [`HttpPrometheus::MAX_ANSWER_BYTES`] of answer, read in chunks:
//!   a larger answer is [`PrometheusError::TooLarge`], not an allocation.

mod fake;
mod http;
mod wire;

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use thiserror::Error;

pub use self::fake::FakePrometheus;
pub use self::http::HttpPrometheus;

/// What the referee can ask Prometheus.
#[async_trait]
pub trait Prometheus: Send + Sync {
    /// Evaluates `query` at the current time of Prometheus: an instant
    /// query.
    async fn query(&self, query: &str) -> Result<QueryResult, PrometheusError>;
}

/// The labels of a series, sorted by name. The metric name, when the
/// series has one, is the label `__name__`.
pub type Labels = BTreeMap<String, String>;

/// The answer to an instant query.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct QueryResult {
    /// The value of the expression.
    pub data: QueryData,
    /// Warnings Prometheus attached to the answer, for example about data
    /// it could not read. The data is still complete as far as it knows.
    pub warnings: Vec<String>,
    /// Information-level remarks about the query, for example a `rate` over
    /// a metric that does not look like a counter.
    pub infos: Vec<String>,
    /// Whether Prometheus had more series than the client reads: `data`
    /// then holds only the first ones.
    pub truncated: bool,
}

/// The value of a PromQL expression, by result type.
#[derive(Debug, Clone, PartialEq)]
pub enum QueryData {
    /// An instant vector: one sample per series.
    Vector(Vec<Sample>),
    /// A range vector: the samples of each series over a window, oldest
    /// first. An instant query returns one for a range selector such as
    /// `up[1m]`.
    Matrix(Vec<RangeSeries>),
    /// A single number.
    Scalar(f64),
    /// A string literal.
    String(String),
}

impl Default for QueryData {
    fn default() -> Self {
        Self::Vector(Vec::new())
    }
}

/// One series of an instant vector.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Its labels.
    pub labels: Labels,
    /// Its value at the evaluation time.
    pub value: SampleValue,
}

/// The value of a sample: a number, or a native histogram.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SampleValue {
    /// A float, possibly `NaN` or infinite.
    Float(f64),
    /// A native histogram, summed up by its count and sum (its buckets are
    /// not kept).
    Histogram {
        /// Number of observations.
        count: f64,
        /// Sum of the observations.
        sum: f64,
    },
}

/// One series of a range vector.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeSeries {
    /// Its labels.
    pub labels: Labels,
    /// Its samples, oldest first.
    pub points: Vec<Point>,
}

/// One sample of a range vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// When, in seconds since the Unix epoch.
    pub at: f64,
    /// The value.
    pub value: SampleValue,
}

impl Sample {
    /// A float sample with the given labels, for scripts and tests.
    #[must_use]
    pub fn float(labels: &[(&str, &str)], value: f64) -> Self {
        Self {
            labels: labels
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            value: SampleValue::Float(value),
        }
    }
}

impl QueryResult {
    /// An instant vector made of `samples`, without warnings.
    #[must_use]
    pub fn vector(samples: Vec<Sample>) -> Self {
        Self {
            data: QueryData::Vector(samples),
            ..Self::default()
        }
    }

    /// A scalar, without warnings.
    #[must_use]
    pub fn scalar(value: f64) -> Self {
        Self {
            data: QueryData::Scalar(value),
            ..Self::default()
        }
    }

    /// The number an expression that yields one number evaluates to: the
    /// scalar, or the value of the only float sample of the vector.
    ///
    /// `None` when there is no such number: an empty vector (a series with
    /// no value, e.g. a service without pods), several samples, a `NaN`, a
    /// histogram, a matrix or a string. This is how an SLO series is read.
    #[must_use]
    pub fn single_value(&self) -> Option<f64> {
        let value = match &self.data {
            QueryData::Scalar(value) => *value,
            QueryData::Vector(samples) => match samples.as_slice() {
                [Sample {
                    value: SampleValue::Float(value),
                    ..
                }] => *value,
                _ => return None,
            },
            QueryData::Matrix(_) | QueryData::String(_) => return None,
        };
        (!value.is_nan()).then_some(value)
    }

    /// The float value of each sample of the vector, by the value of its
    /// label `label`: for `slo:service_latency_p95:30s` and `service`, the
    /// p95 of each service that has one.
    ///
    /// Samples without the label, histograms and `NaN` values are left out;
    /// anything but a vector gives an empty map.
    #[must_use]
    pub fn values_by(&self, label: &str) -> BTreeMap<String, f64> {
        let QueryData::Vector(samples) = &self.data else {
            return BTreeMap::new();
        };
        samples
            .iter()
            .filter_map(|sample| match sample.value {
                SampleValue::Float(value) if !value.is_nan() => {
                    Some((sample.labels.get(label)?.clone(), value))
                }
                _ => None,
            })
            .collect()
    }
}

/// Why a query got no answer.
///
/// The messages never contain the address of Prometheus.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PrometheusError {
    /// Prometheus refused or failed the query: `bad_data` for an invalid
    /// expression, `execution` for one that cannot be evaluated, `timeout`
    /// or `canceled` for one stopped on the way, ...
    #[error("{error_type}: {message}")]
    Query {
        /// The `errorType` of the answer.
        error_type: String,
        /// The `error` of the answer, as Prometheus wrote it.
        message: String,
    },
    /// No complete answer within the time allowed.
    #[error("no answer from Prometheus within {} s", .0.as_secs_f64())]
    Timeout(Duration),
    /// Prometheus could not be reached, or the connection broke.
    #[error("cannot reach Prometheus: {0}")]
    Unreachable(String),
    /// The answer is larger than the client reads.
    #[error("the answer is larger than {limit} bytes: ask for fewer series or a shorter range")]
    TooLarge {
        /// The most the client reads, in bytes.
        limit: usize,
    },
    /// An HTTP error that is not an answer of the query API (a proxy, a
    /// wrong base URL).
    #[error("Prometheus answered HTTP {status}: {body}")]
    Status {
        /// The HTTP status code.
        status: u16,
        /// The start of the body.
        body: String,
    },
    /// An answer that does not follow the query API.
    #[error("unexpected answer from Prometheus: {0}")]
    Malformed(String),
    /// The client cannot be built from its configuration.
    #[error("invalid Prometheus client configuration: {0}")]
    Config(String),
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{PrometheusError, QueryData, QueryResult, RangeSeries, Sample, SampleValue};

    fn histogram() -> SampleValue {
        SampleValue::Histogram {
            count: 3.0,
            sum: 1.5,
        }
    }

    #[test]
    fn single_value_reads_a_scalar_or_a_lone_float_sample() {
        assert_eq!(QueryResult::scalar(0.25).single_value(), Some(0.25));
        assert_eq!(
            QueryResult::vector(vec![Sample::float(&[], 0.041)]).single_value(),
            Some(0.041)
        );
        assert_eq!(
            QueryResult::vector(vec![Sample::float(&[("service", "tasks")], 1.0)]).single_value(),
            Some(1.0)
        );
    }

    #[test]
    fn single_value_is_none_without_a_single_number() {
        let two = QueryResult::vector(vec![Sample::float(&[], 1.0), Sample::float(&[], 2.0)]);
        let histogram = QueryResult::vector(vec![Sample {
            labels: Default::default(),
            value: histogram(),
        }]);
        let matrix = QueryResult {
            data: QueryData::Matrix(vec![RangeSeries {
                labels: Default::default(),
                points: vec![],
            }]),
            ..QueryResult::default()
        };
        let string = QueryResult {
            data: QueryData::String("text".to_owned()),
            ..QueryResult::default()
        };

        assert_eq!(QueryResult::vector(vec![]).single_value(), None);
        assert_eq!(two.single_value(), None);
        assert_eq!(histogram.single_value(), None);
        assert_eq!(matrix.single_value(), None);
        assert_eq!(string.single_value(), None);
        assert_eq!(QueryResult::scalar(f64::NAN).single_value(), None);
        assert_eq!(
            QueryResult::vector(vec![Sample::float(&[], f64::NAN)]).single_value(),
            None
        );
    }

    #[test]
    fn values_by_keys_the_samples_by_a_label() {
        let result = QueryResult::vector(vec![
            Sample::float(&[("service", "gateway")], 0.66),
            Sample::float(&[("service", "tasks")], 0.64),
            Sample::float(&[("service", "notifier")], f64::NAN),
            Sample::float(&[("job", "tasks")], 0.1),
            Sample {
                labels: [("service".to_owned(), "other".to_owned())].into(),
                value: histogram(),
            },
        ]);

        let values = result.values_by("service");

        assert_eq!(
            values.into_iter().collect::<Vec<_>>(),
            [("gateway".to_owned(), 0.66), ("tasks".to_owned(), 0.64)]
        );
        assert!(QueryResult::scalar(1.0).values_by("service").is_empty());
    }

    #[test]
    fn a_default_result_is_an_empty_vector() {
        let result = QueryResult::default();

        assert_eq!(result.data, QueryData::Vector(vec![]));
        assert!(!result.truncated);
    }

    #[test]
    fn errors_are_readable() {
        let cases = [
            (
                PrometheusError::Query {
                    error_type: "bad_data".to_owned(),
                    message: "1:5: parse error: unexpected end of input".to_owned(),
                },
                "bad_data: 1:5: parse error: unexpected end of input",
            ),
            (
                PrometheusError::Timeout(Duration::from_millis(10_500)),
                "no answer from Prometheus within 10.5 s",
            ),
            (
                PrometheusError::Unreachable("connection refused".to_owned()),
                "cannot reach Prometheus: connection refused",
            ),
            (
                PrometheusError::TooLarge { limit: 8 },
                "the answer is larger than 8 bytes: ask for fewer series or a shorter range",
            ),
            (
                PrometheusError::Status {
                    status: 502,
                    body: "Bad Gateway".to_owned(),
                },
                "Prometheus answered HTTP 502: Bad Gateway",
            ),
            (
                PrometheusError::Malformed("missing data".to_owned()),
                "unexpected answer from Prometheus: missing data",
            ),
            (
                PrometheusError::Config("not a URL".to_owned()),
                "invalid Prometheus client configuration: not a URL",
            ),
        ];

        for (error, message) in cases {
            assert_eq!(error.to_string(), message);
        }
    }
}
