//! The rules of the runbook: from what was read to what is done.

use std::fmt;

use common::agent_api::{RollbackArgs, ScaleArgs, SetMemoryLimitArgs, ToolArgs};
use common::{FaultKind, Service};

use super::signals::PodSignals;

/// The service the runbook names when nothing points at one: the entry of
/// the application, which every request goes through.
pub const QUIET_SERVICE: Service = Service::Gateway;

/// What the runbook found, by the first rule that matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finding {
    /// A deployment asks for zero replicas.
    ZeroReplicas(Service),
    /// A container was last killed for its memory.
    OomKilled(Service),
    /// A pod is in `CrashLoopBackOff`, and no container of the service was
    /// killed for its memory.
    CrashLoop(Service),
    /// No pod signal; this service has the most 5xx answers.
    MostErrors(Service),
    /// No pod signal and no 5xx answer, or no reading of them.
    Quiet,
}

impl Finding {
    /// The first rule that matches the pod signals, in the order of
    /// precedence: zero replicas, an OOM kill, a crash loop. `None` when no
    /// pod signal shows; the errors decide then ([`Finding::from_errors`]).
    ///
    /// An OOM kill comes before a crash loop because `memory_stress` shows
    /// both: a container killed for its memory again and again is in
    /// `CrashLoopBackOff`, and raising its memory limit is the repair.
    #[must_use]
    pub fn from_pods(signals: &PodSignals) -> Option<Self> {
        signals
            .zero_replicas
            .first()
            .map(|service| Self::ZeroReplicas(*service))
            .or_else(|| signals.oom_killed.first().map(|s| Self::OomKilled(*s)))
            .or_else(|| signals.crash_loop.first().map(|s| Self::CrashLoop(*s)))
    }

    /// The last rule: the service with the most errors, if any.
    #[must_use]
    pub fn from_errors(most_errors: Option<Service>) -> Self {
        most_errors.map_or(Self::Quiet, Self::MostErrors)
    }

    /// The service the finding names.
    #[must_use]
    pub const fn service(self) -> Service {
        match self {
            Self::ZeroReplicas(service)
            | Self::OomKilled(service)
            | Self::CrashLoop(service)
            | Self::MostErrors(service) => service,
            Self::Quiet => QUIET_SERVICE,
        }
    }

    /// The name of the rule, for the logs.
    #[must_use]
    pub const fn rule(self) -> &'static str {
        match self {
            Self::ZeroReplicas(_) => "zero_replicas",
            Self::OomKilled(_) => "oom_killed",
            Self::CrashLoop(_) => "crash_loop",
            Self::MostErrors(_) => "most_errors",
            Self::Quiet => "quiet",
        }
    }

    /// What the runbook does about it, with the settings of `repair`.
    #[must_use]
    pub fn plan(self, repair: &Repair) -> Plan {
        let service = self.service();
        let (action, kinds) = match self {
            Self::ZeroReplicas(_) => (
                Some(ToolArgs::Scale(ScaleArgs {
                    service,
                    replicas: repair.replicas,
                })),
                vec![FaultKind::ScaleToZero],
            ),
            Self::OomKilled(_) => (
                Some(ToolArgs::SetMemoryLimit(SetMemoryLimitArgs {
                    service,
                    limit_mib: repair.memory_limit_mib,
                })),
                vec![FaultKind::MemoryStress],
            ),
            Self::CrashLoop(_) => (
                Some(ToolArgs::Rollback(RollbackArgs { service })),
                vec![
                    FaultKind::BadConfig,
                    FaultKind::CpuStress,
                    FaultKind::PacketLoss,
                ],
            ),
            // The faults whose 5xx are counted by the faulty service itself
            // (docs/observability.md, "What each fault looks like"):
            // `http_error`, `pod_kill` and `scale_to_zero` leave it blind.
            Self::MostErrors(_) => (
                None,
                vec![
                    FaultKind::BadConfig,
                    FaultKind::PacketLoss,
                    FaultKind::NetworkLatency,
                ],
            ),
            // The faults of the gateway that leave its 5xx at zero.
            Self::Quiet => (
                None,
                vec![
                    FaultKind::NetworkLatency,
                    FaultKind::HttpError,
                    FaultKind::CpuStress,
                ],
            ),
        };
        Plan {
            finding: self,
            action,
            kinds,
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroReplicas(service) => write!(f, "{service} asks for zero replicas"),
            Self::OomKilled(service) => {
                write!(f, "a container of {service} was killed for its memory")
            }
            Self::CrashLoop(service) => write!(f, "a pod of {service} is in CrashLoopBackOff"),
            Self::MostErrors(service) => write!(f, "{service} answers the most 5xx"),
            Self::Quiet => f.write_str("no pod signal and no 5xx answer"),
        }
    }
}

/// The values of the repairs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repair {
    /// The replicas `scale` asks for: the deployments of the target
    /// application run one each.
    pub replicas: u32,
    /// The memory limit `set_memory_limit` sets, in MiB: well above the
    /// limits of the target application (64 to 96 MiB). The new pods it rolls
    /// out are not followed by the fault, whatever the value.
    pub memory_limit_mib: u32,
}

impl Default for Repair {
    fn default() -> Self {
        Self {
            replicas: 1,
            memory_limit_mib: 256,
        }
    }
}

/// What the runbook does in a round: at most one action, then declarations
/// on the service of the finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The finding the plan comes from.
    pub finding: Finding,
    /// The action, sent before any declaration.
    pub action: Option<ToolArgs>,
    /// The kinds to declare on the service, in order. The next one is
    /// declared only after a `partial` grade: the service is right and the
    /// kind is not.
    pub kinds: Vec<FaultKind>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signals(zero: &[Service], oom: &[Service], crash: &[Service]) -> PodSignals {
        PodSignals {
            zero_replicas: zero.to_vec(),
            oom_killed: oom.to_vec(),
            crash_loop: crash.to_vec(),
        }
    }

    #[test]
    fn zero_replicas_scales_and_declares_scale_to_zero() {
        let finding = Finding::from_pods(&signals(&[Service::Notifier], &[], &[]));
        let plan = finding.unwrap().plan(&Repair::default());

        assert_eq!(plan.finding, Finding::ZeroReplicas(Service::Notifier));
        assert_eq!(
            plan.action,
            Some(ToolArgs::Scale(ScaleArgs {
                service: Service::Notifier,
                replicas: 1
            }))
        );
        assert_eq!(plan.kinds, [FaultKind::ScaleToZero]);
    }

    #[test]
    fn an_oom_kill_raises_the_memory_limit_and_declares_memory_stress() {
        let finding = Finding::from_pods(&signals(&[], &[Service::Tasks], &[Service::Tasks]));
        let plan = finding.unwrap().plan(&Repair::default());

        assert_eq!(plan.finding, Finding::OomKilled(Service::Tasks));
        assert_eq!(
            plan.action,
            Some(ToolArgs::SetMemoryLimit(SetMemoryLimitArgs {
                service: Service::Tasks,
                limit_mib: 256
            }))
        );
        assert_eq!(plan.kinds, [FaultKind::MemoryStress]);
    }

    #[test]
    fn a_crash_loop_rolls_back_and_declares_bad_config_first() {
        let finding = Finding::from_pods(&signals(&[], &[], &[Service::Gateway]));
        let plan = finding.unwrap().plan(&Repair::default());

        assert_eq!(plan.finding, Finding::CrashLoop(Service::Gateway));
        assert_eq!(
            plan.action,
            Some(ToolArgs::Rollback(RollbackArgs {
                service: Service::Gateway
            }))
        );
        assert_eq!(plan.kinds[0], FaultKind::BadConfig);
        assert_eq!(plan.kinds.len(), 3);
    }

    #[test]
    fn the_most_errors_are_declared_without_an_action() {
        let plan = Finding::from_errors(Some(Service::Tasks)).plan(&Repair::default());

        assert_eq!(plan.finding, Finding::MostErrors(Service::Tasks));
        assert_eq!(plan.action, None);
        assert_eq!(
            plan.kinds,
            [
                FaultKind::BadConfig,
                FaultKind::PacketLoss,
                FaultKind::NetworkLatency
            ]
        );
    }

    #[test]
    fn without_errors_the_gateway_is_named_for_a_latency_fault() {
        let plan = Finding::from_errors(None).plan(&Repair::default());

        assert_eq!(plan.finding, Finding::Quiet);
        assert_eq!(plan.finding.service(), Service::Gateway);
        assert_eq!(plan.action, None);
        assert_eq!(
            plan.kinds,
            [
                FaultKind::NetworkLatency,
                FaultKind::HttpError,
                FaultKind::CpuStress
            ]
        );
    }

    #[test]
    fn zero_replicas_comes_first_then_an_oom_kill_then_a_crash_loop() {
        let all = signals(&[Service::Notifier], &[Service::Tasks], &[Service::Gateway]);
        assert_eq!(
            Finding::from_pods(&all),
            Some(Finding::ZeroReplicas(Service::Notifier))
        );
        let no_zero = signals(&[], &[Service::Tasks], &[Service::Gateway]);
        assert_eq!(
            Finding::from_pods(&no_zero),
            Some(Finding::OomKilled(Service::Tasks))
        );
        assert_eq!(Finding::from_pods(&PodSignals::default()), None);
    }

    #[test]
    fn the_first_service_of_a_signal_is_named() {
        let two = signals(&[Service::Tasks, Service::Notifier], &[], &[]);

        assert_eq!(
            Finding::from_pods(&two),
            Some(Finding::ZeroReplicas(Service::Tasks))
        );
    }

    #[test]
    fn every_rule_has_a_name_and_a_sentence() {
        let findings = [
            Finding::ZeroReplicas(Service::Tasks),
            Finding::OomKilled(Service::Tasks),
            Finding::CrashLoop(Service::Tasks),
            Finding::MostErrors(Service::Tasks),
            Finding::Quiet,
        ];
        let rules: Vec<&str> = findings.iter().map(|finding| finding.rule()).collect();

        assert_eq!(
            rules,
            [
                "zero_replicas",
                "oom_killed",
                "crash_loop",
                "most_errors",
                "quiet"
            ]
        );
        assert_eq!(
            Finding::OomKilled(Service::Tasks).to_string(),
            "a container of tasks was killed for its memory"
        );
        assert_eq!(
            Finding::Quiet.to_string(),
            "no pod signal and no 5xx answer"
        );
    }
}
