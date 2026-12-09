//! The Argo CD sync of `arena` at the end of a round (M3-12).
//!
//! What Blue changes during a round (replicas, a memory limit, a rollback)
//! is a live change: the Argo CD application `arena` has no self-heal, on
//! purpose, so that a repair holds while the round is played. The cleanup of
//! the round puts the namespace back to what Git says by asking Argo CD for
//! a sync of `arena`, and waits until the application reports it done.
//!
//! # How the sync is asked for
//!
//! Through the Kubernetes API, not the Argo CD API: the referee writes a
//! sync operation in the `operation` field of the `Application` object, as
//! `argocd app sync` does, and the application controller of Argo CD carries
//! it out. The referee already reaches the API server and nothing else, so
//! this needs no network rule and no Argo CD token, only a Role in `argocd`
//! with `get` and `patch` on the one `Application` named `arena`
//! (arena-deploy, `docs/referee-rbac.md`).
//!
//! The operation is a merge patch ([`sync_operation`]):
//!
//! - `sync` with the hook strategy and no revision, so the controller syncs
//!   to the target revision of the application, like an automated sync;
//!   `prune: false`, like the sync policy of `arena`: a sync never deletes;
//! - `initiatedBy.username` [`INITIATOR`], which the Argo CD UI shows;
//! - an `info` entry [`ROUND_INFO`] with the round, which the controller
//!   copies into `status.operationState.operation`: that is how the referee
//!   tells the end of its own operation from the end of an earlier one.
//!
//! # What "done" means ([`ArgoCdSync`])
//!
//! 1. No operation in progress: the controller ends a running operation by
//!    clearing `operation`, which would drop one written over it. The
//!    referee waits for a running operation (an automated sync after a
//!    commit, say) to end before it writes its own.
//! 2. The operation is written.
//! 3. `status.operationState` carries the round and a final phase.
//!    `Succeeded` goes on; `Failed` or `Error` fails the sync with the
//!    message of Argo CD.
//! 4. `status.sync.status` is `Synced` and `status.health.status` is
//!    `Healthy`: the deployments rolled out what Git says.
//!
//! All of it within [`SYNC_TIMEOUT`], polling every [`POLL_INTERVAL`]. A
//! request the API server could not answer is tried again at the next poll;
//! a refusal (the Role is missing, the application does not exist) fails at
//! once, since waiting would not change it.
//!
//! # What a sync does not undo
//!
//! Argo CD applies the manifests of Git with a three-way merge: every field
//! Git sets is put back (replicas, resources, the pod template after a
//! rollback). A field Git does not set and that was added live, an extra
//! environment variable for instance, stays. The faults of Red are lifted by
//! the referee itself before the sync ([`Injection::remove`](crate::faults::Injection)).
//!
//! # The app of apps
//!
//! The application `root` syncs the `Application` objects with self-heal. Its
//! manifests do not set `operation` and Argo CD compares the fields Git sets,
//! so the operation written by the referee does not make `arena` out of sync
//! for `root`, and the controller clears it once it has run.

mod fake;
mod real;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use common::RoundId;
use serde_json::{json, Value};
use tokio::time::Instant;

pub use self::fake::{FakeApplications, FakeController};
pub use self::real::KubeApplications;
use crate::cluster::ClusterError;
use crate::engine::{ArenaSync, SyncError};

/// The namespace of Argo CD, where its `Application` objects live.
pub const DEFAULT_NAMESPACE: &str = "argocd";

/// The application of the target, synced after every round.
pub const DEFAULT_APPLICATION: &str = "arena";

/// Who asks for the sync, as the Argo CD UI shows it.
pub const INITIATOR: &str = "chaos-arena-referee";

/// The name of the `info` entry of the operation that holds the round.
pub const ROUND_INFO: &str = "chaos-arena-round";

/// How often the application is read while the sync runs.
pub const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// The longest a sync may take, from the first read to `Healthy`. The next
/// round needs 60 s of green after it, within 180 s of the end of the
/// previous one: a sync longer than 120 s leaves no room for that, so the
/// engine stops the tournament at once rather than at the 180 s deadline.
pub const SYNC_TIMEOUT: Duration = Duration::from_secs(120);

/// The phase of an operation of Argo CD (`status.operationState.phase`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationPhase {
    /// The operation runs.
    Running,
    /// The operation is being cancelled.
    Terminating,
    /// The operation ended well.
    Succeeded,
    /// The operation ended with a failure of the sync.
    Failed,
    /// The operation could not be carried out.
    Error,
    /// A phase this client does not know, as written.
    Other(String),
}

impl OperationPhase {
    /// Reads the phase as Argo CD writes it.
    #[must_use]
    pub fn parse(phase: &str) -> Self {
        match phase {
            "Running" => Self::Running,
            "Terminating" => Self::Terminating,
            "Succeeded" => Self::Succeeded,
            "Failed" => Self::Failed,
            "Error" => Self::Error,
            other => Self::Other(other.to_owned()),
        }
    }

    /// Whether the operation is over, whichever way.
    #[must_use]
    pub const fn is_final(&self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Error)
    }
}

/// The last operation of the application (`status.operationState`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationState {
    /// Where it stands.
    pub phase: OperationPhase,
    /// What Argo CD says about it; empty when it says nothing.
    pub message: String,
    /// The round of the referee that asked for it, from its `info`; `None`
    /// for an operation the referee did not write.
    pub round: Option<String>,
}

/// What the referee reads of an `Application`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Application {
    /// An operation is written and not yet taken by the controller, or
    /// still running (the field `operation` is set).
    pub operation_requested: bool,
    /// The last operation, running or ended.
    pub last_operation: Option<OperationState>,
    /// `status.sync.status`: `Synced`, `OutOfSync`, `Unknown`.
    pub sync_status: Option<String>,
    /// `status.health.status`: `Healthy`, `Progressing`, `Degraded`, ...
    pub health: Option<String>,
}

impl Application {
    /// Reads the fields the sync needs from an `Application` as JSON. A
    /// field that is missing or of another type reads as absent.
    #[must_use]
    pub fn from_json(object: &Value) -> Self {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let operation_state = &object["status"]["operationState"];
        let last_operation = operation_state["phase"]
            .as_str()
            .map(|phase| OperationState {
                phase: OperationPhase::parse(phase),
                message: text(&operation_state["message"]).unwrap_or_default(),
                round: operation_state["operation"]["info"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|info| info["name"] == ROUND_INFO)
                    .and_then(|info| text(&info["value"])),
            });
        Self {
            operation_requested: !object["operation"].is_null(),
            last_operation,
            sync_status: text(&object["status"]["sync"]["status"]),
            health: text(&object["status"]["health"]["status"]),
        }
    }

    /// Whether an operation is written or runs: a new one must wait.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.operation_requested
            || self
                .last_operation
                .as_ref()
                .is_some_and(|operation| !operation.phase.is_final())
    }

    /// The last operation, if it is the one asked for `round` and it ended.
    #[must_use]
    pub fn ended_operation_of(&self, round: RoundId) -> Option<&OperationState> {
        let round = round.to_string();
        self.last_operation.as_ref().filter(|operation| {
            operation.round.as_deref() == Some(round.as_str()) && operation.phase.is_final()
        })
    }

    /// Whether the application matches Git and every resource is healthy.
    #[must_use]
    pub fn is_synced_and_healthy(&self) -> bool {
        self.sync_status.as_deref() == Some("Synced") && self.health.as_deref() == Some("Healthy")
    }
}

/// The merge patch that asks Argo CD for a sync of the application, for
/// `round`. See the [module documentation](self).
#[must_use]
pub fn sync_operation(round: RoundId) -> Value {
    json!({
        "operation": {
            "initiatedBy": { "username": INITIATOR },
            "info": [{ "name": ROUND_INFO, "value": round.to_string() }],
            "sync": {
                "prune": false,
                "syncStrategy": { "hook": {} }
            }
        }
    })
}

/// One `Application` of Argo CD, read and asked for a sync through the
/// Kubernetes API. [`KubeApplications`] is the real one, [`FakeApplications`]
/// the one of the tests.
#[async_trait]
pub trait Applications: Send + Sync {
    /// The application, as `namespace/name`, for the messages.
    fn target(&self) -> String;

    /// Reads the application.
    async fn get(&self) -> Result<Application, ClusterError>;

    /// Writes the sync operation of `round` ([`sync_operation`]).
    async fn request_sync(&self, round: RoundId) -> Result<(), ClusterError>;
}

/// Whether waiting cannot help: the account is not allowed, the application
/// does not exist, or the request is wrong.
const fn is_permanent(error: &ClusterError) -> bool {
    matches!(
        error,
        ClusterError::Forbidden(_)
            | ClusterError::NotFound { .. }
            | ClusterError::Invalid(_)
            | ClusterError::Malformed(_)
    )
}

/// [`ArenaSync`] by an Argo CD sync operation. See the
/// [module documentation](self).
#[derive(Clone)]
pub struct ArgoCdSync {
    applications: Arc<dyn Applications>,
    poll_interval: Duration,
    timeout: Duration,
}

impl ArgoCdSync {
    /// Syncs `applications`, polling every [`POLL_INTERVAL`] for
    /// [`SYNC_TIMEOUT`] at most.
    #[must_use]
    pub fn new(applications: Arc<dyn Applications>) -> Self {
        Self {
            applications,
            poll_interval: POLL_INTERVAL,
            timeout: SYNC_TIMEOUT,
        }
    }

    /// The same, with another timeout.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Reads the application until `done` says what to do with it, or the
    /// deadline passes. A read the API server could not answer is tried
    /// again at the next poll.
    async fn poll<T>(
        &self,
        deadline: Instant,
        waiting_for: &str,
        mut done: impl FnMut(&Application) -> Option<Result<T, String>>,
    ) -> Result<T, SyncError> {
        let target = self.applications.target();
        let mut last;
        loop {
            match self.applications.get().await {
                Ok(application) => {
                    if let Some(outcome) = done(&application) {
                        return outcome.map_err(SyncError);
                    }
                    last = describe(&application);
                }
                Err(error) if is_permanent(&error) => {
                    return Err(SyncError(format!(
                        "the Argo CD application `{target}` could not be read: {error}"
                    )));
                }
                Err(error) => {
                    tracing::warn!(%error, application = %target, "the Argo CD application could not be read; trying again");
                    last = error.to_string();
                }
            }
            let next = Instant::now() + self.poll_interval;
            if next > deadline {
                return Err(SyncError(format!(
                    "the Argo CD application `{target}` was not {waiting_for} within {} s ({last})",
                    self.timeout.as_secs()
                )));
            }
            tokio::time::sleep_until(next).await;
        }
    }

    /// Writes the operation, again at each poll while the API server cannot
    /// take it.
    async fn request(&self, round: RoundId, deadline: Instant) -> Result<(), SyncError> {
        let target = self.applications.target();
        loop {
            match self.applications.request_sync(round).await {
                Ok(()) => return Ok(()),
                Err(error) if is_permanent(&error) => {
                    return Err(SyncError(format!(
                        "the sync of the Argo CD application `{target}` could not be asked for: {error}"
                    )));
                }
                Err(error) => {
                    let next = Instant::now() + self.poll_interval;
                    if next > deadline {
                        return Err(SyncError(format!(
                            "the sync of the Argo CD application `{target}` could not be asked for within {} s: {error}",
                            self.timeout.as_secs()
                        )));
                    }
                    tracing::warn!(%error, application = %target, "the sync could not be asked for; trying again");
                    tokio::time::sleep_until(next).await;
                }
            }
        }
    }
}

/// Where the application stands, for a timeout message.
fn describe(application: &Application) -> String {
    let operation = application.last_operation.as_ref().map_or_else(
        || "none".to_owned(),
        |operation| format!("{:?}", operation.phase),
    );
    format!(
        "sync: {}, health: {}, last operation: {operation}",
        application.sync_status.as_deref().unwrap_or("unknown"),
        application.health.as_deref().unwrap_or("unknown"),
    )
}

#[async_trait]
impl ArenaSync for ArgoCdSync {
    async fn sync_after(&self, round: RoundId) -> Result<(), SyncError> {
        let target = self.applications.target();
        let deadline = Instant::now() + self.timeout;

        self.poll(deadline, "free of a running operation", |application| {
            (!application.is_busy()).then_some(Ok(()))
        })
        .await?;
        self.request(round, deadline).await?;
        tracing::info!(round_id = %round, application = %target, "Argo CD sync asked for");

        self.poll(deadline, "done with the sync", |application| {
            let operation = application.ended_operation_of(round)?;
            Some(match operation.phase {
                OperationPhase::Succeeded => Ok(()),
                _ => Err(format!(
                    "the Argo CD sync of `{target}` ended {:?}: {}",
                    operation.phase, operation.message
                )),
            })
        })
        .await?;
        self.poll(
            deadline,
            "Synced and Healthy after the sync",
            |application| application.is_synced_and_healthy().then_some(Ok(())),
        )
        .await?;
        tracing::info!(round_id = %round, application = %target, "Argo CD sync done: Synced and Healthy");
        Ok(())
    }
}

#[cfg(test)]
mod tests;
