//! Sets up the preventive defences of a tournament at the start of each
//! round ([`Defences`]).
//!
//! The demo app reads its defences from environment variables, off in Git;
//! the spare copies are deployments Git keeps at 0 replicas. The referee
//! switches them on before each round, because the sync of `arena` at the
//! end of the previous round put everything back to Git.

use common::read_api::Defences;
use common::Service;

use crate::cluster::{Cluster, ClusterError};

/// `host:port` of every copy of `tasks`: the headless service `tasks-peers`
/// that selects the main and the spare copy.
pub const TASKS_PEERS: &str = "tasks-peers:8080";
/// The value that switches a defence on.
pub const ON: &str = "on";

/// Switches `defences` on in the demo app. Does nothing when there is none.
///
/// # Errors
///
/// The first change the cluster refuses.
pub async fn set_up(cluster: &dyn Cluster, defences: Defences) -> Result<(), ClusterError> {
    if defences.spare_copies {
        cluster.scale_spare(Service::Tasks, 1).await?;
        cluster.scale_spare(Service::Gateway, 1).await?;
        cluster
            .set_env_var(Service::Gateway, "TASKS_PEERS", Some(TASKS_PEERS))
            .await?;
    }
    if defences.notify_queue {
        cluster
            .set_env_var(Service::Tasks, "NOTIFY_QUEUE", Some(ON))
            .await?;
    }
    if defences.config_guard {
        for service in Service::ALL {
            cluster
                .set_env_var(service, "CONFIG_GUARD", Some(ON))
                .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cluster::{Call, FakeCluster};

    #[tokio::test]
    async fn sets_up_nothing_without_defences() {
        let cluster = FakeCluster::healthy();
        set_up(&cluster, Defences::default()).await.unwrap();
        assert!(cluster.calls().is_empty());
    }

    #[tokio::test]
    async fn switches_every_defence_on() {
        let cluster = FakeCluster::healthy();
        set_up(&cluster, Defences::ALL).await.unwrap();

        let calls = cluster.calls();
        assert!(calls.contains(&Call::ScaleSpare {
            service: Service::Tasks,
            replicas: 1
        }));
        assert!(calls.contains(&Call::ScaleSpare {
            service: Service::Gateway,
            replicas: 1
        }));
        for (service, name, value) in [
            (Service::Gateway, "TASKS_PEERS", TASKS_PEERS),
            (Service::Tasks, "NOTIFY_QUEUE", ON),
            (Service::Gateway, "CONFIG_GUARD", ON),
            (Service::Tasks, "CONFIG_GUARD", ON),
            (Service::Notifier, "CONFIG_GUARD", ON),
        ] {
            assert!(
                calls.contains(&Call::SetEnvVar {
                    service,
                    name: name.to_owned(),
                    value: Some(value.to_owned()),
                }),
                "{name} on {service:?}"
            );
        }
    }
}
