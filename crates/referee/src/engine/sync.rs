//! The GitOps sync of `arena` at the end of a round: a seam, not done yet.
//!
//! The roadmap's cleanup (M3-12) "triggers an Argo CD sync of `arena`", so
//! that what Blue changed in the round (replicas, memory limits, restarts)
//! goes back to what Git says before the next one. How the referee may do
//! that is an open decision of the project (ADR-002, and the comment of the
//! RBAC issue #25), and nothing grants it: the referee's service account can
//! only touch `arena`, and holds no Argo CD token. The two ways known:
//!
//! - the Argo CD API, with a token limited to `sync` on the application
//!   `arena` (the narrowest), plus an egress rule from the referee to
//!   `argocd-server`;
//! - a patch of the `Application` object through the Kubernetes API, which
//!   needs a Role on `applications.argoproj.io` in `argocd`.
//!
//! Until one is chosen the engine calls [`ArenaSync`] at the end of every
//! cleanup with [`LogOnlySync`], which only logs what it would do. What the
//! cleanup does without it: it removes the fault of the round and puts back
//! what the fault patched ([`Injection::remove`](crate::faults::Injection)),
//! then waits for green. What Blue changed stays until the next sync of
//! `arena`.

use async_trait::async_trait;
use common::RoundId;
use thiserror::Error;

/// Why the sync could not be triggered. The cleanup logs it and goes on:
/// whether the target is healthy is what the wait for green decides.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("the sync of `arena` could not be triggered: {0}")]
pub struct SyncError(pub String);

/// Brings the namespace `arena` back to what Git says, after a round.
#[async_trait]
pub trait ArenaSync: Send + Sync {
    /// Triggers the sync, once the fault of `round` is removed.
    ///
    /// # Errors
    ///
    /// When the sync could not be triggered.
    async fn sync_after(&self, round: RoundId) -> Result<(), SyncError>;
}

/// The sync as it stands: nothing is triggered, the intent is logged.
#[derive(Debug, Clone, Copy, Default)]
pub struct LogOnlySync;

#[async_trait]
impl ArenaSync for LogOnlySync {
    async fn sync_after(&self, round: RoundId) -> Result<(), SyncError> {
        tracing::info!(
            round_id = %round,
            application = "arena",
            "would trigger an Argo CD sync of the application `arena`: no mechanism is \
             granted yet (ADR-002), so what Blue changed stays until the next sync"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use common::RoundId;
    use sqlx::types::Uuid;

    use super::{ArenaSync, LogOnlySync};

    #[tokio::test]
    async fn the_log_only_sync_never_fails() {
        let round = RoundId(Uuid::from_u128(1));

        assert_eq!(LogOnlySync.sync_after(round).await, Ok(()));
    }
}
