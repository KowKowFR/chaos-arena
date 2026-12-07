//! The inputs and outputs of the cluster operations.
//!
//! These are the referee's own, small types: no Kubernetes object crosses the
//! [`Cluster`](super::Cluster) trait. The outputs implement `Serialize` so a
//! tool can hand them to an agent as JSON; field names and enum values are
//! `snake_case`, like the rest of the project.

use std::collections::BTreeMap;
use std::fmt;

use common::{Service, Timestamp};
use serde::Serialize;

use super::ClusterError;

/// An object an agent can look at: a deployment of the target application or
/// one of the pods of the namespace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ObjectRef {
    /// The deployment of a service. Its name is the name of the service.
    Deployment(Service),
    /// A pod, by name.
    Pod(String),
}

impl ObjectRef {
    /// The Kubernetes kind of the object: `"Deployment"` or `"Pod"`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Deployment(_) => "Deployment",
            Self::Pod(_) => "Pod",
        }
    }

    /// The name of the object in the namespace.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Deployment(service) => service.as_str(),
            Self::Pod(name) => name,
        }
    }
}

/// The phase of a pod, as Kubernetes reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PodPhase {
    /// Accepted by the cluster, but not every container is running yet.
    Pending,
    /// Bound to a node, with at least one container running or restarting.
    Running,
    /// Every container ended successfully.
    Succeeded,
    /// Every container ended and at least one failed.
    Failed,
    /// The phase is missing or is not one of the four above.
    Unknown,
}

/// A pod of the namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pod {
    /// Name of the pod.
    pub name: String,
    /// Phase reported by Kubernetes.
    pub phase: PodPhase,
    /// One-word summary, the `STATUS` column of `kubectl get pods`:
    /// `Running`, `CrashLoopBackOff`, `OOMKilled`, `Terminating`, ...
    pub status: String,
    /// Node the pod runs on, once scheduled.
    pub node: Option<String>,
    /// When the pod was started by its node.
    pub started_at: Option<Timestamp>,
    /// The containers of the pod. Empty until the node reports them.
    pub containers: Vec<Container>,
}

impl Pod {
    /// Number of containers that pass their readiness probe.
    #[must_use]
    pub fn ready_containers(&self) -> usize {
        self.containers
            .iter()
            .filter(|container| container.ready)
            .count()
    }

    /// Whether the pod has containers and all of them are ready.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        !self.containers.is_empty() && self.ready_containers() == self.containers.len()
    }

    /// Total number of container restarts.
    #[must_use]
    pub fn restarts(&self) -> u32 {
        self.containers
            .iter()
            .map(|container| container.restarts)
            .fold(0, u32::saturating_add)
    }
}

/// A container of a [`Pod`], as its node reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Container {
    /// Name of the container.
    pub name: String,
    /// Image the container runs.
    pub image: String,
    /// Whether the container passes its readiness probe.
    pub ready: bool,
    /// How many times the container was restarted.
    pub restarts: u32,
    /// What the container is doing now.
    pub state: ContainerState,
    /// How the previous run of the container ended, if it was restarted.
    /// This is where `OOMKilled` shows up while the container is waiting in
    /// `CrashLoopBackOff`.
    pub last_termination: Option<Termination>,
}

/// The current state of a [`Container`].
///
/// In JSON it is an object tagged by `state`, e.g.
/// `{ "state": "waiting", "reason": "CrashLoopBackOff", "message": null }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ContainerState {
    /// Not running yet, or waiting to be restarted.
    Waiting {
        /// Why, e.g. `ContainerCreating`, `CrashLoopBackOff`,
        /// `ImagePullBackOff`.
        reason: Option<String>,
        /// Details given by the node.
        message: Option<String>,
    },
    /// Running.
    Running {
        /// Since when.
        started_at: Option<Timestamp>,
    },
    /// Ended and not restarted yet.
    Terminated(Termination),
    /// The node has not reported a state.
    Unknown,
}

/// How a run of a container ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Termination {
    /// Why, e.g. `OOMKilled`, `Error`, `Completed`.
    pub reason: Option<String>,
    /// Exit code of the process.
    pub exit_code: i32,
    /// When it ended.
    pub finished_at: Option<Timestamp>,
}

/// Whether an [`Event`] is routine or signals a problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Routine information (`Scheduled`, `Pulled`, `ScalingReplicaSet`, ...).
    Normal,
    /// Something went wrong (`BackOff`, `Unhealthy`, `FailedScheduling`,
    /// ...).
    Warning,
}

/// A Kubernetes event of the namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Event {
    /// Routine or problem.
    pub kind: EventKind,
    /// Short machine-readable reason, e.g. `BackOff`.
    pub reason: String,
    /// What happened, in a sentence.
    pub message: String,
    /// Kind of the object the event is about, e.g. `Pod`.
    pub object_kind: String,
    /// Name of the object the event is about.
    pub object_name: String,
    /// How many times the event occurred.
    pub count: u32,
    /// When it last occurred.
    pub last_seen: Option<Timestamp>,
}

/// The replica counts of a deployment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Replicas {
    /// How many pods the deployment asks for.
    pub desired: u32,
    /// How many pods run the current pod template.
    pub updated: u32,
    /// How many pods are ready.
    pub ready: u32,
    /// How many pods have been ready long enough to serve.
    pub available: u32,
}

/// A condition of a deployment (`Available`, `Progressing`,
/// `ReplicaFailure`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Condition {
    /// Name of the condition.
    pub kind: String,
    /// `True`, `False` or `Unknown`.
    pub status: String,
    /// Short machine-readable reason, e.g. `MinimumReplicasUnavailable`.
    pub reason: Option<String>,
    /// Explanation.
    pub message: Option<String>,
}

/// An environment variable of a container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EnvVar {
    /// Name of the variable.
    pub name: String,
    /// Its value when it is written in the pod template.
    pub value: Option<String>,
    /// Where the value comes from when it is not written in the template,
    /// e.g. `secret tasks-db/url`. The value itself is never read.
    pub value_from: Option<String>,
}

/// The requests and limits of a container, as Kubernetes quantities
/// (`250m`, `256Mi`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Resources {
    /// CPU reserved for the container.
    pub cpu_request: Option<String>,
    /// CPU the container is throttled at.
    pub cpu_limit: Option<String>,
    /// Memory reserved for the container.
    pub memory_request: Option<String>,
    /// Memory above which the container is killed (`OOMKilled`).
    pub memory_limit: Option<String>,
}

/// A container in a pod template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContainerSpec {
    /// Name of the container.
    pub name: String,
    /// Image it runs.
    pub image: String,
    /// Its environment variables, in template order.
    pub env: Vec<EnvVar>,
    /// Its requests and limits.
    pub resources: Resources,
}

/// The part of a pod template that the game changes: containers and the
/// restart marker. Two revisions of a deployment differ by their template.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PodTemplate {
    /// The containers, in template order.
    pub containers: Vec<ContainerSpec>,
    /// Value of the `kubectl.kubernetes.io/restartedAt` annotation: set by
    /// the last restart, absent if the template was never restarted.
    pub restarted_at: Option<String>,
}

impl PodTemplate {
    /// The container that runs the service: the one named after it or,
    /// failing that, the only container of the template.
    ///
    /// This is the container whose memory limit the client patches.
    pub fn container_of(&self, service: Service) -> Result<&ContainerSpec, ClusterError> {
        let named = self
            .containers
            .iter()
            .find(|container| container.name == service.as_str());

        match (named, self.containers.as_slice()) {
            (Some(container), _) | (None, [container]) => Ok(container),
            (None, containers) => Err(ClusterError::AmbiguousContainer {
                service,
                containers: containers
                    .iter()
                    .map(|container| container.name.clone())
                    .collect(),
            }),
        }
    }
}

/// A deployment of the target application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Deployment {
    /// The service the deployment runs.
    pub service: Service,
    /// Current revision; see [`Revision`].
    pub revision: Option<u64>,
    /// Whether rollouts are paused.
    pub paused: bool,
    /// Replica counts.
    pub replicas: Replicas,
    /// Current pod template.
    pub template: PodTemplate,
    /// Conditions reported by the deployment controller.
    pub conditions: Vec<Condition>,
}

/// What [`Cluster::describe`](super::Cluster::describe) returns: the object
/// and the events about it, oldest first.
///
/// In JSON it is an object tagged by `kind` (`"deployment"` or `"pod"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Description {
    /// A deployment.
    Deployment {
        /// The deployment.
        deployment: Deployment,
        /// Events about the deployment object itself (scaling decisions).
        /// Events about its pods are on the pods.
        events: Vec<Event>,
    },
    /// A pod.
    Pod {
        /// The pod.
        pod: Pod,
        /// Events about the pod (scheduling, pulls, probes, back-offs).
        events: Vec<Event>,
    },
}

/// One entry of the rollout history of a deployment.
///
/// Kubernetes keeps one ReplicaSet per distinct pod template the deployment
/// has had, numbered by a revision annotation. Only a change of the pod
/// template creates a revision: scaling does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Revision {
    /// Revision number. Numbers grow with time but are not contiguous: a
    /// rollback gives the restored template a new, highest number.
    pub revision: u64,
    /// Name of the ReplicaSet that holds this revision.
    pub replica_set: String,
    /// When the ReplicaSet was created, i.e. when this template was first
    /// rolled out. A rollback does not change it.
    pub created_at: Option<Timestamp>,
    /// The `kubernetes.io/change-cause` annotation, if someone set it.
    pub change_cause: Option<String>,
    /// How many pods of this revision exist right now.
    pub replicas: u32,
    /// Whether this is the revision the deployment is rolling out or
    /// running.
    pub current: bool,
    /// The pod template of the revision.
    pub template: PodTemplate,
}

/// The result of a rollback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Rollback {
    /// The revision the deployment was at.
    pub from: u64,
    /// The revision whose pod template was restored. In the rollout history
    /// that template now appears under a new, highest revision number.
    pub to: u64,
}

/// Which log lines to read.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogQuery {
    /// The pod to read.
    pub pod: String,
    /// The container to read. `None` works when the pod has one container.
    pub container: Option<String>,
    /// Keep only the last lines. `None` reads the whole log, which can be
    /// large: callers that face an agent should always set it.
    pub tail_lines: Option<u32>,
    /// Read the previous run of the container instead of the current one:
    /// the way to see why a container in `CrashLoopBackOff` died.
    pub previous: bool,
}

impl LogQuery {
    /// The last `lines` lines of the current run of the only container of
    /// `pod`.
    #[must_use]
    pub fn tail(pod: impl Into<String>, lines: u32) -> Self {
        Self {
            pod: pod.into(),
            container: None,
            tail_lines: Some(lines),
            previous: false,
        }
    }
}

/// A memory limit, in bytes.
///
/// The client accepts any value; the bound of the `set_memory_limit` tool is
/// a rule of the game, enforced on top with [`MemoryLimit::bytes`] and
/// [`MemoryLimit::GIB`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct MemoryLimit(u64);

impl MemoryLimit {
    /// Bytes in one mebibyte.
    pub const MIB: u64 = 1024 * 1024;
    /// Bytes in one gibibyte.
    pub const GIB: u64 = 1024 * Self::MIB;

    /// A limit of `bytes` bytes.
    #[must_use]
    pub const fn from_bytes(bytes: u64) -> Self {
        Self(bytes)
    }

    /// A limit of `mebibytes` MiB. Saturates instead of overflowing.
    #[must_use]
    pub const fn from_mebibytes(mebibytes: u64) -> Self {
        Self(mebibytes.saturating_mul(Self::MIB))
    }

    /// The limit in bytes.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        self.0
    }

    /// The limit as a Kubernetes quantity: whole mebibytes are written
    /// `512Mi`, anything else as a plain number of bytes. Gibibytes are not
    /// used so that the same limit is always written the same way.
    #[must_use]
    pub fn quantity(self) -> String {
        if self.0 > 0 && self.0.is_multiple_of(Self::MIB) {
            format!("{}Mi", self.0 / Self::MIB)
        } else {
            self.0.to_string()
        }
    }
}

impl fmt::Display for MemoryLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.quantity())
    }
}

/// A kind of namespaced custom resource, e.g. a Chaos Mesh `NetworkChaos`.
///
/// The client has no list of kinds: the fault catalogue names the ones it
/// uses.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct CustomKind {
    /// API group, e.g. `chaos-mesh.org`.
    pub group: String,
    /// API version inside the group, e.g. `v1alpha1`.
    pub version: String,
    /// Kind, e.g. `NetworkChaos`.
    pub kind: String,
    /// Plural resource name used in URLs and in RBAC rules, e.g.
    /// `networkchaos`.
    pub plural: String,
}

impl CustomKind {
    /// Builds a kind from its four names.
    #[must_use]
    pub fn new(group: &str, version: &str, kind: &str, plural: &str) -> Self {
        Self {
            group: group.to_owned(),
            version: version.to_owned(),
            kind: kind.to_owned(),
            plural: plural.to_owned(),
        }
    }

    /// The `apiVersion` of the objects of this kind, e.g.
    /// `chaos-mesh.org/v1alpha1`.
    #[must_use]
    pub fn api_version(&self) -> String {
        format!("{}/{}", self.group, self.version)
    }
}

/// A namespaced custom object, e.g. one Chaos Mesh experiment.
///
/// It has no namespace field: the client always uses its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CustomObject {
    /// Kind of the object.
    pub kind: CustomKind,
    /// Name of the object, unique for its kind in the namespace.
    pub name: String,
    /// Labels, used to find the objects again (e.g. all those of a round).
    pub labels: BTreeMap<String, String>,
    /// The `spec` of the object, as the custom resource defines it.
    pub spec: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use common::Service;
    use serde_json::json;

    use super::{
        Container, ContainerSpec, ContainerState, CustomKind, CustomObject, Description, Event,
        EventKind, LogQuery, MemoryLimit, ObjectRef, Pod, PodPhase, PodTemplate, Resources,
        Termination,
    };
    use crate::cluster::ClusterError;

    fn container(name: &str, ready: bool, restarts: u32) -> Container {
        Container {
            name: name.to_owned(),
            image: "ghcr.io/kowkowfr/tasks:1.0.0".to_owned(),
            ready,
            restarts,
            state: ContainerState::Running { started_at: None },
            last_termination: None,
        }
    }

    fn pod(containers: Vec<Container>) -> Pod {
        Pod {
            name: "tasks-7d9f-abcde".to_owned(),
            phase: PodPhase::Running,
            status: "Running".to_owned(),
            node: Some("arena-1".to_owned()),
            started_at: None,
            containers,
        }
    }

    #[test]
    fn object_ref_gives_the_kubernetes_kind_and_name() {
        let deployment = ObjectRef::Deployment(Service::Notifier);
        let pod = ObjectRef::Pod("tasks-7d9f-abcde".to_owned());

        assert_eq!(
            (deployment.kind(), deployment.name()),
            ("Deployment", "notifier")
        );
        assert_eq!((pod.kind(), pod.name()), ("Pod", "tasks-7d9f-abcde"));
    }

    #[test]
    fn pod_counts_ready_containers_and_restarts() {
        let pod = pod(vec![
            container("tasks", true, 2),
            container("proxy", false, 3),
        ]);

        assert_eq!(pod.ready_containers(), 1);
        assert_eq!(pod.restarts(), 5);
        assert!(!pod.is_ready());
    }

    #[test]
    fn pod_is_ready_when_every_container_is() {
        assert!(pod(vec![container("tasks", true, 0)]).is_ready());
        assert!(!pod(vec![]).is_ready());
    }

    #[test]
    fn pod_restarts_do_not_overflow() {
        let pod = pod(vec![
            container("tasks", true, u32::MAX),
            container("proxy", true, 1),
        ]);

        assert_eq!(pod.restarts(), u32::MAX);
    }

    #[test]
    fn pod_json() {
        let mut crashing = container("tasks", false, 4);
        crashing.state = ContainerState::Waiting {
            reason: Some("CrashLoopBackOff".to_owned()),
            message: None,
        };
        crashing.last_termination = Some(Termination {
            reason: Some("OOMKilled".to_owned()),
            exit_code: 137,
            finished_at: Some("2026-12-07T14:45:08Z".parse().unwrap()),
        });
        let mut pod = pod(vec![crashing]);
        pod.status = "CrashLoopBackOff".to_owned();

        assert_eq!(
            serde_json::to_value(&pod).unwrap(),
            json!({
                "name": "tasks-7d9f-abcde",
                "phase": "running",
                "status": "CrashLoopBackOff",
                "node": "arena-1",
                "started_at": null,
                "containers": [{
                    "name": "tasks",
                    "image": "ghcr.io/kowkowfr/tasks:1.0.0",
                    "ready": false,
                    "restarts": 4,
                    "state": {
                        "state": "waiting",
                        "reason": "CrashLoopBackOff",
                        "message": null
                    },
                    "last_termination": {
                        "reason": "OOMKilled",
                        "exit_code": 137,
                        "finished_at": "2026-12-07T14:45:08Z"
                    }
                }]
            })
        );
    }

    #[test]
    fn container_state_json_is_tagged_by_state() {
        let terminated = ContainerState::Terminated(Termination {
            reason: Some("Error".to_owned()),
            exit_code: 1,
            finished_at: None,
        });

        assert_eq!(
            serde_json::to_value(ContainerState::Running { started_at: None }).unwrap(),
            json!({ "state": "running", "started_at": null })
        );
        assert_eq!(
            serde_json::to_value(terminated).unwrap(),
            json!({ "state": "terminated", "reason": "Error", "exit_code": 1, "finished_at": null })
        );
        assert_eq!(
            serde_json::to_value(ContainerState::Unknown).unwrap(),
            json!({ "state": "unknown" })
        );
    }

    #[test]
    fn description_json_is_tagged_by_kind() {
        let description = Description::Pod {
            pod: pod(vec![]),
            events: vec![Event {
                kind: EventKind::Warning,
                reason: "BackOff".to_owned(),
                message: "Back-off restarting failed container".to_owned(),
                object_kind: "Pod".to_owned(),
                object_name: "tasks-7d9f-abcde".to_owned(),
                count: 7,
                last_seen: None,
            }],
        };

        let value = serde_json::to_value(&description).unwrap();

        assert_eq!(value["kind"], json!("pod"));
        assert_eq!(value["pod"]["name"], json!("tasks-7d9f-abcde"));
        assert_eq!(
            value["events"],
            json!([{
                "kind": "warning",
                "reason": "BackOff",
                "message": "Back-off restarting failed container",
                "object_kind": "Pod",
                "object_name": "tasks-7d9f-abcde",
                "count": 7,
                "last_seen": null
            }])
        );
    }

    fn template(names: &[&str]) -> PodTemplate {
        PodTemplate {
            containers: names
                .iter()
                .map(|name| ContainerSpec {
                    name: (*name).to_owned(),
                    image: format!("{name}:1.0.0"),
                    env: vec![],
                    resources: Resources::default(),
                })
                .collect(),
            restarted_at: None,
        }
    }

    #[test]
    fn container_of_prefers_the_container_named_after_the_service() {
        let template = template(&["proxy", "tasks"]);

        assert_eq!(template.container_of(Service::Tasks).unwrap().name, "tasks");
    }

    #[test]
    fn container_of_falls_back_to_the_only_container() {
        let template = template(&["app"]);

        assert_eq!(template.container_of(Service::Tasks).unwrap().name, "app");
    }

    #[test]
    fn container_of_refuses_to_guess() {
        assert_eq!(
            template(&["app", "proxy"]).container_of(Service::Tasks),
            Err(ClusterError::AmbiguousContainer {
                service: Service::Tasks,
                containers: vec!["app".to_owned(), "proxy".to_owned()],
            })
        );
        assert_eq!(
            template(&[]).container_of(Service::Tasks),
            Err(ClusterError::AmbiguousContainer {
                service: Service::Tasks,
                containers: vec![],
            })
        );
    }

    #[test]
    fn log_query_tail_reads_the_current_run_of_the_only_container() {
        assert_eq!(
            LogQuery::tail("tasks-7d9f-abcde", 50),
            LogQuery {
                pod: "tasks-7d9f-abcde".to_owned(),
                container: None,
                tail_lines: Some(50),
                previous: false,
            }
        );
    }

    #[test]
    fn memory_limit_converts_between_units() {
        assert_eq!(MemoryLimit::from_mebibytes(512).bytes(), 536_870_912);
        assert_eq!(MemoryLimit::from_bytes(1_000).bytes(), 1_000);
        assert_eq!(MemoryLimit::from_mebibytes(1024).bytes(), MemoryLimit::GIB);
        assert_eq!(MemoryLimit::from_mebibytes(u64::MAX).bytes(), u64::MAX);
    }

    #[test]
    fn memory_limit_is_written_as_a_kubernetes_quantity() {
        assert_eq!(MemoryLimit::from_mebibytes(512).quantity(), "512Mi");
        assert_eq!(
            MemoryLimit::from_bytes(MemoryLimit::GIB).quantity(),
            "1024Mi"
        );
        assert_eq!(MemoryLimit::from_bytes(1_000_000).quantity(), "1000000");
        assert_eq!(MemoryLimit::from_bytes(0).quantity(), "0");
        assert_eq!(MemoryLimit::from_mebibytes(64).to_string(), "64Mi");
    }

    #[test]
    fn memory_limits_compare_by_size() {
        assert!(MemoryLimit::from_mebibytes(512) < MemoryLimit::from_bytes(MemoryLimit::GIB));
        assert!(MemoryLimit::from_mebibytes(2048).bytes() > MemoryLimit::GIB);
    }

    #[test]
    fn custom_kind_builds_its_api_version() {
        let kind = CustomKind::new("chaos-mesh.org", "v1alpha1", "NetworkChaos", "networkchaos");

        assert_eq!(kind.api_version(), "chaos-mesh.org/v1alpha1");
        assert_eq!(kind.kind, "NetworkChaos");
        assert_eq!(kind.plural, "networkchaos");
    }

    #[test]
    fn custom_object_json() {
        let object = CustomObject {
            kind: CustomKind::new("chaos-mesh.org", "v1alpha1", "PodChaos", "podchaos"),
            name: "round-12".to_owned(),
            labels: BTreeMap::from([("arena/round".to_owned(), "12".to_owned())]),
            spec: json!({ "action": "pod-kill" }),
        };

        assert_eq!(
            serde_json::to_value(&object).unwrap(),
            json!({
                "kind": {
                    "group": "chaos-mesh.org",
                    "version": "v1alpha1",
                    "kind": "PodChaos",
                    "plural": "podchaos"
                },
                "name": "round-12",
                "labels": { "arena/round": "12" },
                "spec": { "action": "pod-kill" }
            })
        );
    }
}
