//! An in-memory [`Prometheus`] for tests.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;

use super::{Prometheus, PrometheusError, QueryResult};

/// A [`Prometheus`] that answers from a script and records the queries.
///
/// A query gets the answer scripted for exactly its text, else the answer
/// scripted for every query, else an empty vector (what Prometheus answers
/// for a metric it does not have). A failure queued with
/// [`fail_next`](Self::fail_next) is served first.
///
/// ```
/// use referee::tools::prometheus::{FakePrometheus, Prometheus, QueryResult, Sample};
///
/// # tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
/// let prometheus = FakePrometheus::new();
/// prometheus.answer(
///     "slo:gateway_error_rate:30s",
///     QueryResult::vector(vec![Sample::float(&[], 0.041)]),
/// );
///
/// let answer = prometheus.query("slo:gateway_error_rate:30s").await.unwrap();
/// assert_eq!(answer.single_value(), Some(0.041));
/// assert_eq!(prometheus.queries(), ["slo:gateway_error_rate:30s"]);
/// # });
/// ```
#[derive(Debug, Default)]
pub struct FakePrometheus {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    answers: BTreeMap<String, QueryResult>,
    fallback: Option<QueryResult>,
    failures: VecDeque<PrometheusError>,
    queries: Vec<String>,
}

impl FakePrometheus {
    /// A Prometheus with no series: every query gets an empty vector.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Answers `result` to every query whose text is exactly `query`.
    pub fn answer(&self, query: &str, result: QueryResult) {
        self.state().answers.insert(query.to_owned(), result);
    }

    /// Answers `result` to every query that has no answer of its own.
    pub fn answer_everything(&self, result: QueryResult) {
        self.state().fallback = Some(result);
    }

    /// Makes the next query fail with `error`. Several failures are served
    /// in the order they were queued, one per query.
    pub fn fail_next(&self, error: PrometheusError) {
        self.state().failures.push_back(error);
    }

    /// Every query received so far, in order, failed ones included.
    #[must_use]
    pub fn queries(&self) -> Vec<String> {
        self.state().queries.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panic in another test thread must not hide the state.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl Prometheus for FakePrometheus {
    async fn query(&self, query: &str) -> Result<QueryResult, PrometheusError> {
        let mut state = self.state();
        state.queries.push(query.to_owned());
        if let Some(error) = state.failures.pop_front() {
            return Err(error);
        }
        Ok(state
            .answers
            .get(query)
            .or(state.fallback.as_ref())
            .cloned()
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::FakePrometheus;
    use crate::tools::prometheus::{Prometheus, PrometheusError, QueryResult, Sample};

    #[tokio::test]
    async fn answers_by_query_then_for_everything_then_empty() {
        let prometheus = FakePrometheus::new();

        assert_eq!(prometheus.query("up").await, Ok(QueryResult::default()));

        prometheus.answer_everything(QueryResult::scalar(1.0));
        prometheus.answer("up", QueryResult::vector(vec![Sample::float(&[], 0.0)]));

        assert_eq!(
            prometheus.query("up").await.unwrap().single_value(),
            Some(0.0)
        );
        assert_eq!(
            prometheus.query("vector(1)").await,
            Ok(QueryResult::scalar(1.0))
        );
        assert_eq!(prometheus.queries(), ["up", "up", "vector(1)"]);
    }

    #[tokio::test]
    async fn queued_failures_come_first_and_once() {
        let prometheus = FakePrometheus::new();
        prometheus.fail_next(PrometheusError::Unreachable("down".to_owned()));
        prometheus.fail_next(PrometheusError::Malformed("garbage".to_owned()));

        assert_eq!(
            prometheus.query("up").await,
            Err(PrometheusError::Unreachable("down".to_owned()))
        );
        assert_eq!(
            prometheus.query("up").await,
            Err(PrometheusError::Malformed("garbage".to_owned()))
        );
        assert_eq!(prometheus.query("up").await, Ok(QueryResult::default()));
        assert_eq!(prometheus.queries().len(), 3);
    }
}
