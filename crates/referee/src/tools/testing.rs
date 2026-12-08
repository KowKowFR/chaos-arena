//! Helpers shared by the tests of the tools.

use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use common::agent_api::ToolArgs;
use common::{RefusalReason, RoundId, Service, Side, Timestamp};
use tracing::subscriber::NoSubscriber;
use tracing::Dispatch;
use tracing_subscriber::fmt::MakeWriter;

use super::prometheus::FakePrometheus;
use super::{execute, ToolContext, ToolOutcome};
use crate::cluster::{Event, EventKind, FakeCluster, Pod};

/// The time of every call in the tests.
pub(crate) const NOW: &str = "2026-01-01T01:00:00Z";

/// The round of every call in the tests.
pub(crate) const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";

pub(crate) fn now() -> Timestamp {
    NOW.parse().unwrap()
}

pub(crate) fn round() -> RoundId {
    ROUND.parse().unwrap()
}

/// `seconds` before [`NOW`].
pub(crate) fn ago(seconds: i64) -> Option<Timestamp> {
    Some(now() - chrono::Duration::seconds(seconds))
}

/// A call of Blue at [`NOW`] in [`ROUND`].
pub(crate) fn context<'a>(
    cluster: &'a FakeCluster,
    prometheus: &'a FakePrometheus,
) -> ToolContext<'a> {
    ToolContext {
        cluster,
        prometheus,
        round: round(),
        side: Side::Blue,
        now: now(),
    }
}

/// Executes `args` against `cluster` and a Prometheus without series.
pub(crate) async fn call(cluster: &FakeCluster, args: ToolArgs) -> ToolOutcome {
    execute(&context(cluster, &FakePrometheus::new()), &args).await
}

/// Executes `args` against `prometheus` and an empty cluster.
pub(crate) async fn query(prometheus: &FakePrometheus, args: ToolArgs) -> ToolOutcome {
    execute(&context(&FakeCluster::new(), prometheus), &args).await
}

/// What a call became, in the words of the rule of the module.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Class {
    Refused(RefusalReason),
    Error,
    Ok,
}

pub(crate) fn class(outcome: &ToolOutcome) -> Class {
    match outcome {
        ToolOutcome::Refused(refusal) => Class::Refused(refusal.reason()),
        ToolOutcome::Ran(output) if output.is_error() => Class::Error,
        ToolOutcome::Ran(_) => Class::Ok,
    }
}

/// The text of a call that ran without error.
pub(crate) fn output(outcome: &ToolOutcome) -> String {
    match outcome {
        ToolOutcome::Ran(output) if !output.is_error() => output.text().to_owned(),
        other => panic!("expected an output, got {other:?}"),
    }
}

/// The text of a call that ran and failed.
pub(crate) fn error_text(outcome: &ToolOutcome) -> String {
    match outcome {
        ToolOutcome::Ran(output) if output.is_error() => output.text().to_owned(),
        other => panic!("expected an error result, got {other:?}"),
    }
}

/// What a call shows: its output, or its refusal message.
pub(crate) fn shown_text(outcome: &ToolOutcome) -> &str {
    match outcome {
        ToolOutcome::Ran(output) => output.text(),
        ToolOutcome::Refused(refusal) => refusal.message(),
    }
}

/// The reason and message of a refused call.
pub(crate) fn refusal(outcome: &ToolOutcome) -> (RefusalReason, String) {
    match outcome {
        ToolOutcome::Refused(refusal) => (refusal.reason(), refusal.message().to_owned()),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A ready pod of `service` started `age` seconds before [`NOW`].
pub(crate) fn pod(service: Service, name: &str, age: i64) -> Pod {
    let mut pod = FakeCluster::running_pod(service, name);
    pod.started_at = ago(age);
    pod
}

/// [`FakeCluster::healthy`], every pod started three hours before [`NOW`].
pub(crate) fn healthy() -> FakeCluster {
    let cluster = FakeCluster::healthy();
    for service in Service::ALL {
        for replica in 1..=2 {
            cluster.put_pod(
                Some(service),
                pod(service, &format!("{service}-{replica}"), 3 * 3_600),
            );
        }
    }
    cluster
}

/// An event that last happened `age` seconds before [`NOW`].
pub(crate) fn event(
    kind: EventKind,
    object_kind: &str,
    object_name: &str,
    reason: &str,
    message: &str,
    age: i64,
    count: u32,
) -> Event {
    Event {
        kind,
        reason: reason.to_owned(),
        message: message.to_owned(),
        object_kind: object_kind.to_owned(),
        object_name: object_name.to_owned(),
        count,
        last_seen: ago(age),
    }
}

/// The JSON log lines written while a test runs, on its thread.
///
/// `tracing` caches, per call site, whether anybody listens, and asks only
/// the thread that reaches it first while a single dispatcher exists; a
/// second, silent dispatcher registered for the whole process makes it ask
/// every thread (the same arrangement as the logging tests of the
/// `observability` crate).
#[derive(Clone, Default)]
pub(crate) struct LogCapture {
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl LogCapture {
    /// Captures the logs of the current thread until the guard is dropped.
    pub(crate) fn start() -> (Self, tracing::dispatcher::DefaultGuard) {
        static SILENT: OnceLock<Dispatch> = OnceLock::new();
        SILENT.get_or_init(|| Dispatch::new(NoSubscriber::new()));

        let capture = Self::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(capture.clone())
            .finish();
        let guard = tracing::dispatcher::set_default(&Dispatch::new(subscriber));
        (capture, guard)
    }

    /// The JSON lines written so far.
    pub(crate) fn lines(&self) -> Vec<serde_json::Value> {
        let bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl io::Write for LogCapture {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'writer> MakeWriter<'writer> for LogCapture {
    type Writer = Self;

    fn make_writer(&'writer self) -> Self::Writer {
        self.clone()
    }
}
