//! The GitOps sync of `arena` at the end of a round (M3-12).
//!
//! What Blue changed in the round (replicas, memory limits, a rollback)
//! goes back to what Git says before the next round. The cleanup removes the
//! fault of the round first, which also puts back what the fault patched
//! ([`Injection::remove`](crate::faults::Injection)), then asks for the sync
//! ([`ArenaSync::sync_after`]), then waits for 60 s of green.
//!
//! The real sync is [`ArgoCdSync`](crate::argocd::ArgoCdSync): an Argo CD
//! sync operation written on the `Application` through the Kubernetes API,
//! waited for until the application is `Synced` and `Healthy`.
//! [`LogOnlySync`] only logs, for a referee run without Argo CD
//! (`ARENA_SYNC=off`).
//!
//! The engine runs the sync on a task of its own, so that a sync that takes
//! a minute holds up no request and no deadline; the green period starts
//! once it is done, and a failed sync stops the tournament (see the
//! documentation of the [engine](super)).

use async_trait::async_trait;
use common::RoundId;
use thiserror::Error;

/// Why the sync failed, in a sentence that names the application: it
/// becomes the stop reason of the tournament.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SyncError(pub String);

/// Brings the namespace `arena` back to what Git says, after a round.
#[async_trait]
pub trait ArenaSync: Send + Sync {
    /// Syncs `arena`, once the fault of `round` is removed, and returns
    /// when the sync is done and the application healthy.
    ///
    /// # Errors
    ///
    /// When the sync could not be asked for, failed, or did not end in
    /// time.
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
            "the Argo CD sync of `arena` is off (ARENA_SYNC=off): what Blue changed stays \
             until the next sync"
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
