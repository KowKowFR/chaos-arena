//! The four actions: `restart`, `scale`, `rollback`, `set_memory_limit`.
//!
//! Each one is a single request to the cluster. The bounds are checked
//! before ([`check_scale`], [`check_memory_limit`]); what Kubernetes refuses
//! after that (a limit below the memory request, no previous revision, a
//! paused deployment) is an error of the executed call.

use common::agent_api::{RestartArgs, RollbackArgs, ScaleArgs, SetMemoryLimitArgs};
use common::RefusalReason;

use super::{Refusal, Run, ToolContext, MEMORY_LIMIT_MIB, REPLICAS};
use crate::cluster::MemoryLimit;

pub(super) fn check_scale(args: &ScaleArgs) -> Result<(), Refusal> {
    if REPLICAS.contains(&args.replicas) {
        return Ok(());
    }
    Err(Refusal::new(
        RefusalReason::OutOfBounds,
        &format!(
            "replicas must be between {} and {}, got {}",
            REPLICAS.start(),
            REPLICAS.end(),
            args.replicas
        ),
    ))
}

pub(super) fn check_memory_limit(args: &SetMemoryLimitArgs) -> Result<(), Refusal> {
    if MEMORY_LIMIT_MIB.contains(&args.limit_mib) {
        return Ok(());
    }
    Err(Refusal::new(
        RefusalReason::OutOfBounds,
        &format!(
            "limit_mib must be between {} and {} (1 GiB), got {}",
            MEMORY_LIMIT_MIB.start(),
            MEMORY_LIMIT_MIB.end(),
            args.limit_mib
        ),
    ))
}

pub(super) async fn restart(context: &ToolContext<'_>, args: &RestartArgs) -> Run {
    context.cluster.restart(args.service).await?;
    Ok(format!(
        "deployment {} restarted: its pods are being replaced by a new revision",
        args.service
    ))
}

pub(super) async fn scale(context: &ToolContext<'_>, args: &ScaleArgs) -> Run {
    context.cluster.scale(args.service, args.replicas).await?;
    Ok(format!(
        "deployment {} scaled to {} {}",
        args.service,
        args.replicas,
        if args.replicas == 1 {
            "replica"
        } else {
            "replicas"
        }
    ))
}

pub(super) async fn rollback(context: &ToolContext<'_>, args: &RollbackArgs) -> Run {
    let rollback = context.cluster.rollback(args.service).await?;
    Ok(format!(
        "deployment {} rolled back from revision {} to the pod template of revision {}, \
         which comes back as a new revision",
        args.service, rollback.from, rollback.to
    ))
}

pub(super) async fn set_memory_limit(context: &ToolContext<'_>, args: &SetMemoryLimitArgs) -> Run {
    let limit = MemoryLimit::from_mebibytes(u64::from(args.limit_mib));
    context
        .cluster
        .set_memory_limit(args.service, limit)
        .await?;
    Ok(format!(
        "memory limit of deployment {} set to {limit}: its pods are being replaced by a new revision",
        args.service
    ))
}

#[cfg(test)]
mod tests {
    use common::agent_api::{RestartArgs, RollbackArgs, ScaleArgs, SetMemoryLimitArgs, ToolArgs};
    use common::{RefusalReason, Service};

    use crate::cluster::{Call, Cluster, ClusterError, MemoryLimit, Operation};
    use crate::tools::prometheus::FakePrometheus;
    use crate::tools::testing::{
        call, class, context, error_text, healthy, output, refusal, Class, LogCapture,
    };
    use crate::tools::{check, ToolOutcome};

    fn scale(replicas: u32) -> ToolArgs {
        ToolArgs::Scale(ScaleArgs {
            service: Service::Tasks,
            replicas,
        })
    }

    fn memory(limit_mib: u32) -> ToolArgs {
        ToolArgs::SetMemoryLimit(SetMemoryLimitArgs {
            service: Service::Tasks,
            limit_mib,
        })
    }

    #[tokio::test]
    async fn scale_accepts_1_to_5_replicas() {
        for replicas in [1, 2, 5] {
            let cluster = healthy();

            let text = output(&call(&cluster, scale(replicas)).await);

            let unit = if replicas == 1 { "replica" } else { "replicas" };
            assert_eq!(
                text,
                format!("deployment tasks scaled to {replicas} {unit}")
            );
            assert_eq!(
                cluster.calls(),
                [Call::Scale {
                    service: Service::Tasks,
                    replicas
                }]
            );
            assert_eq!(
                cluster.deployment(Service::Tasks).unwrap().replicas.desired,
                replicas
            );
        }
    }

    #[tokio::test]
    async fn scale_outside_its_bounds_is_refused_and_changes_nothing() {
        for replicas in [0, 6, 40, u32::MAX] {
            let cluster = healthy();

            let outcome = call(&cluster, scale(replicas)).await;

            assert_eq!(
                refusal(&outcome),
                (
                    RefusalReason::OutOfBounds,
                    format!("replicas must be between 1 and 5, got {replicas}")
                )
            );
            assert_eq!(cluster.calls(), [], "{replicas}");
            assert_eq!(
                cluster.deployment(Service::Tasks).unwrap().replicas.desired,
                2
            );
        }
    }

    #[tokio::test]
    async fn set_memory_limit_accepts_1_mib_to_1_gib() {
        for limit_mib in [1, 512, 1_024] {
            let cluster = healthy();

            let text = output(&call(&cluster, memory(limit_mib)).await);

            assert_eq!(
                text,
                format!(
                    "memory limit of deployment tasks set to {limit_mib}Mi: \
                     its pods are being replaced by a new revision"
                )
            );
            assert_eq!(
                cluster.calls(),
                [Call::SetMemoryLimit {
                    service: Service::Tasks,
                    limit: MemoryLimit::from_mebibytes(u64::from(limit_mib)),
                }]
            );
        }
    }

    #[tokio::test]
    async fn set_memory_limit_outside_its_bounds_is_refused_and_changes_nothing() {
        for limit_mib in [0, 1_025, 65_536, u32::MAX] {
            let cluster = healthy();

            let outcome = call(&cluster, memory(limit_mib)).await;

            assert_eq!(
                refusal(&outcome),
                (
                    RefusalReason::OutOfBounds,
                    format!("limit_mib must be between 1 and 1024 (1 GiB), got {limit_mib}")
                )
            );
            assert_eq!(cluster.calls(), [], "{limit_mib}");
        }
    }

    #[tokio::test]
    async fn restart_replaces_the_pods() {
        let cluster = healthy();

        let text = output(
            &call(
                &cluster,
                ToolArgs::Restart(RestartArgs {
                    service: Service::Gateway,
                }),
            )
            .await,
        );

        assert_eq!(
            text,
            "deployment gateway restarted: its pods are being replaced by a new revision"
        );
        assert_eq!(cluster.calls(), [Call::Restart(Service::Gateway)]);
        assert_eq!(
            cluster.deployment(Service::Gateway).unwrap().revision,
            Some(2)
        );
    }

    #[tokio::test]
    async fn rollback_names_the_revisions() {
        let cluster = healthy();
        cluster
            .set_env_var(Service::Notifier, "NOTIFY_DELAY_MS", Some("5000"))
            .await
            .unwrap();
        let rollback = ToolArgs::Rollback(RollbackArgs {
            service: Service::Notifier,
        });

        let text = output(&call(&cluster, rollback).await);

        assert_eq!(
            text,
            "deployment notifier rolled back from revision 2 to the pod template of revision 1, \
             which comes back as a new revision"
        );
        assert_eq!(
            cluster.deployment(Service::Notifier).unwrap().revision,
            Some(3)
        );
    }

    #[tokio::test]
    async fn what_kubernetes_refuses_is_an_error_of_the_executed_call() {
        let rollback = || {
            ToolArgs::Rollback(RollbackArgs {
                service: Service::Tasks,
            })
        };
        let cluster = healthy();

        assert_eq!(
            error_text(&call(&cluster, rollback()).await),
            "rollback failed: deployment `tasks` has no previous revision to roll back to"
        );

        cluster.restart(Service::Tasks).await.unwrap();
        cluster.set_paused(Service::Tasks, true);
        assert_eq!(
            error_text(&call(&cluster, rollback()).await),
            "rollback failed: deployment `tasks` is paused"
        );

        cluster.fail_next(
            Operation::SetMemoryLimit,
            ClusterError::Invalid(
                "spec.template.spec.containers[0].resources.requests: Invalid value: \"128Mi\": \
                 must be less than or equal to memory limit of 64Mi"
                    .to_owned(),
            ),
        );
        assert_eq!(
            error_text(&call(&cluster, memory(64)).await),
            "set_memory_limit failed: rejected by the API server: \
             spec.template.spec.containers[0].resources.requests: Invalid value: \"128Mi\": \
             must be less than or equal to memory limit of 64Mi"
        );

        cluster.fail_next(
            Operation::Scale,
            ClusterError::Unreachable("timeout".to_owned()),
        );
        assert_eq!(
            error_text(&call(&cluster, scale(3)).await),
            "scale failed: cannot reach the API server: timeout"
        );
    }

    /// The rule for the actions: a bound refuses the call before anything
    /// changes; what Kubernetes refuses is an executed call that failed, and
    /// counts as an action; the rest ran.
    #[tokio::test]
    async fn actions_follow_the_refusal_versus_error_rule() {
        let rollback = ToolArgs::Rollback(RollbackArgs {
            service: Service::Tasks,
        });
        for args in [scale(0), scale(6), memory(0), memory(1_025)] {
            let cluster = healthy();
            assert_eq!(
                class(&call(&cluster, args.clone()).await),
                Class::Refused(RefusalReason::OutOfBounds),
                "{args:?}"
            );
            assert_eq!(cluster.calls(), [], "{args:?}");
        }

        let cluster = healthy();
        assert_eq!(class(&call(&cluster, rollback.clone()).await), Class::Error);
        cluster.fail_next(
            Operation::SetMemoryLimit,
            ClusterError::Invalid("must be greater than or equal to the request".to_owned()),
        );
        assert_eq!(class(&call(&cluster, memory(1)).await), Class::Error);
        cluster.fail_next(
            Operation::Restart,
            ClusterError::Unreachable("down".to_owned()),
        );
        let restart = ToolArgs::Restart(RestartArgs {
            service: Service::Tasks,
        });
        assert_eq!(class(&call(&cluster, restart.clone()).await), Class::Error);

        for args in [
            scale(1),
            scale(5),
            memory(1),
            memory(1_024),
            restart,
            rollback,
        ] {
            assert_eq!(
                class(&call(&cluster, args.clone()).await),
                Class::Ok,
                "{args:?}"
            );
        }
    }

    /// The agent API refuses an out-of-bounds action with `out_of_bounds`
    /// even when no action is left: the endpoint calls `check` before it
    /// counts the actions.
    #[tokio::test]
    async fn check_refuses_an_out_of_bounds_action_without_running_it() {
        let cluster = healthy();
        let prometheus = FakePrometheus::new();
        let context = context(&cluster, &prometheus);

        let refused = check(&context, &scale(40)).unwrap_err();

        assert_eq!(refused.reason(), RefusalReason::OutOfBounds);
        assert_eq!(check(&context, &scale(3)), Ok(()));
        assert_eq!(check(&context, &memory(1_024)), Ok(()));
        assert_eq!(cluster.calls(), []);
        assert_eq!(
            crate::tools::execute(&context, &scale(40)).await,
            ToolOutcome::Refused(refused)
        );
    }

    #[tokio::test]
    async fn an_out_of_bounds_action_is_refused_and_logged() {
        let (captured, _guard) = LogCapture::start();
        let cluster = healthy();

        let outcome = call(&cluster, memory(4_096)).await;

        assert_eq!(refusal(&outcome).0, RefusalReason::OutOfBounds);
        let lines = captured.lines();
        let refused: Vec<_> = lines
            .iter()
            .filter(|line| line["fields"]["message"] == "tool call refused")
            .collect();
        assert_eq!(refused.len(), 1, "{lines:?}");
        let fields = &refused[0]["fields"];
        assert_eq!(refused[0]["level"], "WARN");
        assert_eq!(fields["tool"], "set_memory_limit");
        assert_eq!(fields["side"], "blue");
        assert_eq!(fields["reason"], "out_of_bounds");
        assert_eq!(fields["round"], crate::tools::testing::ROUND);
        assert_eq!(fields["args"], "service=tasks limit_mib=4096");
        assert_eq!(
            fields["detail"],
            "limit_mib must be between 1 and 1024 (1 GiB), got 4096"
        );
    }
}
