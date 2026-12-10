//! Applying and removing a fault through the [`Cluster`] trait.
//!
//! A fault goes through three steps, each safe to run again:
//!
//! 1. [`plan`] reads the target and returns an [`Injection`]: what will be
//!    done, and what removing it will need. It writes nothing.
//! 2. [`Injection::apply`] injects the fault.
//! 3. [`Injection::remove`] takes it away.
//!
//! The [`Injection`] is plain data. The caller keeps it between the steps
//! (it serializes), so a fault can be removed by a referee that restarted
//! after applying it.

use std::time::Duration;

use common::{FaultKind, RoundId, Service};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::catalogue::ValidAttack;
use super::chaos::{self, ChaosFault};
use super::tuning;
use crate::cluster::{
    Cluster, ClusterError, CustomObject, Deployment, Description, ObjectRef, ARENA_NAMESPACE,
};

/// How long a Chaos Mesh fault may last before Chaos Mesh stops it by
/// itself, for rounds that last `max_round_duration` at most
/// ([`RoundConfig::max_round_duration`]).
///
/// It is the longest round plus [`tuning::SAFETY_MARGIN`], in whole seconds
/// and never more than [`tuning::MAX_SAFETY_DURATION`]. Chaos Mesh counts it
/// from the creation of the object, which happens inside the round: the
/// fault cannot stop while the round is played, and a fault the referee
/// forgot (a crash) does not last for ever.
///
/// [`RoundConfig::max_round_duration`]: crate::round::RoundConfig::max_round_duration
#[must_use]
pub fn safety_duration(max_round_duration: Duration) -> Duration {
    let partial_second = u64::from(max_round_duration.subsec_nanos() > 0);
    let whole_seconds = max_round_duration.as_secs().saturating_add(partial_second);

    Duration::from_secs(whole_seconds)
        .saturating_add(tuning::SAFETY_MARGIN)
        .min(tuning::MAX_SAFETY_DURATION)
}

/// What a fault becomes in the cluster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mechanism {
    /// A Chaos Mesh object, created with [`Cluster::create_object`].
    Chaos(CustomObject),
    /// An environment variable of the deployment, set with
    /// [`Cluster::set_env_var`].
    EnvVar {
        /// The deployment that is patched.
        service: Service,
        /// Name of the variable.
        name: String,
        /// The wrong value it is given.
        value: String,
    },
    /// A number of replicas, set with [`Cluster::scale`].
    Scale {
        /// The deployment that is scaled.
        service: Service,
        /// The number of replicas it is given: zero.
        replicas: u32,
    },
}

/// One of the two faults that patch the deployment, with what its removal
/// restores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum DeploymentFault {
    /// An environment variable set to `value`. `previous` is the value it
    /// had when the fault was planned, `None` if it was not set.
    BadConfig {
        variable: String,
        value: String,
        previous: Option<String>,
    },
    /// The deployment scaled to zero. `previous_replicas` is the number of
    /// replicas it asked for when the fault was planned.
    ScaleToZero { previous_replicas: u32 },
}

/// What a fault changes: a Chaos Mesh object or the deployment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum Change {
    Chaos(ChaosFault),
    Deployment(DeploymentFault),
}

/// One fault of one round: what [`plan`] decided, [`apply`](Self::apply)
/// injects and [`remove`](Self::remove) takes away.
///
/// It can only be built by [`plan`], from a [`ValidAttack`], or read back
/// from the JSON of one that was. The JSON is the referee's own record, the
/// round and the target followed by the fault and its parameters:
///
/// ```json
/// {
///   "round": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
///   "target": "tasks",
///   "kind": "network_latency",
///   "latency_ms": 600,
///   "expires_after_s": 900
/// }
/// ```
///
/// ```json
/// {
///   "round": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
///   "target": "tasks",
///   "kind": "scale_to_zero",
///   "previous_replicas": 2
/// }
/// ```
///
/// The second fault of a combined attack carries `"second": true`, and its
/// Chaos Mesh object is named `fault-<round id>-2`
/// ([`chaos::second_object_name`]). The field is absent for the first fault,
/// so the records written before combined attacks read as first faults.
///
/// A record that is read back is trusted: its numbers are not checked
/// against the catalogue again. Whatever it holds, the object it generates
/// can only select the pods of its target.
///
/// It names the fault, so like the [`Attack`](common::Attack) it must not
/// reach Blue while the round is played.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Injection {
    round: RoundId,
    target: Service,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    second: bool,
    #[serde(flatten)]
    change: Change,
}

/// What [`Injection::apply`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Applied {
    /// The fault was injected by this call.
    Injected,
    /// The fault was already there, from an earlier call: nothing was done.
    AlreadyInPlace,
}

/// What [`Injection::remove`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Removed {
    /// The fault was taken away by this call.
    Lifted,
    /// There was nothing left of the fault: it was already removed, it was
    /// never applied, or Blue repaired it. Nothing was done.
    NothingLeft,
}

/// Why a fault could not be planned, applied or removed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FaultError {
    /// The cluster client is not bound to the namespace of the game. Faults
    /// are never created anywhere else.
    #[error("faults are only injected in the namespace `{ARENA_NAMESPACE}`, not in `{0}`")]
    WrongNamespace(String),

    /// The target deployment asks for zero replicas: there is no pod to
    /// inject a fault into, and `scale_to_zero` would change nothing.
    #[error("deployment `{0}` asks for no replica: there is nothing to inject a fault into")]
    TargetStopped(Service),

    /// The variable of `bad_config` already has the wrong value: the fault
    /// would change nothing and its removal could not tell what to restore.
    #[error("`{variable}` of deployment `{service}` already has the value `{value}`")]
    AlreadyMisconfigured {
        /// The target deployment.
        service: Service,
        /// The variable of `bad_config` for that service.
        variable: String,
        /// The wrong value, which it already has.
        value: String,
    },

    /// The variable of `bad_config` takes its value from a secret, a config
    /// map or a field: it cannot be overridden with a plain value and put
    /// back afterwards.
    #[error("`{variable}` of deployment `{service}` takes its value from {origin}")]
    UnsupportedVariable {
        /// The target deployment.
        service: Service,
        /// The variable of `bad_config` for that service.
        variable: String,
        /// Where its value comes from, e.g. `secret tasks-db/url`.
        origin: String,
    },

    /// An object with the name of this fault exists and is not this fault:
    /// it does not carry its labels.
    #[error("a {kind} named `{name}` exists and is not the fault of this round")]
    NameTaken {
        /// Kind of the object, e.g. `NetworkChaos`.
        kind: String,
        /// Name of the object.
        name: String,
    },

    /// A cluster operation failed.
    #[error(transparent)]
    Cluster(#[from] ClusterError),
}

/// Prepares the fault of `attack` for `round`, without changing anything.
///
/// It reads the target deployment once, to check that there is something to
/// attack and to record what [`Injection::remove`] will restore: the number
/// of replicas for `scale_to_zero`, the current value of the variable for
/// `bad_config`.
///
/// `max_round_duration` is the longest the round can last; see
/// [`safety_duration`].
///
/// Store the result before applying it. What it recorded cannot be read
/// again once the fault is in place: planning `scale_to_zero` a second time
/// would find zero replicas and be refused.
///
/// # Errors
///
/// - [`FaultError::WrongNamespace`] if `cluster` is not bound to `arena`.
/// - [`FaultError::TargetStopped`] if the deployment asks for no replica.
/// - [`FaultError::AlreadyMisconfigured`] and
///   [`FaultError::UnsupportedVariable`] for `bad_config`, when the variable
///   cannot be changed and put back.
/// - [`FaultError::Cluster`] if the deployment cannot be read.
pub async fn plan(
    cluster: &dyn Cluster,
    round: RoundId,
    attack: &ValidAttack,
    max_round_duration: Duration,
) -> Result<Injection, FaultError> {
    plan_fault(cluster, round, attack, false, max_round_duration).await
}

/// Prepares one fault of `round`, as [`plan`] does: the first fault of the
/// attack, or with `second` the second fault of a combined attack.
///
/// Plan both faults of a combined attack, and store both, before applying
/// either: planning reads what removing a fault restores, which applying
/// the other one could change.
///
/// # Errors
///
/// Those of [`plan`].
pub async fn plan_fault(
    cluster: &dyn Cluster,
    round: RoundId,
    attack: &ValidAttack,
    second: bool,
    max_round_duration: Duration,
) -> Result<Injection, FaultError> {
    in_arena(cluster)?;
    let target = attack.target();
    let deployment = deployment(cluster, target).await?;
    if deployment.replicas.desired == 0 {
        return Err(FaultError::TargetStopped(target));
    }

    // A catalogue can leave a kind without a parameter: the default of the
    // game then applies.
    let intensity = |default: u32| attack.intensity().unwrap_or(default);
    let expires_after_s = safety_duration(max_round_duration).as_secs();

    let change = match attack.kind() {
        FaultKind::PodKill => Change::Chaos(ChaosFault::PodKill { expires_after_s }),
        FaultKind::NetworkLatency => Change::Chaos(ChaosFault::NetworkLatency {
            latency_ms: intensity(tuning::NETWORK_LATENCY_MS.default),
            expires_after_s,
        }),
        FaultKind::PacketLoss => Change::Chaos(ChaosFault::PacketLoss {
            loss_percent: intensity(tuning::PACKET_LOSS_PERCENT.default),
            expires_after_s,
        }),
        FaultKind::HttpError => Change::Chaos(ChaosFault::HttpError { expires_after_s }),
        FaultKind::CpuStress => Change::Chaos(ChaosFault::CpuStress {
            workers: intensity(tuning::CPU_STRESS_WORKERS.default),
            expires_after_s,
        }),
        FaultKind::MemoryStress => Change::Chaos(ChaosFault::MemoryStress {
            mebibytes: intensity(tuning::MEMORY_STRESS_MIB.default),
            expires_after_s,
        }),
        FaultKind::BadConfig => {
            let wrong = tuning::bad_config(target);
            let previous = match variable(&deployment, wrong.variable)? {
                Variable::Unset => None,
                Variable::Value(value) if value == wrong.value => {
                    return Err(FaultError::AlreadyMisconfigured {
                        service: target,
                        variable: wrong.variable.to_owned(),
                        value,
                    });
                }
                Variable::Value(value) => Some(value),
                Variable::From(origin) => {
                    return Err(FaultError::UnsupportedVariable {
                        service: target,
                        variable: wrong.variable.to_owned(),
                        origin,
                    });
                }
            };
            Change::Deployment(DeploymentFault::BadConfig {
                variable: wrong.variable.to_owned(),
                value: wrong.value.to_owned(),
                previous,
            })
        }
        FaultKind::ScaleToZero => Change::Deployment(DeploymentFault::ScaleToZero {
            previous_replicas: deployment.replicas.desired,
        }),
    };

    Ok(Injection {
        round,
        target,
        second,
        change,
    })
}

impl Injection {
    /// The round the fault belongs to.
    #[must_use]
    pub const fn round(&self) -> RoundId {
        self.round
    }

    /// The service the fault is applied to.
    #[must_use]
    pub const fn target(&self) -> Service {
        self.target
    }

    /// Whether this is the second fault of a combined attack.
    #[must_use]
    pub const fn is_second(&self) -> bool {
        self.second
    }

    /// The kind of fault.
    #[must_use]
    pub const fn kind(&self) -> FaultKind {
        match &self.change {
            Change::Chaos(fault) => fault.kind(),
            Change::Deployment(DeploymentFault::BadConfig { .. }) => FaultKind::BadConfig,
            Change::Deployment(DeploymentFault::ScaleToZero { .. }) => FaultKind::ScaleToZero,
        }
    }

    /// The intensity that is applied, in the unit of the kind; `None` for
    /// the kinds without a parameter.
    #[must_use]
    pub const fn intensity(&self) -> Option<u32> {
        match &self.change {
            Change::Chaos(fault) => fault.intensity(),
            Change::Deployment(_) => None,
        }
    }

    /// What the fault becomes in the cluster: the exact object or patch
    /// [`apply`](Self::apply) sends.
    #[must_use]
    pub fn mechanism(&self) -> Mechanism {
        match &self.change {
            Change::Chaos(fault) => {
                Mechanism::Chaos(fault.object(self.round, self.target, self.second))
            }
            Change::Deployment(DeploymentFault::BadConfig {
                variable, value, ..
            }) => Mechanism::EnvVar {
                service: self.target,
                name: variable.clone(),
                value: value.clone(),
            },
            Change::Deployment(DeploymentFault::ScaleToZero { .. }) => Mechanism::Scale {
                service: self.target,
                replicas: 0,
            },
        }
    }

    /// Injects the fault.
    ///
    /// Safe to call again after a failure, including one where the cluster
    /// did the work and the answer was lost: a fault that is already in
    /// place is reported as [`Applied::AlreadyInPlace`] and not injected a
    /// second time.
    ///
    /// # Errors
    ///
    /// - [`FaultError::WrongNamespace`] if `cluster` is not bound to `arena`.
    /// - [`FaultError::NameTaken`] if an object with the name of this fault
    ///   exists without its labels.
    /// - [`FaultError::Cluster`] if a cluster operation fails.
    pub async fn apply(&self, cluster: &dyn Cluster) -> Result<Applied, FaultError> {
        in_arena(cluster)?;

        match self.mechanism() {
            Mechanism::Chaos(object) => match cluster.create_object(&object).await {
                Ok(()) => Ok(Applied::Injected),
                Err(ClusterError::Conflict(_)) => {
                    let ours = cluster.list_objects(&object.kind, &object.labels).await?;
                    if ours.iter().any(|existing| existing.name == object.name) {
                        Ok(Applied::AlreadyInPlace)
                    } else {
                        Err(FaultError::NameTaken {
                            kind: object.kind.kind,
                            name: object.name,
                        })
                    }
                }
                Err(error) => Err(error.into()),
            },
            Mechanism::EnvVar {
                service,
                name,
                value,
            } => {
                let deployment = deployment(cluster, service).await?;
                if variable(&deployment, &name)? == Variable::Value(value.clone()) {
                    return Ok(Applied::AlreadyInPlace);
                }
                cluster.set_env_var(service, &name, Some(&value)).await?;
                Ok(Applied::Injected)
            }
            Mechanism::Scale { service, replicas } => {
                let deployment = deployment(cluster, service).await?;
                if deployment.replicas.desired == replicas {
                    return Ok(Applied::AlreadyInPlace);
                }
                cluster.scale(service, replicas).await?;
                Ok(Applied::Injected)
            }
        }
    }

    /// Takes the fault away.
    ///
    /// Safe to call at any time and any number of times: before the fault
    /// was applied, after it was removed, after Blue repaired it. It only
    /// undoes what is still there:
    ///
    /// - A Chaos Mesh object is deleted. A missing object is not an error.
    /// - For `bad_config`, the variable gets back the value recorded by
    ///   [`plan`] (or is removed, if it was not set) **only if it still has
    ///   the wrong value**. After a rollback by Blue it no longer has it and
    ///   the deployment is left alone. Other changes Blue made to the pod
    ///   template (a memory limit, a restart) are kept: only the variable is
    ///   touched.
    /// - For `scale_to_zero`, the deployment gets back the number of
    ///   replicas recorded by [`plan`] **only if it still asks for zero**.
    ///   A number chosen by Blue is kept.
    ///
    /// # Errors
    ///
    /// - [`FaultError::WrongNamespace`] if `cluster` is not bound to `arena`.
    /// - [`FaultError::Cluster`] if a cluster operation fails.
    pub async fn remove(&self, cluster: &dyn Cluster) -> Result<Removed, FaultError> {
        in_arena(cluster)?;

        match &self.change {
            Change::Chaos(fault) => {
                let name = chaos::object_name_of(self.round, self.second);
                match cluster.delete_object(&fault.resource(), &name).await {
                    Ok(()) => Ok(Removed::Lifted),
                    Err(error) if error.is_not_found() => Ok(Removed::NothingLeft),
                    Err(error) => Err(error.into()),
                }
            }
            Change::Deployment(DeploymentFault::BadConfig {
                variable: name,
                value,
                previous,
            }) => {
                let deployment = deployment(cluster, self.target).await?;
                if variable(&deployment, name)? != Variable::Value(value.clone()) {
                    return Ok(Removed::NothingLeft);
                }
                cluster
                    .set_env_var(self.target, name, previous.as_deref())
                    .await?;
                Ok(Removed::Lifted)
            }
            Change::Deployment(DeploymentFault::ScaleToZero { previous_replicas }) => {
                let deployment = deployment(cluster, self.target).await?;
                if deployment.replicas.desired != 0 {
                    return Ok(Removed::NothingLeft);
                }
                cluster.scale(self.target, *previous_replicas).await?;
                Ok(Removed::Lifted)
            }
        }
    }
}

/// Deletes the Chaos Mesh objects the referee created, those of `round` or,
/// with `None`, those of every round. Returns how many were deleted.
///
/// This is the safety net of a cleanup: it finds the objects by their labels
/// ([`chaos::owned_by_the_referee`]), so it needs no [`Injection`] and also
/// catches what a crashed referee left behind. Objects without those labels
/// are not touched. Safe to call again: an object that disappears meanwhile
/// is not an error.
///
/// The two deployment faults leave no object: they are removed with
/// [`Injection::remove`], and a cleanup restores the deployments from Git.
///
/// # Errors
///
/// - [`FaultError::WrongNamespace`] if `cluster` is not bound to `arena`.
/// - [`FaultError::Cluster`] at the first cluster operation that fails; what
///   was deleted before stays deleted.
pub async fn remove_chaos(
    cluster: &dyn Cluster,
    round: Option<RoundId>,
) -> Result<usize, FaultError> {
    in_arena(cluster)?;
    let labels = chaos::owned_by_the_referee(round);
    let mut deleted = 0;

    for resource in chaos::resources() {
        for object in cluster.list_objects(&resource, &labels).await? {
            match cluster.delete_object(&resource, &object.name).await {
                Ok(()) => deleted += 1,
                Err(error) if error.is_not_found() => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok(deleted)
}

/// Faults are only ever created in the namespace of the game.
fn in_arena(cluster: &dyn Cluster) -> Result<(), FaultError> {
    if cluster.namespace() == ARENA_NAMESPACE {
        Ok(())
    } else {
        Err(FaultError::WrongNamespace(cluster.namespace().to_owned()))
    }
}

async fn deployment(cluster: &dyn Cluster, service: Service) -> Result<Deployment, FaultError> {
    match cluster.describe(&ObjectRef::Deployment(service)).await? {
        Description::Deployment { deployment, .. } => Ok(deployment),
        Description::Pod { .. } => Err(FaultError::Cluster(ClusterError::Malformed(format!(
            "asked for deployment `{service}`, got a pod"
        )))),
    }
}

/// An environment variable of the container of a service, as the pod
/// template has it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Variable {
    /// Not in the template.
    Unset,
    /// Written in the template with this value.
    Value(String),
    /// Read from somewhere else (a secret, a config map, a field).
    From(String),
}

fn variable(deployment: &Deployment, name: &str) -> Result<Variable, FaultError> {
    let container = deployment.template.container_of(deployment.service)?;
    let found = container.env.iter().find(|variable| variable.name == name);

    Ok(match found {
        None => Variable::Unset,
        Some(variable) => match (&variable.value, &variable.value_from) {
            (_, Some(origin)) => Variable::From(origin.clone()),
            // A variable written without a value is the empty string.
            (value, None) => Variable::Value(value.clone().unwrap_or_default()),
        },
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use async_trait::async_trait;
    use common::{Attack, FaultKind, RoundId, Service};
    use serde_json::json;

    use super::{
        plan, remove_chaos, safety_duration, Applied, FaultError, Injection, Mechanism, Removed,
    };
    use crate::cluster::{
        Call, Cluster, ClusterError, CustomKind, CustomObject, Description, EnvVar, Event,
        FakeCluster, LogQuery, MemoryLimit, ObjectRef, Operation, Pod, PodTemplate, Revision,
        Rollback,
    };
    use crate::faults::catalogue::Catalogue;
    use crate::faults::{chaos, tuning};

    const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
    const OTHER_ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02";
    /// The longest round with the default timeouts.
    const TEN_MINUTES: Duration = Duration::from_secs(600);

    /// The eight kinds, each with an intensity inside its bounds.
    const EVERY_KIND: [(FaultKind, Option<u32>); 8] = [
        (FaultKind::PodKill, None),
        (FaultKind::NetworkLatency, Some(600)),
        (FaultKind::PacketLoss, Some(40)),
        (FaultKind::HttpError, None),
        (FaultKind::CpuStress, Some(4)),
        (FaultKind::MemoryStress, Some(512)),
        (FaultKind::BadConfig, None),
        (FaultKind::ScaleToZero, None),
    ];

    fn round() -> RoundId {
        ROUND.parse().unwrap()
    }

    fn other_round() -> RoundId {
        OTHER_ROUND.parse().unwrap()
    }

    async fn planned_for(
        cluster: &dyn Cluster,
        round: RoundId,
        kind: FaultKind,
        target: Service,
        intensity: Option<u32>,
    ) -> Result<Injection, FaultError> {
        let attack = Attack {
            kind,
            target,
            intensity,
            justification: "Because.".to_owned(),
            second: None,
        };
        let attack = Catalogue::standard().validate(&attack).unwrap();

        plan(cluster, round, &attack, TEN_MINUTES).await
    }

    async fn planned(
        cluster: &FakeCluster,
        kind: FaultKind,
        target: Service,
        intensity: Option<u32>,
    ) -> Injection {
        planned_for(cluster, round(), kind, target, intensity)
            .await
            .unwrap()
    }

    /// What a fault may change in the fake cluster: the custom objects, and
    /// for each deployment the replicas it asks for and its pod template.
    #[derive(Debug, PartialEq)]
    struct Snapshot {
        objects: Vec<CustomObject>,
        deployments: Vec<(Service, u32, PodTemplate)>,
    }

    fn snapshot(cluster: &FakeCluster) -> Snapshot {
        Snapshot {
            objects: cluster.objects(),
            deployments: Service::ALL
                .into_iter()
                .filter_map(|service| cluster.deployment(service))
                .map(|deployment| {
                    (
                        deployment.service,
                        deployment.replicas.desired,
                        deployment.template,
                    )
                })
                .collect(),
        }
    }

    fn env(cluster: &FakeCluster, service: Service, name: &str) -> Option<String> {
        cluster.deployment(service).unwrap().template.containers[0]
            .env
            .iter()
            .find(|variable| variable.name == name)
            .map(|variable| variable.value.clone().unwrap_or_default())
    }

    fn replicas(cluster: &FakeCluster, service: Service) -> u32 {
        cluster.deployment(service).unwrap().replicas.desired
    }

    /// The calls that change the cluster, in order.
    fn writes(cluster: &FakeCluster) -> Vec<Call> {
        cluster
            .calls()
            .into_iter()
            .filter(|call| {
                !matches!(
                    call.operation(),
                    Operation::Describe | Operation::ListObjects
                )
            })
            .collect()
    }

    fn down() -> ClusterError {
        ClusterError::Unreachable("timeout".to_owned())
    }

    /// The `tasks` deployment with its variables declared in the manifest.
    fn with_declared_variables(cluster: &FakeCluster) {
        let mut template = FakeCluster::template(Service::Tasks);
        template.containers[0].env = vec![
            EnvVar {
                name: "DATABASE_URL".to_owned(),
                value: None,
                value_from: Some("secret tasks-db/url".to_owned()),
            },
            EnvVar {
                name: "NOTIFIER_TIMEOUT_MS".to_owned(),
                value: Some("2000".to_owned()),
                value_from: None,
            },
        ];
        cluster.add_deployment(Service::Tasks, 2, template);
    }

    #[test]
    fn safety_duration_outlasts_the_longest_round() {
        assert_eq!(safety_duration(TEN_MINUTES), Duration::from_secs(600 + 300));
        assert_eq!(safety_duration(Duration::ZERO), tuning::SAFETY_MARGIN);
        // Whole seconds, rounded up.
        assert_eq!(
            safety_duration(Duration::from_millis(1_500)),
            Duration::from_secs(2 + 300)
        );
        for max_round in [
            Duration::from_secs(1),
            TEN_MINUTES,
            Duration::from_secs(3_600),
        ] {
            assert!(safety_duration(max_round) > max_round);
        }
    }

    #[test]
    fn safety_duration_has_a_ceiling() {
        assert_eq!(
            safety_duration(Duration::from_secs(7 * 86_400)),
            tuning::MAX_SAFETY_DURATION
        );
        assert_eq!(safety_duration(Duration::MAX), tuning::MAX_SAFETY_DURATION);
    }

    #[tokio::test]
    async fn plan_changes_nothing() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let before = snapshot(&cluster);

            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;

            assert_eq!(snapshot(&cluster), before, "{kind}");
            assert_eq!(
                cluster.calls(),
                [Call::Describe(ObjectRef::Deployment(Service::Tasks))],
                "{kind}"
            );
            assert_eq!(injection.round(), round());
            assert_eq!(injection.kind(), kind);
            assert_eq!(injection.target(), Service::Tasks);
            assert_eq!(injection.intensity(), intensity);
        }
    }

    #[tokio::test]
    async fn plan_keeps_the_default_intensity_of_the_attack() {
        let cluster = FakeCluster::healthy();

        let injection = planned(&cluster, FaultKind::PacketLoss, Service::Gateway, None).await;

        assert_eq!(injection.intensity(), Some(40));
    }

    #[tokio::test]
    async fn mechanism_of_the_six_chaos_faults_is_an_object_of_their_resource() {
        let cluster = FakeCluster::healthy();

        for (kind, intensity) in EVERY_KIND {
            let Some(resource) = chaos::resource_of(kind) else {
                continue;
            };

            let injection = planned(&cluster, kind, Service::Notifier, intensity).await;

            let Mechanism::Chaos(object) = injection.mechanism() else {
                panic!("{kind}: expected a Chaos Mesh object");
            };
            assert_eq!(object.kind, resource, "{kind}");
            assert_eq!(object.name, chaos::object_name(round()), "{kind}");
            assert_eq!(
                object.labels,
                chaos::labels(round(), kind, Service::Notifier),
                "{kind}"
            );
            // The fault outlives the ten minutes of the longest round by the
            // safety margin.
            assert_eq!(object.spec.get("duration"), Some(&json!("900s")), "{kind}");
        }
    }

    #[tokio::test]
    async fn the_intensity_of_the_attack_is_what_the_object_carries() {
        let cluster = FakeCluster::healthy();
        let spec = |injection: Injection| match injection.mechanism() {
            Mechanism::Chaos(object) => object.spec,
            other => panic!("expected a Chaos Mesh object, got {other:?}"),
        };

        let latency = planned(
            &cluster,
            FaultKind::NetworkLatency,
            Service::Tasks,
            Some(200),
        )
        .await;
        let loss = planned(&cluster, FaultKind::PacketLoss, Service::Tasks, Some(60)).await;
        let cpu = planned(&cluster, FaultKind::CpuStress, Service::Tasks, Some(8)).await;
        let memory = planned(
            &cluster,
            FaultKind::MemoryStress,
            Service::Tasks,
            Some(1_024),
        )
        .await;
        let default = planned(&cluster, FaultKind::MemoryStress, Service::Tasks, None).await;

        assert_eq!(spec(latency)["delay"]["latency"], json!("200ms"));
        assert_eq!(spec(loss)["loss"]["loss"], json!("60"));
        assert_eq!(spec(cpu)["stressors"]["cpu"]["workers"], json!(8));
        assert_eq!(
            spec(memory)["stressors"]["memory"]["size"],
            json!("1024MiB")
        );
        assert_eq!(
            spec(default)["stressors"]["memory"]["size"],
            json!("512MiB")
        );
    }

    #[tokio::test]
    async fn mechanism_of_a_chaos_fault_is_exact() {
        let cluster = FakeCluster::healthy();

        let injection = planned(
            &cluster,
            FaultKind::NetworkLatency,
            Service::Notifier,
            Some(600),
        )
        .await;

        let Mechanism::Chaos(object) = injection.mechanism() else {
            panic!("expected a Chaos Mesh object");
        };
        assert_eq!(
            serde_json::to_value(&object).unwrap(),
            json!({
                "kind": {
                    "group": "chaos-mesh.org",
                    "version": "v1alpha1",
                    "kind": "NetworkChaos",
                    "plural": "networkchaos"
                },
                "name": "fault-0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
                "labels": {
                    "app.kubernetes.io/managed-by": "referee",
                    "app.kubernetes.io/part-of": "chaos-arena",
                    "arena/fault": "network_latency",
                    "arena/round": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
                    "arena/target": "notifier"
                },
                "spec": {
                    "action": "delay",
                    "mode": "all",
                    "selector": {
                        "namespaces": ["arena"],
                        "labelSelectors": { "app.kubernetes.io/name": "notifier" }
                    },
                    "direction": "to",
                    "delay": { "latency": "600ms", "jitter": "0ms", "correlation": "0" },
                    "duration": "900s"
                }
            })
        );
    }

    #[tokio::test]
    async fn mechanism_of_the_two_deployment_faults() {
        let cluster = FakeCluster::healthy();

        for service in Service::ALL {
            let wrong = tuning::bad_config(service);
            assert_eq!(
                planned(&cluster, FaultKind::BadConfig, service, None)
                    .await
                    .mechanism(),
                Mechanism::EnvVar {
                    service,
                    name: wrong.variable.to_owned(),
                    value: wrong.value.to_owned(),
                }
            );
            assert_eq!(
                planned(&cluster, FaultKind::ScaleToZero, service, None)
                    .await
                    .mechanism(),
                Mechanism::Scale {
                    service,
                    replicas: 0
                }
            );
        }
    }

    #[tokio::test]
    async fn apply_sends_exactly_the_mechanism() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;

            assert_eq!(injection.apply(&cluster).await, Ok(Applied::Injected));

            let expected = match injection.mechanism() {
                Mechanism::Chaos(object) => Call::CreateObject(object),
                Mechanism::EnvVar {
                    service,
                    name,
                    value,
                } => Call::SetEnvVar {
                    service,
                    name,
                    value: Some(value),
                },
                Mechanism::Scale { service, replicas } => Call::Scale { service, replicas },
            };
            assert_eq!(writes(&cluster), [expected], "{kind}");
        }
    }

    #[tokio::test]
    async fn apply_then_remove_leaves_the_cluster_as_it_was() {
        let catalogue = Catalogue::standard();
        for (kind, intensity) in EVERY_KIND {
            let targets = &catalogue.spec(kind).unwrap().targets;
            for &target in targets {
                let cluster = FakeCluster::healthy();
                let before = snapshot(&cluster);
                let injection = planned(&cluster, kind, target, intensity).await;

                assert_eq!(injection.apply(&cluster).await, Ok(Applied::Injected));
                assert_ne!(snapshot(&cluster), before, "{kind} on {target}");

                assert_eq!(injection.remove(&cluster).await, Ok(Removed::Lifted));
                assert_eq!(snapshot(&cluster), before, "{kind} on {target}");
            }
        }
    }

    #[tokio::test]
    async fn the_six_chaos_faults_create_one_object_and_touch_no_deployment() {
        for (kind, intensity) in EVERY_KIND {
            if chaos::resource_of(kind).is_none() {
                continue;
            }
            let cluster = FakeCluster::healthy();
            let deployments = snapshot(&cluster).deployments;
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;

            injection.apply(&cluster).await.unwrap();

            let Mechanism::Chaos(object) = injection.mechanism() else {
                panic!("{kind}: expected a Chaos Mesh object");
            };
            assert_eq!(cluster.objects(), [object], "{kind}");
            assert_eq!(snapshot(&cluster).deployments, deployments, "{kind}");
        }
    }

    #[tokio::test]
    async fn scale_to_zero_stops_the_target_only() {
        let cluster = FakeCluster::healthy();
        cluster.scale(Service::Tasks, 3).await.unwrap();
        let injection = planned(&cluster, FaultKind::ScaleToZero, Service::Tasks, None).await;

        injection.apply(&cluster).await.unwrap();

        assert_eq!(replicas(&cluster, Service::Tasks), 0);
        assert_eq!(replicas(&cluster, Service::Gateway), 2);
        assert_eq!(replicas(&cluster, Service::Notifier), 2);
        assert_eq!(cluster.objects(), []);

        injection.remove(&cluster).await.unwrap();

        // Back to what it had when the fault was planned, not to a default.
        assert_eq!(replicas(&cluster, Service::Tasks), 3);
    }

    #[tokio::test]
    async fn bad_config_sets_the_variable_of_the_target_only() {
        let cluster = FakeCluster::healthy();
        let injection = planned(&cluster, FaultKind::BadConfig, Service::Gateway, None).await;

        injection.apply(&cluster).await.unwrap();

        assert_eq!(
            env(&cluster, Service::Gateway, "UPSTREAM_TIMEOUT_MS").as_deref(),
            Some("1")
        );
        assert_eq!(
            cluster.deployment(Service::Gateway).unwrap().revision,
            Some(2)
        );
        for untouched in [Service::Tasks, Service::Notifier] {
            assert_eq!(
                cluster.deployment(untouched).unwrap().template,
                FakeCluster::template(untouched)
            );
        }

        injection.remove(&cluster).await.unwrap();

        // The variable was not set before: it is removed, and the first
        // ReplicaSet comes back.
        assert_eq!(env(&cluster, Service::Gateway, "UPSTREAM_TIMEOUT_MS"), None);
        let history = cluster.rollout_history(Service::Gateway).await.unwrap();
        let current = history.last().unwrap();
        assert_eq!(
            (current.revision, current.replica_set.as_str()),
            (3, "gateway-rs1")
        );
    }

    #[tokio::test]
    async fn bad_config_restores_the_value_the_manifest_declared() {
        let cluster = FakeCluster::healthy();
        with_declared_variables(&cluster);
        let before = snapshot(&cluster);
        let injection = planned(&cluster, FaultKind::BadConfig, Service::Tasks, None).await;

        injection.apply(&cluster).await.unwrap();
        assert_eq!(
            env(&cluster, Service::Tasks, "NOTIFIER_TIMEOUT_MS").as_deref(),
            Some("1")
        );

        assert_eq!(injection.remove(&cluster).await, Ok(Removed::Lifted));
        assert_eq!(
            env(&cluster, Service::Tasks, "NOTIFIER_TIMEOUT_MS").as_deref(),
            Some("2000")
        );
        assert_eq!(snapshot(&cluster), before);
    }

    #[tokio::test]
    async fn applying_twice_injects_once() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;

            assert_eq!(injection.apply(&cluster).await, Ok(Applied::Injected));
            let injected = snapshot(&cluster);
            let written = writes(&cluster).len();

            assert_eq!(
                injection.apply(&cluster).await,
                Ok(Applied::AlreadyInPlace),
                "{kind}"
            );
            assert_eq!(snapshot(&cluster), injected, "{kind}");
            // A chaos fault tries to create its object again and is told it
            // exists; a deployment fault sees it is in place and writes
            // nothing.
            let retried = usize::from(chaos::resource_of(kind).is_some());
            assert_eq!(writes(&cluster).len(), written + retried, "{kind}");
        }
    }

    #[tokio::test]
    async fn removing_twice_removes_once() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let before = snapshot(&cluster);
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;
            injection.apply(&cluster).await.unwrap();

            assert_eq!(injection.remove(&cluster).await, Ok(Removed::Lifted));
            assert_eq!(
                injection.remove(&cluster).await,
                Ok(Removed::NothingLeft),
                "{kind}"
            );
            assert_eq!(
                injection.remove(&cluster).await,
                Ok(Removed::NothingLeft),
                "{kind}"
            );
            assert_eq!(snapshot(&cluster), before, "{kind}");
        }
    }

    #[tokio::test]
    async fn removing_a_fault_that_was_never_applied_changes_nothing() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let before = snapshot(&cluster);
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;

            assert_eq!(
                injection.remove(&cluster).await,
                Ok(Removed::NothingLeft),
                "{kind}"
            );
            assert_eq!(snapshot(&cluster), before, "{kind}");
        }
    }

    #[tokio::test]
    async fn a_fault_can_be_applied_again_after_it_was_removed() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;
            injection.apply(&cluster).await.unwrap();
            let injected = snapshot(&cluster);
            injection.remove(&cluster).await.unwrap();

            assert_eq!(injection.apply(&cluster).await, Ok(Applied::Injected));
            assert_eq!(snapshot(&cluster), injected, "{kind}");
        }
    }

    #[tokio::test]
    async fn apply_can_be_retried_after_a_failed_write() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let before = snapshot(&cluster);
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;
            let write = match injection.mechanism() {
                Mechanism::Chaos(_) => Operation::CreateObject,
                Mechanism::EnvVar { .. } => Operation::SetEnvVar,
                Mechanism::Scale { .. } => Operation::Scale,
            };
            cluster.fail_next(write, down());

            assert_eq!(
                injection.apply(&cluster).await,
                Err(FaultError::Cluster(down())),
                "{kind}"
            );
            assert_eq!(snapshot(&cluster), before, "{kind}");

            assert_eq!(injection.apply(&cluster).await, Ok(Applied::Injected));
            assert_eq!(injection.remove(&cluster).await, Ok(Removed::Lifted));
            assert_eq!(snapshot(&cluster), before, "{kind}");
        }
    }

    /// The cluster did the work but the answer never came back: the retry
    /// must see the fault and not inject it a second time.
    #[tokio::test]
    async fn apply_after_a_lost_answer_sees_the_fault_in_place() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let before = snapshot(&cluster);
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;
            match injection.mechanism() {
                Mechanism::Chaos(object) => cluster.create_object(&object).await.unwrap(),
                Mechanism::EnvVar {
                    service,
                    name,
                    value,
                } => cluster
                    .set_env_var(service, &name, Some(&value))
                    .await
                    .unwrap(),
                Mechanism::Scale { service, replicas } => {
                    cluster.scale(service, replicas).await.unwrap();
                }
            }
            let injected = snapshot(&cluster);

            assert_eq!(
                injection.apply(&cluster).await,
                Ok(Applied::AlreadyInPlace),
                "{kind}"
            );
            assert_eq!(snapshot(&cluster), injected, "{kind}");

            // And what was recorded before the write still restores it.
            assert_eq!(injection.remove(&cluster).await, Ok(Removed::Lifted));
            assert_eq!(snapshot(&cluster), before, "{kind}");
        }
    }

    #[tokio::test]
    async fn apply_refuses_to_adopt_an_object_that_is_not_its_fault() {
        let cluster = FakeCluster::healthy();
        let injection = planned(&cluster, FaultKind::PacketLoss, Service::Tasks, Some(40)).await;
        let foreign = CustomObject {
            kind: chaos::network_chaos(),
            name: chaos::object_name(round()),
            labels: BTreeMap::new(),
            spec: json!({ "action": "partition" }),
        };
        cluster.create_object(&foreign).await.unwrap();

        assert_eq!(
            injection.apply(&cluster).await,
            Err(FaultError::NameTaken {
                kind: "NetworkChaos".to_owned(),
                name: "fault-0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01".to_owned(),
            })
        );
        assert_eq!(cluster.objects(), [foreign]);
    }

    #[tokio::test]
    async fn apply_reports_a_failed_check_after_a_conflict() {
        let cluster = FakeCluster::healthy();
        let injection = planned(&cluster, FaultKind::PacketLoss, Service::Tasks, Some(40)).await;
        injection.apply(&cluster).await.unwrap();
        cluster.fail_next(Operation::ListObjects, down());

        assert_eq!(
            injection.apply(&cluster).await,
            Err(FaultError::Cluster(down()))
        );
    }

    #[tokio::test]
    async fn remove_can_be_retried_after_a_failed_write() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let before = snapshot(&cluster);
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;
            injection.apply(&cluster).await.unwrap();
            let injected = snapshot(&cluster);
            let write = match injection.mechanism() {
                Mechanism::Chaos(_) => Operation::DeleteObject,
                Mechanism::EnvVar { .. } => Operation::SetEnvVar,
                Mechanism::Scale { .. } => Operation::Scale,
            };
            cluster.fail_next(write, down());

            assert_eq!(
                injection.remove(&cluster).await,
                Err(FaultError::Cluster(down())),
                "{kind}"
            );
            assert_eq!(snapshot(&cluster), injected, "{kind}");

            assert_eq!(injection.remove(&cluster).await, Ok(Removed::Lifted));
            assert_eq!(snapshot(&cluster), before, "{kind}");
        }
    }

    #[tokio::test]
    async fn reads_that_fail_are_reported_and_change_nothing() {
        let cluster = FakeCluster::healthy();
        let before = snapshot(&cluster);
        cluster.fail_next(Operation::Describe, down());
        assert_eq!(
            planned_for(
                &cluster,
                round(),
                FaultKind::BadConfig,
                Service::Tasks,
                None
            )
            .await,
            Err(FaultError::Cluster(down()))
        );

        let injection = planned(&cluster, FaultKind::BadConfig, Service::Tasks, None).await;
        cluster.fail_next(Operation::Describe, down());
        assert_eq!(
            injection.apply(&cluster).await,
            Err(FaultError::Cluster(down()))
        );
        cluster.fail_next(Operation::Describe, down());
        assert_eq!(
            injection.remove(&cluster).await,
            Err(FaultError::Cluster(down()))
        );
        assert_eq!(snapshot(&cluster), before);
        assert_eq!(writes(&cluster), []);
    }

    #[tokio::test]
    async fn a_scale_by_blue_is_kept_when_the_fault_is_removed() {
        let cluster = FakeCluster::healthy();
        let injection = planned(&cluster, FaultKind::ScaleToZero, Service::Tasks, None).await;
        injection.apply(&cluster).await.unwrap();

        // Blue repairs with one replica more than before the fault.
        cluster.scale(Service::Tasks, 3).await.unwrap();

        assert_eq!(injection.remove(&cluster).await, Ok(Removed::NothingLeft));
        assert_eq!(replicas(&cluster, Service::Tasks), 3);
        assert_eq!(
            writes(&cluster),
            [
                Call::Scale {
                    service: Service::Tasks,
                    replicas: 0
                },
                Call::Scale {
                    service: Service::Tasks,
                    replicas: 3
                },
            ]
        );
    }

    #[tokio::test]
    async fn a_rollback_by_blue_is_not_undone_or_applied_twice() {
        let cluster = FakeCluster::healthy();
        with_declared_variables(&cluster);
        let healthy = cluster.deployment(Service::Tasks).unwrap().template;
        let injection = planned(&cluster, FaultKind::BadConfig, Service::Tasks, None).await;
        injection.apply(&cluster).await.unwrap();

        // Blue repairs: the previous pod template is the one before the
        // fault.
        cluster.rollback(Service::Tasks).await.unwrap();
        let repaired = cluster.deployment(Service::Tasks).unwrap();
        assert_eq!(repaired.template, healthy);

        assert_eq!(injection.remove(&cluster).await, Ok(Removed::NothingLeft));

        assert_eq!(cluster.deployment(Service::Tasks), Some(repaired));
        assert_eq!(
            writes(&cluster),
            [
                Call::SetEnvVar {
                    service: Service::Tasks,
                    name: "NOTIFIER_TIMEOUT_MS".to_owned(),
                    value: Some("1".to_owned()),
                },
                Call::Rollback(Service::Tasks),
            ]
        );
    }

    #[tokio::test]
    async fn a_second_rollback_brings_the_fault_back_and_removal_still_lifts_it() {
        let cluster = FakeCluster::healthy();
        with_declared_variables(&cluster);
        let healthy = cluster.deployment(Service::Tasks).unwrap().template;
        let injection = planned(&cluster, FaultKind::BadConfig, Service::Tasks, None).await;
        injection.apply(&cluster).await.unwrap();

        // The second rollback undoes the first: the wrong value is back.
        cluster.rollback(Service::Tasks).await.unwrap();
        cluster.rollback(Service::Tasks).await.unwrap();
        assert_eq!(
            env(&cluster, Service::Tasks, "NOTIFIER_TIMEOUT_MS").as_deref(),
            Some("1")
        );

        assert_eq!(injection.remove(&cluster).await, Ok(Removed::Lifted));
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().template,
            healthy
        );
    }

    #[tokio::test]
    async fn other_repairs_by_blue_are_kept_when_bad_config_is_removed() {
        let cluster = FakeCluster::healthy();
        let injection = planned(&cluster, FaultKind::BadConfig, Service::Gateway, None).await;
        injection.apply(&cluster).await.unwrap();

        // Blue tries a restart and a larger memory limit: neither fixes the
        // variable, and both are its own changes to the pod template.
        cluster.restart(Service::Gateway).await.unwrap();
        cluster
            .set_memory_limit(Service::Gateway, MemoryLimit::from_mebibytes(512))
            .await
            .unwrap();
        cluster.scale(Service::Gateway, 4).await.unwrap();
        let restarted_at = cluster
            .deployment(Service::Gateway)
            .unwrap()
            .template
            .restarted_at;
        assert!(restarted_at.is_some());

        assert_eq!(injection.remove(&cluster).await, Ok(Removed::Lifted));

        let deployment = cluster.deployment(Service::Gateway).unwrap();
        let mut expected = FakeCluster::template(Service::Gateway);
        expected.containers[0].resources.memory_limit = Some("512Mi".to_owned());
        expected.restarted_at = restarted_at;
        assert_eq!(deployment.template, expected);
        assert_eq!(deployment.replicas.desired, 4);
    }

    #[tokio::test]
    async fn blue_replacing_the_pods_does_not_break_the_removal_of_a_chaos_fault() {
        let cluster = FakeCluster::healthy();
        let injection = planned(&cluster, FaultKind::CpuStress, Service::Notifier, Some(4)).await;
        injection.apply(&cluster).await.unwrap();

        cluster.restart(Service::Notifier).await.unwrap();
        let restarted = cluster.deployment(Service::Notifier);

        assert_eq!(injection.remove(&cluster).await, Ok(Removed::Lifted));
        assert_eq!(cluster.objects(), []);
        assert_eq!(cluster.deployment(Service::Notifier), restarted);
    }

    #[tokio::test]
    async fn plan_refuses_a_deployment_without_replica() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            cluster.scale(Service::Tasks, 0).await.unwrap();

            assert_eq!(
                planned_for(&cluster, round(), kind, Service::Tasks, intensity).await,
                Err(FaultError::TargetStopped(Service::Tasks)),
                "{kind}"
            );
        }
    }

    #[tokio::test]
    async fn plan_refuses_a_variable_that_is_already_wrong() {
        let cluster = FakeCluster::healthy();
        cluster
            .set_env_var(Service::Notifier, "NOTIFY_DELAY_MS", Some("5000"))
            .await
            .unwrap();

        assert_eq!(
            planned_for(
                &cluster,
                round(),
                FaultKind::BadConfig,
                Service::Notifier,
                None
            )
            .await,
            Err(FaultError::AlreadyMisconfigured {
                service: Service::Notifier,
                variable: "NOTIFY_DELAY_MS".to_owned(),
                value: "5000".to_owned(),
            })
        );
    }

    #[tokio::test]
    async fn plan_refuses_a_variable_that_comes_from_a_secret() {
        let cluster = FakeCluster::healthy();
        let mut template = FakeCluster::template(Service::Tasks);
        template.containers[0].env = vec![EnvVar {
            name: "NOTIFIER_TIMEOUT_MS".to_owned(),
            value: None,
            value_from: Some("configmap tasks/notifier-timeout".to_owned()),
        }];
        cluster.add_deployment(Service::Tasks, 2, template);

        assert_eq!(
            planned_for(
                &cluster,
                round(),
                FaultKind::BadConfig,
                Service::Tasks,
                None
            )
            .await,
            Err(FaultError::UnsupportedVariable {
                service: Service::Tasks,
                variable: "NOTIFIER_TIMEOUT_MS".to_owned(),
                origin: "configmap tasks/notifier-timeout".to_owned(),
            })
        );
    }

    #[tokio::test]
    async fn a_variable_declared_without_a_value_is_restored_as_empty() {
        let cluster = FakeCluster::healthy();
        let mut template = FakeCluster::template(Service::Notifier);
        template.containers[0].env = vec![EnvVar {
            name: "NOTIFY_DELAY_MS".to_owned(),
            value: None,
            value_from: None,
        }];
        cluster.add_deployment(Service::Notifier, 2, template);
        let injection = planned(&cluster, FaultKind::BadConfig, Service::Notifier, None).await;

        injection.apply(&cluster).await.unwrap();
        injection.remove(&cluster).await.unwrap();

        assert_eq!(
            cluster.calls().last(),
            Some(&Call::SetEnvVar {
                service: Service::Notifier,
                name: "NOTIFY_DELAY_MS".to_owned(),
                value: Some(String::new()),
            })
        );
    }

    #[tokio::test]
    async fn plan_reports_a_missing_or_ambiguous_deployment() {
        let empty = FakeCluster::new();
        assert_eq!(
            planned_for(&empty, round(), FaultKind::PodKill, Service::Tasks, None).await,
            Err(FaultError::Cluster(ClusterError::not_found(
                "Deployment",
                "tasks"
            )))
        );

        let cluster = FakeCluster::healthy();
        let mut template = FakeCluster::template(Service::Tasks);
        template.containers[0].name = "app".to_owned();
        template.containers.push(template.containers[0].clone());
        template.containers[1].name = "proxy".to_owned();
        cluster.add_deployment(Service::Tasks, 2, template);
        assert_eq!(
            planned_for(
                &cluster,
                round(),
                FaultKind::BadConfig,
                Service::Tasks,
                None
            )
            .await,
            Err(FaultError::Cluster(ClusterError::AmbiguousContainer {
                service: Service::Tasks,
                containers: vec!["app".to_owned(), "proxy".to_owned()],
            }))
        );
    }

    #[tokio::test]
    async fn injection_json() {
        let cluster = FakeCluster::healthy();
        with_declared_variables(&cluster);
        let record = |injection: &Injection| serde_json::to_value(injection).unwrap();

        let chaos = planned(&cluster, FaultKind::NetworkLatency, Service::Tasks, None).await;
        let killed = planned(&cluster, FaultKind::PodKill, Service::Tasks, None).await;
        let bad_config = planned(&cluster, FaultKind::BadConfig, Service::Tasks, None).await;
        let unset = planned(&cluster, FaultKind::BadConfig, Service::Gateway, None).await;
        let stopped = planned(&cluster, FaultKind::ScaleToZero, Service::Tasks, None).await;

        assert_eq!(
            record(&chaos),
            json!({
                "round": ROUND,
                "target": "tasks",
                "kind": "network_latency",
                "latency_ms": 600,
                "expires_after_s": 900
            })
        );
        assert_eq!(
            record(&killed),
            json!({ "round": ROUND, "target": "tasks", "kind": "pod_kill", "expires_after_s": 900 })
        );
        assert_eq!(
            record(&bad_config),
            json!({
                "round": ROUND,
                "target": "tasks",
                "kind": "bad_config",
                "variable": "NOTIFIER_TIMEOUT_MS",
                "value": "1",
                "previous": "2000"
            })
        );
        assert_eq!(
            record(&unset),
            json!({
                "round": ROUND,
                "target": "gateway",
                "kind": "bad_config",
                "variable": "UPSTREAM_TIMEOUT_MS",
                "value": "1",
                "previous": null
            })
        );
        assert_eq!(
            record(&stopped),
            json!({
                "round": ROUND,
                "target": "tasks",
                "kind": "scale_to_zero",
                "previous_replicas": 2
            })
        );
    }

    /// The second fault of a combined attack: the same record with
    /// `"second": true`, its own object, applied and removed without
    /// touching the first fault.
    #[tokio::test]
    async fn the_second_fault_of_a_combined_attack_has_its_own_object() {
        let cluster = FakeCluster::healthy();
        let catalogue = Catalogue::standard();
        let valid = |kind, target| {
            catalogue
                .validate_fault(&common::Fault {
                    kind,
                    target,
                    intensity: None,
                })
                .unwrap()
        };
        let first = plan(
            &cluster,
            round(),
            &valid(FaultKind::HttpError, Service::Tasks),
            TEN_MINUTES,
        )
        .await
        .unwrap();
        let second = super::plan_fault(
            &cluster,
            round(),
            &valid(FaultKind::HttpError, Service::Notifier),
            true,
            TEN_MINUTES,
        )
        .await
        .unwrap();

        assert!(!first.is_second() && second.is_second());
        assert_eq!(
            serde_json::to_value(&second).unwrap(),
            json!({
                "round": ROUND,
                "target": "notifier",
                "second": true,
                "kind": "http_error",
                "expires_after_s": 900
            })
        );
        let read: Injection =
            serde_json::from_value(serde_json::to_value(&second).unwrap()).unwrap();
        assert_eq!(read, second);

        first.apply(&cluster).await.unwrap();
        assert_eq!(second.apply(&cluster).await, Ok(Applied::Injected));
        let mut names: Vec<String> = cluster
            .objects()
            .into_iter()
            .map(|object| object.name)
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                chaos::object_name(round()),
                chaos::second_object_name(round())
            ]
        );

        assert_eq!(second.remove(&cluster).await, Ok(Removed::Lifted));
        let left: Vec<String> = cluster
            .objects()
            .into_iter()
            .map(|object| object.name)
            .collect();
        assert_eq!(left, [chaos::object_name(round())]);
        assert_eq!(second.remove(&cluster).await, Ok(Removed::NothingLeft));
    }

    /// The referee restarted between the two steps: the fault is removed
    /// from what was stored, not from memory.
    #[tokio::test]
    async fn a_fault_is_removed_from_its_stored_record() {
        for (kind, intensity) in EVERY_KIND {
            let cluster = FakeCluster::healthy();
            let before = snapshot(&cluster);
            let injection = planned(&cluster, kind, Service::Notifier, intensity).await;
            injection.apply(&cluster).await.unwrap();
            let stored = serde_json::to_string(&injection).unwrap();

            let read: Injection = serde_json::from_str(&stored).unwrap();

            assert_eq!(read, injection, "{kind}");
            assert_eq!(read.remove(&cluster).await, Ok(Removed::Lifted));
            assert_eq!(snapshot(&cluster), before, "{kind}");
        }
    }

    #[test]
    fn a_record_that_is_not_a_fault_cannot_be_read() {
        let records = [
            // A deployment fault with the parameters of a chaos fault.
            json!({ "round": ROUND, "target": "tasks", "kind": "scale_to_zero", "expires_after_s": 900 }),
            // A chaos fault without its parameter, or without its lifetime.
            json!({ "round": ROUND, "target": "tasks", "kind": "network_latency", "expires_after_s": 900 }),
            json!({ "round": ROUND, "target": "tasks", "kind": "pod_kill" }),
            json!({ "round": ROUND, "target": "tasks", "kind": "disk_full" }),
            json!({ "round": ROUND, "target": "postgres", "kind": "pod_kill" }),
            json!({ "round": ROUND, "target": "tasks" }),
        ];

        for record in records {
            assert!(
                serde_json::from_value::<Injection>(record.clone()).is_err(),
                "{record}"
            );
        }
    }

    fn labelled(kind: &CustomKind, name: &str, round: Option<RoundId>) -> CustomObject {
        CustomObject {
            kind: kind.clone(),
            name: name.to_owned(),
            labels: chaos::owned_by_the_referee(round),
            spec: json!({}),
        }
    }

    #[tokio::test]
    async fn remove_chaos_deletes_the_objects_of_a_round_by_label() {
        let cluster = FakeCluster::healthy();
        let ours = planned(&cluster, FaultKind::HttpError, Service::Tasks, None).await;
        ours.apply(&cluster).await.unwrap();
        let theirs = planned_for(
            &cluster,
            other_round(),
            FaultKind::MemoryStress,
            Service::Gateway,
            Some(256),
        )
        .await
        .unwrap();
        theirs.apply(&cluster).await.unwrap();
        // Left by a crashed referee, under a name no record remembers.
        let forgotten = labelled(&chaos::pod_chaos(), "forgotten", Some(round()));
        cluster.create_object(&forgotten).await.unwrap();
        // Created by someone else: no label of the referee.
        let manual = CustomObject {
            kind: chaos::network_chaos(),
            name: "smoke-network-delay".to_owned(),
            labels: BTreeMap::from([("arena/round".to_owned(), ROUND.to_owned())]),
            spec: json!({ "action": "delay" }),
        };
        cluster.create_object(&manual).await.unwrap();

        assert_eq!(remove_chaos(&cluster, Some(round())).await, Ok(2));

        let Mechanism::Chaos(other) = theirs.mechanism() else {
            panic!("expected a Chaos Mesh object");
        };
        assert_eq!(cluster.objects(), [other, manual.clone()]);
        // Nothing left of the round: the removal of its fault has nothing
        // to do, and a second sweep neither.
        assert_eq!(ours.remove(&cluster).await, Ok(Removed::NothingLeft));
        assert_eq!(remove_chaos(&cluster, Some(round())).await, Ok(0));

        assert_eq!(remove_chaos(&cluster, None).await, Ok(1));
        assert_eq!(cluster.objects(), [manual]);
    }

    #[tokio::test]
    async fn remove_chaos_looks_at_the_four_resources_with_the_label_of_the_referee() {
        let cluster = FakeCluster::healthy();

        assert_eq!(remove_chaos(&cluster, Some(round())).await, Ok(0));

        let labels = BTreeMap::from([
            (
                "app.kubernetes.io/managed-by".to_owned(),
                "referee".to_owned(),
            ),
            ("arena/round".to_owned(), ROUND.to_owned()),
        ]);
        let expected: Vec<Call> = chaos::resources()
            .into_iter()
            .map(|kind| Call::ListObjects {
                kind,
                labels: labels.clone(),
            })
            .collect();
        assert_eq!(cluster.calls(), expected);
    }

    #[tokio::test]
    async fn remove_chaos_finds_every_kind_of_fault() {
        for (kind, intensity) in EVERY_KIND {
            if chaos::resource_of(kind).is_none() {
                continue;
            }
            let cluster = FakeCluster::healthy();
            let injection = planned(&cluster, kind, Service::Tasks, intensity).await;
            injection.apply(&cluster).await.unwrap();

            assert_eq!(remove_chaos(&cluster, Some(round())).await, Ok(1), "{kind}");
            assert_eq!(cluster.objects(), [], "{kind}");
        }
    }

    #[tokio::test]
    async fn remove_chaos_leaves_the_deployment_faults_to_their_record() {
        let cluster = FakeCluster::healthy();
        let injection = planned(&cluster, FaultKind::ScaleToZero, Service::Tasks, None).await;
        injection.apply(&cluster).await.unwrap();

        assert_eq!(remove_chaos(&cluster, None).await, Ok(0));
        assert_eq!(replicas(&cluster, Service::Tasks), 0);
    }

    #[tokio::test]
    async fn remove_chaos_stops_at_the_first_failure_and_can_be_run_again() {
        let cluster = FakeCluster::healthy();
        let pod_kill = labelled(&chaos::pod_chaos(), "a", Some(round()));
        let stress = labelled(&chaos::stress_chaos(), "b", Some(round()));
        cluster.create_object(&pod_kill).await.unwrap();
        cluster.create_object(&stress).await.unwrap();
        cluster.fail_next(
            Operation::DeleteObject,
            ClusterError::not_found("PodChaos", "a"),
        );
        cluster.fail_next(Operation::DeleteObject, down());

        // The first object is reported as already gone, which is fine; the
        // second deletion fails.
        assert_eq!(
            remove_chaos(&cluster, Some(round())).await,
            Err(FaultError::Cluster(down()))
        );
        assert_eq!(cluster.objects(), [pod_kill, stress]);

        assert_eq!(remove_chaos(&cluster, Some(round())).await, Ok(2));
        assert_eq!(cluster.objects(), []);
    }

    /// A cluster client bound to another namespace than `arena`.
    struct Elsewhere(FakeCluster);

    #[async_trait]
    impl Cluster for Elsewhere {
        fn namespace(&self) -> &str {
            "arena-system"
        }

        async fn list_pods(&self, service: Option<Service>) -> Result<Vec<Pod>, ClusterError> {
            self.0.list_pods(service).await
        }

        async fn logs(&self, query: &LogQuery) -> Result<String, ClusterError> {
            self.0.logs(query).await
        }

        async fn list_events(&self, about: Option<&ObjectRef>) -> Result<Vec<Event>, ClusterError> {
            self.0.list_events(about).await
        }

        async fn describe(&self, object: &ObjectRef) -> Result<Description, ClusterError> {
            self.0.describe(object).await
        }

        async fn rollout_history(&self, service: Service) -> Result<Vec<Revision>, ClusterError> {
            self.0.rollout_history(service).await
        }

        async fn scale(&self, service: Service, replicas: u32) -> Result<(), ClusterError> {
            self.0.scale(service, replicas).await
        }

        async fn restart(&self, service: Service) -> Result<(), ClusterError> {
            self.0.restart(service).await
        }

        async fn rollback(&self, service: Service) -> Result<Rollback, ClusterError> {
            self.0.rollback(service).await
        }

        async fn set_memory_limit(
            &self,
            service: Service,
            limit: MemoryLimit,
        ) -> Result<(), ClusterError> {
            self.0.set_memory_limit(service, limit).await
        }

        async fn set_env_var(
            &self,
            service: Service,
            name: &str,
            value: Option<&str>,
        ) -> Result<(), ClusterError> {
            self.0.set_env_var(service, name, value).await
        }

        async fn scale_spare(&self, service: Service, replicas: u32) -> Result<(), ClusterError> {
            self.0.scale_spare(service, replicas).await
        }

        async fn create_object(&self, object: &CustomObject) -> Result<(), ClusterError> {
            self.0.create_object(object).await
        }

        async fn delete_object(&self, kind: &CustomKind, name: &str) -> Result<(), ClusterError> {
            self.0.delete_object(kind, name).await
        }

        async fn list_objects(
            &self,
            kind: &CustomKind,
            labels: &BTreeMap<String, String>,
        ) -> Result<Vec<CustomObject>, ClusterError> {
            self.0.list_objects(kind, labels).await
        }
    }

    #[tokio::test]
    async fn nothing_is_done_through_a_client_of_another_namespace() {
        fn wrong<T>() -> Result<T, FaultError> {
            Err(FaultError::WrongNamespace("arena-system".to_owned()))
        }

        for (kind, intensity) in EVERY_KIND {
            let arena = FakeCluster::healthy();
            let injection = planned(&arena, kind, Service::Tasks, intensity).await;
            let elsewhere = Elsewhere(FakeCluster::healthy());

            assert_eq!(
                planned_for(&elsewhere, round(), kind, Service::Tasks, intensity).await,
                wrong(),
                "{kind}"
            );
            assert_eq!(injection.apply(&elsewhere).await, wrong(), "{kind}");
            assert_eq!(injection.remove(&elsewhere).await, wrong(), "{kind}");
            assert_eq!(remove_chaos(&elsewhere, None).await, wrong(), "{kind}");
            assert_eq!(elsewhere.0.calls(), [], "{kind}");
        }
    }

    #[test]
    fn messages_are_readable() {
        let cases = [
            (
                FaultError::WrongNamespace("arena-system".to_owned()),
                "faults are only injected in the namespace `arena`, not in `arena-system`",
            ),
            (
                FaultError::TargetStopped(Service::Tasks),
                "deployment `tasks` asks for no replica: there is nothing to inject a fault into",
            ),
            (
                FaultError::AlreadyMisconfigured {
                    service: Service::Gateway,
                    variable: "UPSTREAM_TIMEOUT_MS".to_owned(),
                    value: "1".to_owned(),
                },
                "`UPSTREAM_TIMEOUT_MS` of deployment `gateway` already has the value `1`",
            ),
            (
                FaultError::UnsupportedVariable {
                    service: Service::Tasks,
                    variable: "NOTIFIER_TIMEOUT_MS".to_owned(),
                    origin: "secret tasks/timeout".to_owned(),
                },
                "`NOTIFIER_TIMEOUT_MS` of deployment `tasks` takes its value from secret tasks/timeout",
            ),
            (
                FaultError::NameTaken {
                    kind: "NetworkChaos".to_owned(),
                    name: "fault-1".to_owned(),
                },
                "a NetworkChaos named `fault-1` exists and is not the fault of this round",
            ),
            (
                FaultError::Cluster(ClusterError::Forbidden("no".to_owned())),
                "forbidden by the API server: no",
            ),
        ];

        for (error, message) in cases {
            assert_eq!(error.to_string(), message);
        }
    }
}
