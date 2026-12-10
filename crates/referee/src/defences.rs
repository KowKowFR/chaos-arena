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

/// What Blue is told about the defences in place, in the brief of a round;
/// `None` when there is none.
#[must_use]
pub fn brief(defences: Defences) -> Option<String> {
    if defences.is_none() {
        return None;
    }
    let mut lines = vec!["Preventive defences are in place in the demo app:".to_owned()];
    if defences.spare_copies {
        lines.push(
            "- spare copies: deployments `gateway-spare` and `tasks-spare` (1 replica each) \
             serve next to the main copies and are out of reach of Red's faults; the gateway \
             calls each copy of tasks directly and sets a failing one aside for 10 s."
                .to_owned(),
        );
    }
    if defences.notify_queue {
        lines.push(
            "- notification queue: tasks answers once a task is stored and sends the \
             notification afterwards, with retries, so a notifier fault no longer fails creates."
                .to_owned(),
        );
    }
    if defences.config_guard {
        lines.push(
            "- config guard: each service replaces an absurd timing setting (a timeout under \
             100 ms, a delay over 1 s) by its safe default."
                .to_owned(),
        );
    }
    lines.push(
        "A fault these defences absorb leaves the SLOs green: if they stay green after the \
         attack, the round ends as parried and you win it. You may still name the fault."
            .to_owned(),
    );
    Some(lines.join("\n"))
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
        assert_eq!(brief(Defences::default()), None);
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
        let brief = brief(Defences::ALL).unwrap();
        assert!(brief.contains("spare copies"));
        assert!(brief.contains("notification queue"));
        assert!(brief.contains("config guard"));
    }
}
