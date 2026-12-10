//! An in-memory [`Cluster`] for tests.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use common::{Service, Timestamp};

use super::convert::sort_events;
use super::request::{replica_count, restart_stamp, validate_env_name, validate_name};
use super::{
    Cluster, ClusterError, Container, ContainerSpec, ContainerState, CustomKind, CustomObject,
    Deployment, Description, EnvVar, Event, LogQuery, MemoryLimit, ObjectRef, Pod, PodPhase,
    PodTemplate, Replicas, Resources, Revision, Rollback, ARENA_NAMESPACE,
};

/// An operation of the [`Cluster`] trait, to say which call
/// [`FakeCluster::fail_next`] makes fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operation {
    /// [`Cluster::list_pods`].
    ListPods,
    /// [`Cluster::logs`].
    Logs,
    /// [`Cluster::list_events`].
    ListEvents,
    /// [`Cluster::describe`].
    Describe,
    /// [`Cluster::rollout_history`].
    RolloutHistory,
    /// [`Cluster::scale`].
    Scale,
    /// [`Cluster::restart`].
    Restart,
    /// [`Cluster::rollback`].
    Rollback,
    /// [`Cluster::set_memory_limit`].
    SetMemoryLimit,
    /// [`Cluster::set_env_var`].
    SetEnvVar,
    /// [`Cluster::scale_spare`].
    ScaleSpare,
    /// [`Cluster::create_object`].
    CreateObject,
    /// [`Cluster::delete_object`].
    DeleteObject,
    /// [`Cluster::list_objects`].
    ListObjects,
}

/// A call received by a [`FakeCluster`], with its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    /// [`Cluster::list_pods`].
    ListPods(Option<Service>),
    /// [`Cluster::logs`].
    Logs(LogQuery),
    /// [`Cluster::list_events`].
    ListEvents(Option<ObjectRef>),
    /// [`Cluster::describe`].
    Describe(ObjectRef),
    /// [`Cluster::rollout_history`].
    RolloutHistory(Service),
    /// [`Cluster::scale`].
    Scale {
        /// The deployment.
        service: Service,
        /// The requested number of replicas.
        replicas: u32,
    },
    /// [`Cluster::restart`].
    Restart(Service),
    /// [`Cluster::rollback`].
    Rollback(Service),
    /// [`Cluster::set_memory_limit`].
    SetMemoryLimit {
        /// The deployment.
        service: Service,
        /// The requested limit.
        limit: MemoryLimit,
    },
    /// [`Cluster::set_env_var`].
    SetEnvVar {
        /// The deployment.
        service: Service,
        /// Name of the variable.
        name: String,
        /// The requested value, `None` to remove the variable.
        value: Option<String>,
    },
    /// [`Cluster::scale_spare`].
    ScaleSpare {
        /// The service whose spare copy is scaled.
        service: Service,
        /// The requested number of replicas.
        replicas: u32,
    },
    /// [`Cluster::create_object`].
    CreateObject(CustomObject),
    /// [`Cluster::delete_object`].
    DeleteObject {
        /// Kind of the object.
        kind: CustomKind,
        /// Name of the object.
        name: String,
    },
    /// [`Cluster::list_objects`].
    ListObjects {
        /// Kind of the objects.
        kind: CustomKind,
        /// The labels they had to carry.
        labels: BTreeMap<String, String>,
    },
}

impl Call {
    /// The operation that was called.
    #[must_use]
    pub const fn operation(&self) -> Operation {
        match self {
            Self::ListPods(_) => Operation::ListPods,
            Self::Logs(_) => Operation::Logs,
            Self::ListEvents(_) => Operation::ListEvents,
            Self::Describe(_) => Operation::Describe,
            Self::RolloutHistory(_) => Operation::RolloutHistory,
            Self::Scale { .. } => Operation::Scale,
            Self::Restart(_) => Operation::Restart,
            Self::Rollback(_) => Operation::Rollback,
            Self::SetMemoryLimit { .. } => Operation::SetMemoryLimit,
            Self::SetEnvVar { .. } => Operation::SetEnvVar,
            Self::ScaleSpare { .. } => Operation::ScaleSpare,
            Self::CreateObject(_) => Operation::CreateObject,
            Self::DeleteObject { .. } => Operation::DeleteObject,
            Self::ListObjects { .. } => Operation::ListObjects,
        }
    }
}

/// An in-memory [`Cluster`]: no Kubernetes, no network, no clock.
///
/// A test scripts the state of the namespace, hands the fake to the code
/// under test, then checks the calls it received and the state it is left
/// in.
///
/// ```
/// use common::Service;
/// use referee::cluster::{Call, Cluster, ClusterError, FakeCluster, Operation};
///
/// # tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
/// // The three services, two ready pods each.
/// let cluster = FakeCluster::healthy();
///
/// // Script what the code under test will find...
/// let mut pod = FakeCluster::running_pod(Service::Tasks, "tasks-1");
/// pod.status = "CrashLoopBackOff".to_owned();
/// pod.containers[0].ready = false;
/// cluster.put_pod(Some(Service::Tasks), pod);
/// cluster.set_logs("tasks-1", "panic: out of memory\n");
///
/// // ...and a failure of the cluster itself.
/// cluster.fail_next(Operation::Scale, ClusterError::Unreachable("timeout".into()));
///
/// // Run the code under test against `&cluster` or an `Arc<dyn Cluster>`.
/// assert!(cluster.scale(Service::Tasks, 3).await.is_err());
/// cluster.scale(Service::Tasks, 3).await.unwrap();
///
/// // Check what it did and what it left behind.
/// assert_eq!(cluster.calls().len(), 2);
/// assert_eq!(cluster.calls()[1], Call::Scale { service: Service::Tasks, replicas: 3 });
/// assert_eq!(cluster.deployment(Service::Tasks).unwrap().replicas.desired, 3);
/// # });
/// ```
///
/// # What it models
///
/// - **No controller runs.** An action changes the desired state of the
///   deployment (replicas, pod template, revisions) and nothing else: pods,
///   events and logs only change when the test changes them.
/// - **Revisions follow Kubernetes.** A new pod template is a new revision;
///   a template the deployment already had gets its old ReplicaSet back
///   under a new, highest revision number; an unchanged template is not a
///   new revision. A rollback restores the second highest revision.
/// - **Time is a counter.** The clock starts at [`FakeCluster::START`] and
///   moves one second forward after each action that succeeds, so restarts
///   and revisions get distinct, predictable times.
/// - **Names are checked like in the real client**, and a missing object is
///   a [`ClusterError::NotFound`].
/// - **Environment variables keep their place.** A variable that is set
///   again keeps its position in the container, a new one goes last, and a
///   variable whose value came from a secret or a config map loses that
///   source when it is given a value.
/// - Kubernetes validation is not modelled (a memory limit below the request
///   is accepted, and so is a value for a variable that comes from a
///   secret): use [`fail_next`](Self::fail_next) to script a refusal.
/// - Every call is recorded, including those that fail.
#[derive(Debug)]
pub struct FakeCluster {
    namespace: String,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    now: Timestamp,
    deployments: BTreeMap<Service, FakeDeployment>,
    pods: Vec<(Option<Service>, Pod)>,
    /// Logs by pod name and "previous run" flag.
    logs: BTreeMap<(String, bool), String>,
    events: Vec<Event>,
    objects: Vec<CustomObject>,
    calls: Vec<Call>,
    failures: Vec<(Operation, ClusterError)>,
}

#[derive(Debug)]
struct FakeDeployment {
    replicas: u32,
    paused: bool,
    /// Oldest first; the last one is the current revision.
    revisions: Vec<FakeRevision>,
    /// Number of ReplicaSets created so far, to name the next one.
    replica_sets: u32,
}

#[derive(Debug)]
struct FakeRevision {
    revision: u64,
    replica_set: String,
    created_at: Timestamp,
    template: PodTemplate,
}

impl Default for FakeCluster {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeCluster {
    /// The time of a new fake cluster: `2026-01-01T00:00:00Z`.
    pub const START: &'static str = "2026-01-01T00:00:00Z";

    /// An empty `arena` namespace: no deployment, no pod, no event.
    #[must_use]
    pub fn new() -> Self {
        Self {
            namespace: ARENA_NAMESPACE.to_owned(),
            state: Mutex::new(State {
                now: Timestamp::UNIX_EPOCH + Duration::from_secs(1_767_225_600),
                deployments: BTreeMap::new(),
                pods: Vec::new(),
                logs: BTreeMap::new(),
                events: Vec::new(),
                objects: Vec::new(),
                calls: Vec::new(),
                failures: Vec::new(),
            }),
        }
    }

    /// The target application in good health: one deployment per service
    /// with two replicas, and for each two ready pods named `<service>-1`
    /// and `<service>-2`.
    ///
    /// Each pod template has one container named after the service, running
    /// `ghcr.io/kowkowfr/<service>:1.0.0` with 128Mi requested and a 256Mi
    /// limit. These values are those of the fake, not a copy of the real
    /// manifests.
    #[must_use]
    pub fn healthy() -> Self {
        let cluster = Self::new();
        for service in Service::ALL {
            cluster.add_deployment(service, 2, Self::template(service));
            for replica in 1..=2 {
                let pod = Self::running_pod(service, &format!("{service}-{replica}"));
                cluster.put_pod(Some(service), pod);
            }
        }
        cluster
    }

    /// The pod template [`healthy`](Self::healthy) gives to `service`.
    #[must_use]
    pub fn template(service: Service) -> PodTemplate {
        PodTemplate {
            containers: vec![ContainerSpec {
                name: service.as_str().to_owned(),
                image: image(service),
                env: Vec::new(),
                resources: Resources {
                    cpu_request: Some("100m".to_owned()),
                    cpu_limit: Some("500m".to_owned()),
                    memory_request: Some("128Mi".to_owned()),
                    memory_limit: Some("256Mi".to_owned()),
                },
            }],
            restarted_at: None,
        }
    }

    /// A ready pod named `name` with one running container named after
    /// `service`. Change its fields to script a pod in trouble.
    #[must_use]
    pub fn running_pod(service: Service, name: &str) -> Pod {
        Pod {
            name: name.to_owned(),
            phase: PodPhase::Running,
            status: "Running".to_owned(),
            node: Some("arena-1".to_owned()),
            started_at: None,
            containers: vec![Container {
                name: service.as_str().to_owned(),
                image: image(service),
                ready: true,
                restarts: 0,
                state: ContainerState::Running { started_at: None },
                last_termination: None,
            }],
        }
    }

    /// Adds the deployment of `service`, or replaces it. Its history starts
    /// with `template` as revision 1.
    pub fn add_deployment(&self, service: Service, replicas: u32, template: PodTemplate) {
        let mut state = self.state();
        let created_at = state.now;
        state.deployments.insert(
            service,
            FakeDeployment {
                replicas,
                paused: false,
                revisions: vec![FakeRevision {
                    revision: 1,
                    replica_set: format!("{service}-rs1"),
                    created_at,
                    template,
                }],
                replica_sets: 1,
            },
        );
    }

    /// Pauses or resumes the rollouts of a deployment. Does nothing if the
    /// deployment does not exist.
    pub fn set_paused(&self, service: Service, paused: bool) {
        if let Some(deployment) = self.state().deployments.get_mut(&service) {
            deployment.paused = paused;
        }
    }

    /// Adds a pod, or replaces the pod of the same name. `service` says
    /// which deployment it belongs to; `None` is a pod of no service, like
    /// the load generator.
    pub fn put_pod(&self, service: Option<Service>, pod: Pod) {
        let mut state = self.state();
        state.pods.retain(|(_, existing)| existing.name != pod.name);
        state.pods.push((service, pod));
    }

    /// Removes a pod, with its logs. Does nothing if it does not exist.
    pub fn remove_pod(&self, name: &str) {
        let mut state = self.state();
        state.pods.retain(|(_, pod)| pod.name != name);
        state.logs.retain(|(pod, _), _| pod != name);
    }

    /// Sets the logs of the current run of a pod.
    pub fn set_logs(&self, pod: &str, logs: &str) {
        self.state()
            .logs
            .insert((pod.to_owned(), false), logs.to_owned());
    }

    /// Sets the logs of the previous run of a pod, the ones read with
    /// [`LogQuery::previous`].
    pub fn set_previous_logs(&self, pod: &str, logs: &str) {
        self.state()
            .logs
            .insert((pod.to_owned(), true), logs.to_owned());
    }

    /// Adds an event to the namespace.
    pub fn add_event(&self, event: Event) {
        self.state().events.push(event);
    }

    /// Sets the clock.
    pub fn set_now(&self, now: Timestamp) {
        self.state().now = now;
    }

    /// Makes the next call of `operation` fail with `error` instead of
    /// running. Several failures of the same operation are served in the
    /// order they were queued, one per call.
    pub fn fail_next(&self, operation: Operation, error: ClusterError) {
        self.state().failures.push((operation, error));
    }

    /// Every call received so far, in order, failed ones included.
    #[must_use]
    pub fn calls(&self) -> Vec<Call> {
        self.state().calls.clone()
    }

    /// The current state of a deployment, without recording a call.
    #[must_use]
    pub fn deployment(&self, service: Service) -> Option<Deployment> {
        self.state().deployment(service).ok()
    }

    /// The custom objects that exist, in creation order, without recording a
    /// call.
    #[must_use]
    pub fn objects(&self) -> Vec<CustomObject> {
        self.state().objects.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A panic in another test thread must not hide the state.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn image(service: Service) -> String {
    format!("ghcr.io/kowkowfr/{service}:1.0.0")
}

/// The last `lines` lines of `text`.
fn tail(text: &str, lines: u32) -> String {
    let all: Vec<&str> = text.split_inclusive('\n').collect();
    let skipped = all
        .len()
        .saturating_sub(usize::try_from(lines).unwrap_or(usize::MAX));
    all[skipped..].concat()
}

impl State {
    /// Records `call`, then fails if a failure was queued for its operation.
    fn begin(&mut self, call: Call) -> Result<(), ClusterError> {
        let operation = call.operation();
        self.calls.push(call);

        match self
            .failures
            .iter()
            .position(|(queued, _)| *queued == operation)
        {
            Some(index) => Err(self.failures.remove(index).1),
            None => Ok(()),
        }
    }

    fn tick(&mut self) {
        self.now += Duration::from_secs(1);
    }

    fn fake_deployment(&mut self, service: Service) -> Result<&mut FakeDeployment, ClusterError> {
        self.deployments
            .get_mut(&service)
            .ok_or_else(|| ClusterError::not_found("Deployment", service.as_str()))
    }

    fn pods_of(&self, service: Service) -> impl Iterator<Item = &Pod> {
        self.pods
            .iter()
            .filter(move |(owner, _)| *owner == Some(service))
            .map(|(_, pod)| pod)
    }

    fn pod(&self, name: &str) -> Result<&Pod, ClusterError> {
        validate_name("Pod", name)?;
        self.pods
            .iter()
            .map(|(_, pod)| pod)
            .find(|pod| pod.name == name)
            .ok_or_else(|| ClusterError::not_found("Pod", name))
    }

    fn deployment(&self, service: Service) -> Result<Deployment, ClusterError> {
        let deployment = self
            .deployments
            .get(&service)
            .ok_or_else(|| ClusterError::not_found("Deployment", service.as_str()))?;
        let current = deployment.revisions.last();
        let pods = self.pods_of(service).count();
        let ready = self.pods_of(service).filter(|pod| pod.is_ready()).count();
        let count = |pods: usize| u32::try_from(pods).unwrap_or(u32::MAX);

        Ok(Deployment {
            service,
            revision: current.map(|revision| revision.revision),
            paused: deployment.paused,
            replicas: Replicas {
                desired: deployment.replicas,
                updated: count(pods),
                ready: count(ready),
                available: count(ready),
            },
            template: current
                .map(|revision| revision.template.clone())
                .unwrap_or_default(),
            conditions: Vec::new(),
        })
    }

    fn events(&self, about: Option<&ObjectRef>) -> Result<Vec<Event>, ClusterError> {
        if let Some(object) = about {
            validate_name(object.kind(), object.name())?;
        }
        let mut events: Vec<Event> = self
            .events
            .iter()
            .filter(|event| {
                about.is_none_or(|object| {
                    event.object_kind == object.kind() && event.object_name == object.name()
                })
            })
            .cloned()
            .collect();
        sort_events(&mut events);
        Ok(events)
    }

    /// Gives `template` to the deployment, the way Kubernetes numbers
    /// revisions: nothing happens if it is already the current template, a
    /// template the deployment has had comes back with its ReplicaSet under
    /// a new number, and a new template is a new ReplicaSet.
    fn roll_out(&mut self, service: Service, template: PodTemplate) -> Result<(), ClusterError> {
        let now = self.now;
        let deployment = self.fake_deployment(service)?;
        let Some(current) = deployment.revisions.last() else {
            return Ok(());
        };
        if current.template == template {
            return Ok(());
        }
        let next = current.revision + 1;

        let known = deployment
            .revisions
            .iter()
            .position(|revision| revision.template == template);
        let revision = match known {
            Some(index) => {
                let mut revision = deployment.revisions.remove(index);
                revision.revision = next;
                revision
            }
            None => {
                deployment.replica_sets += 1;
                FakeRevision {
                    revision: next,
                    replica_set: format!("{service}-rs{}", deployment.replica_sets),
                    created_at: now,
                    template,
                }
            }
        };
        deployment.revisions.push(revision);
        Ok(())
    }

    fn current_template(&mut self, service: Service) -> Result<PodTemplate, ClusterError> {
        Ok(self
            .fake_deployment(service)?
            .revisions
            .last()
            .map(|revision| revision.template.clone())
            .unwrap_or_default())
    }
}

#[async_trait]
impl Cluster for FakeCluster {
    fn namespace(&self) -> &str {
        &self.namespace
    }

    async fn list_pods(&self, service: Option<Service>) -> Result<Vec<Pod>, ClusterError> {
        let mut state = self.state();
        state.begin(Call::ListPods(service))?;

        let mut pods: Vec<Pod> = match service {
            Some(service) => {
                state.fake_deployment(service)?;
                state.pods_of(service).cloned().collect()
            }
            None => state.pods.iter().map(|(_, pod)| pod.clone()).collect(),
        };
        pods.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(pods)
    }

    async fn logs(&self, query: &LogQuery) -> Result<String, ClusterError> {
        let mut state = self.state();
        state.begin(Call::Logs(query.clone()))?;

        let pod = state.pod(&query.pod)?;
        if let Some(container) = &query.container {
            validate_name("container", container)?;
            if !pod.containers.iter().any(|known| known.name == *container) {
                return Err(ClusterError::Invalid(format!(
                    "container {container} is not valid for pod {}",
                    query.pod
                )));
            }
        }

        let logs = match state.logs.get(&(query.pod.clone(), query.previous)) {
            Some(logs) => logs.as_str(),
            None if query.previous => {
                return Err(ClusterError::Invalid(format!(
                    "previous terminated container in pod {} not found",
                    query.pod
                )));
            }
            None => "",
        };
        Ok(match query.tail_lines {
            Some(lines) => tail(logs, lines),
            None => logs.to_owned(),
        })
    }

    async fn list_events(&self, about: Option<&ObjectRef>) -> Result<Vec<Event>, ClusterError> {
        let mut state = self.state();
        state.begin(Call::ListEvents(about.cloned()))?;

        state.events(about)
    }

    async fn describe(&self, object: &ObjectRef) -> Result<Description, ClusterError> {
        let mut state = self.state();
        state.begin(Call::Describe(object.clone()))?;

        match object {
            ObjectRef::Deployment(service) => Ok(Description::Deployment {
                deployment: state.deployment(*service)?,
                events: state.events(Some(object))?,
            }),
            ObjectRef::Pod(name) => Ok(Description::Pod {
                pod: state.pod(name)?.clone(),
                events: state.events(Some(object))?,
            }),
        }
    }

    async fn rollout_history(&self, service: Service) -> Result<Vec<Revision>, ClusterError> {
        let mut state = self.state();
        state.begin(Call::RolloutHistory(service))?;

        let pods = u32::try_from(state.pods_of(service).count()).unwrap_or(u32::MAX);
        let revisions = &state.fake_deployment(service)?.revisions;
        let current = revisions.len().saturating_sub(1);
        Ok(revisions
            .iter()
            .enumerate()
            .map(|(index, revision)| Revision {
                revision: revision.revision,
                replica_set: revision.replica_set.clone(),
                created_at: Some(revision.created_at),
                change_cause: None,
                replicas: if index == current { pods } else { 0 },
                current: index == current,
                template: revision.template.clone(),
            })
            .collect())
    }

    async fn scale(&self, service: Service, replicas: u32) -> Result<(), ClusterError> {
        let mut state = self.state();
        state.begin(Call::Scale { service, replicas })?;

        replica_count(replicas)?;
        state.fake_deployment(service)?.replicas = replicas;
        state.tick();
        Ok(())
    }

    async fn scale_spare(&self, service: Service, replicas: u32) -> Result<(), ClusterError> {
        let mut state = self.state();
        state.begin(Call::ScaleSpare { service, replicas })?;

        replica_count(replicas)?;
        state.tick();
        Ok(())
    }

    async fn restart(&self, service: Service) -> Result<(), ClusterError> {
        let mut state = self.state();
        state.begin(Call::Restart(service))?;

        let mut template = state.current_template(service)?;
        template.restarted_at = Some(restart_stamp(state.now));
        state.roll_out(service, template)?;
        state.tick();
        Ok(())
    }

    async fn rollback(&self, service: Service) -> Result<Rollback, ClusterError> {
        let mut state = self.state();
        state.begin(Call::Rollback(service))?;

        let deployment = state.fake_deployment(service)?;
        if deployment.paused {
            return Err(ClusterError::Paused(service));
        }
        let [.., previous, current] = deployment.revisions.as_slice() else {
            return Err(ClusterError::NoPreviousRevision(service));
        };
        let rollback = Rollback {
            from: current.revision,
            to: previous.revision,
        };
        let template = previous.template.clone();

        state.roll_out(service, template)?;
        state.tick();
        Ok(rollback)
    }

    async fn set_memory_limit(
        &self,
        service: Service,
        limit: MemoryLimit,
    ) -> Result<(), ClusterError> {
        let mut state = self.state();
        state.begin(Call::SetMemoryLimit { service, limit })?;

        let mut template = state.current_template(service)?;
        let name = template.container_of(service)?.name.clone();
        for container in &mut template.containers {
            if container.name == name {
                container.resources.memory_limit = Some(limit.quantity());
            }
        }
        state.roll_out(service, template)?;
        state.tick();
        Ok(())
    }

    async fn set_env_var(
        &self,
        service: Service,
        name: &str,
        value: Option<&str>,
    ) -> Result<(), ClusterError> {
        let mut state = self.state();
        state.begin(Call::SetEnvVar {
            service,
            name: name.to_owned(),
            value: value.map(str::to_owned),
        })?;

        validate_env_name(name)?;
        let mut template = state.current_template(service)?;
        let container = template.container_of(service)?.name.clone();
        for spec in &mut template.containers {
            if spec.name != container {
                continue;
            }
            let position = spec.env.iter().position(|variable| variable.name == name);
            match (position, value) {
                (Some(index), Some(value)) => {
                    spec.env[index].value = Some(value.to_owned());
                    spec.env[index].value_from = None;
                }
                (Some(index), None) => {
                    spec.env.remove(index);
                }
                (None, Some(value)) => spec.env.push(EnvVar {
                    name: name.to_owned(),
                    value: Some(value.to_owned()),
                    value_from: None,
                }),
                (None, None) => {}
            }
        }
        state.roll_out(service, template)?;
        state.tick();
        Ok(())
    }

    async fn create_object(&self, object: &CustomObject) -> Result<(), ClusterError> {
        let mut state = self.state();
        state.begin(Call::CreateObject(object.clone()))?;

        validate_name(&object.kind.kind, &object.name)?;
        let exists = state
            .objects
            .iter()
            .any(|existing| existing.kind == object.kind && existing.name == object.name);
        if exists {
            return Err(ClusterError::Conflict(format!(
                "{}.{} \"{}\" already exists",
                object.kind.plural, object.kind.group, object.name
            )));
        }
        state.objects.push(object.clone());
        state.tick();
        Ok(())
    }

    async fn delete_object(&self, kind: &CustomKind, name: &str) -> Result<(), ClusterError> {
        let mut state = self.state();
        state.begin(Call::DeleteObject {
            kind: kind.clone(),
            name: name.to_owned(),
        })?;

        validate_name(&kind.kind, name)?;
        let index = state
            .objects
            .iter()
            .position(|object| object.kind == *kind && object.name == name)
            .ok_or_else(|| ClusterError::not_found(&kind.kind, name))?;
        state.objects.remove(index);
        state.tick();
        Ok(())
    }

    async fn list_objects(
        &self,
        kind: &CustomKind,
        labels: &BTreeMap<String, String>,
    ) -> Result<Vec<CustomObject>, ClusterError> {
        let mut state = self.state();
        state.begin(Call::ListObjects {
            kind: kind.clone(),
            labels: labels.clone(),
        })?;

        let mut objects: Vec<CustomObject> = state
            .objects
            .iter()
            .filter(|object| object.kind == *kind)
            .filter(|object| {
                labels
                    .iter()
                    .all(|(key, value)| object.labels.get(key) == Some(value))
            })
            .cloned()
            .collect();
        objects.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(objects)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use common::{Service, Timestamp};
    use serde_json::json;

    use super::{tail, Call, FakeCluster, Operation};
    use crate::cluster::{
        Cluster, ClusterError, ContainerSpec, CustomKind, CustomObject, Description, EnvVar, Event,
        EventKind, LogQuery, MemoryLimit, ObjectRef, PodTemplate, Replicas, Resources, Rollback,
    };

    fn at(rfc_3339: &str) -> Timestamp {
        rfc_3339.parse().unwrap()
    }

    fn event(reason: &str, kind: &str, name: &str, last_seen: &str) -> Event {
        Event {
            kind: EventKind::Warning,
            reason: reason.to_owned(),
            message: String::new(),
            object_kind: kind.to_owned(),
            object_name: name.to_owned(),
            count: 1,
            last_seen: Some(at(last_seen)),
        }
    }

    fn chaos(kind: &str, plural: &str) -> CustomKind {
        CustomKind::new("chaos-mesh.org", "v1alpha1", kind, plural)
    }

    fn object(kind: &CustomKind, name: &str, round: &str) -> CustomObject {
        CustomObject {
            kind: kind.clone(),
            name: name.to_owned(),
            labels: BTreeMap::from([("arena/round".to_owned(), round.to_owned())]),
            spec: json!({ "action": "delay" }),
        }
    }

    fn round(round: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("arena/round".to_owned(), round.to_owned())])
    }

    fn memory_limit(cluster: &FakeCluster, service: Service) -> Option<String> {
        cluster.deployment(service).unwrap().template.containers[0]
            .resources
            .memory_limit
            .clone()
    }

    #[test]
    fn a_new_cluster_is_an_empty_arena_namespace() {
        let cluster = FakeCluster::default();

        assert_eq!(cluster.namespace(), "arena");
        assert_eq!(cluster.calls(), []);
        assert_eq!(cluster.objects(), []);
        assert_eq!(cluster.deployment(Service::Tasks), None);
    }

    #[test]
    fn the_clock_starts_at_the_documented_time() {
        let cluster = FakeCluster::new();

        assert_eq!(cluster.state().now, at(FakeCluster::START));
    }

    #[tokio::test]
    async fn healthy_runs_the_three_services() {
        let cluster = FakeCluster::healthy();

        for service in Service::ALL {
            let deployment = cluster.deployment(service).unwrap();
            assert_eq!(deployment.revision, Some(1));
            assert!(!deployment.paused);
            assert_eq!(
                deployment.replicas,
                Replicas {
                    desired: 2,
                    updated: 2,
                    ready: 2,
                    available: 2,
                }
            );
            assert_eq!(deployment.template, FakeCluster::template(service));
        }

        let pods = cluster.list_pods(None).await.unwrap();
        let names: Vec<&str> = pods.iter().map(|pod| pod.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "gateway-1",
                "gateway-2",
                "notifier-1",
                "notifier-2",
                "tasks-1",
                "tasks-2"
            ]
        );
        assert!(pods.iter().all(crate::cluster::Pod::is_ready));
    }

    #[test]
    fn template_has_one_container_named_after_the_service() {
        let template = FakeCluster::template(Service::Notifier);

        assert_eq!(
            template,
            PodTemplate {
                containers: vec![ContainerSpec {
                    name: "notifier".to_owned(),
                    image: "ghcr.io/kowkowfr/notifier:1.0.0".to_owned(),
                    env: vec![],
                    resources: Resources {
                        cpu_request: Some("100m".to_owned()),
                        cpu_limit: Some("500m".to_owned()),
                        memory_request: Some("128Mi".to_owned()),
                        memory_limit: Some("256Mi".to_owned()),
                    },
                }],
                restarted_at: None,
            }
        );
    }

    #[test]
    fn running_pod_is_ready() {
        let pod = FakeCluster::running_pod(Service::Tasks, "tasks-9");

        assert_eq!(pod.name, "tasks-9");
        assert_eq!(pod.status, "Running");
        assert!(pod.is_ready());
        assert_eq!(pod.restarts(), 0);
        assert_eq!(pod.containers[0].name, "tasks");
        assert_eq!(pod.containers[0].image, "ghcr.io/kowkowfr/tasks:1.0.0");
    }

    #[tokio::test]
    async fn list_pods_by_service() {
        let cluster = FakeCluster::healthy();
        cluster.put_pod(None, FakeCluster::running_pod(Service::Gateway, "k6-1"));

        let tasks = cluster.list_pods(Some(Service::Tasks)).await.unwrap();
        let all = cluster.list_pods(None).await.unwrap();

        let names: Vec<&str> = tasks.iter().map(|pod| pod.name.as_str()).collect();
        assert_eq!(names, ["tasks-1", "tasks-2"]);
        assert_eq!(all.len(), 7);
        assert_eq!(
            cluster.calls(),
            [Call::ListPods(Some(Service::Tasks)), Call::ListPods(None)]
        );
    }

    #[tokio::test]
    async fn list_pods_of_a_missing_deployment() {
        let cluster = FakeCluster::new();

        assert_eq!(
            cluster.list_pods(Some(Service::Tasks)).await,
            Err(ClusterError::not_found("Deployment", "tasks"))
        );
        assert_eq!(cluster.list_pods(None).await, Ok(vec![]));
    }

    #[tokio::test]
    async fn put_pod_replaces_the_pod_of_the_same_name() {
        let cluster = FakeCluster::healthy();
        let mut pod = FakeCluster::running_pod(Service::Tasks, "tasks-1");
        pod.status = "CrashLoopBackOff".to_owned();
        pod.containers[0].ready = false;

        cluster.put_pod(Some(Service::Tasks), pod);

        let pods = cluster.list_pods(Some(Service::Tasks)).await.unwrap();
        assert_eq!(pods.len(), 2);
        assert_eq!(pods[0].status, "CrashLoopBackOff");
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().replicas,
            Replicas {
                desired: 2,
                updated: 2,
                ready: 1,
                available: 1,
            }
        );
    }

    #[tokio::test]
    async fn remove_pod_removes_the_pod_and_its_logs() {
        let cluster = FakeCluster::healthy();
        cluster.set_logs("tasks-1", "hello\n");

        cluster.remove_pod("tasks-1");
        cluster.remove_pod("never-existed");

        assert_eq!(
            cluster.list_pods(Some(Service::Tasks)).await.unwrap().len(),
            1
        );
        assert_eq!(
            cluster.logs(&LogQuery::tail("tasks-1", 10)).await,
            Err(ClusterError::not_found("Pod", "tasks-1"))
        );
        cluster.put_pod(
            Some(Service::Tasks),
            FakeCluster::running_pod(Service::Tasks, "tasks-1"),
        );
        assert_eq!(
            cluster.logs(&LogQuery::tail("tasks-1", 10)).await.unwrap(),
            ""
        );
    }

    #[tokio::test]
    async fn logs_return_the_tail_of_the_scripted_text() {
        let cluster = FakeCluster::healthy();
        cluster.set_logs("tasks-1", "one\ntwo\nthree\n");
        let mut whole = LogQuery::tail("tasks-1", 0);
        whole.tail_lines = None;

        assert_eq!(
            cluster.logs(&LogQuery::tail("tasks-1", 2)).await.unwrap(),
            "two\nthree\n"
        );
        assert_eq!(cluster.logs(&whole).await.unwrap(), "one\ntwo\nthree\n");
        assert_eq!(
            cluster.logs(&LogQuery::tail("tasks-2", 2)).await.unwrap(),
            ""
        );
        assert_eq!(cluster.calls()[0], Call::Logs(LogQuery::tail("tasks-1", 2)));
    }

    #[tokio::test]
    async fn logs_of_the_previous_run() {
        let cluster = FakeCluster::healthy();
        cluster.set_logs("tasks-1", "starting\n");
        cluster.set_previous_logs("tasks-1", "panic: out of memory\n");
        let previous = |pod: &str| LogQuery {
            previous: true,
            ..LogQuery::tail(pod, 10)
        };

        assert_eq!(
            cluster.logs(&previous("tasks-1")).await.unwrap(),
            "panic: out of memory\n"
        );
        assert_eq!(
            cluster.logs(&previous("tasks-2")).await,
            Err(ClusterError::Invalid(
                "previous terminated container in pod tasks-2 not found".to_owned()
            ))
        );
    }

    #[tokio::test]
    async fn logs_check_the_pod_and_the_container() {
        let cluster = FakeCluster::healthy();
        let container = |container: &str| LogQuery {
            container: Some(container.to_owned()),
            ..LogQuery::tail("tasks-1", 10)
        };

        assert_eq!(
            cluster.logs(&LogQuery::tail("gone", 10)).await,
            Err(ClusterError::not_found("Pod", "gone"))
        );
        assert_eq!(
            cluster.logs(&LogQuery::tail("../secrets", 10)).await,
            Err(ClusterError::Invalid(
                "`../secrets` is not a valid Pod name".to_owned()
            ))
        );
        assert_eq!(cluster.logs(&container("tasks")).await.unwrap(), "");
        assert_eq!(
            cluster.logs(&container("proxy")).await,
            Err(ClusterError::Invalid(
                "container proxy is not valid for pod tasks-1".to_owned()
            ))
        );
        assert_eq!(
            cluster.logs(&container("Bad Name")).await,
            Err(ClusterError::Invalid(
                "`Bad Name` is not a valid container name".to_owned()
            ))
        );
    }

    #[test]
    fn tail_keeps_the_last_lines() {
        assert_eq!(tail("a\nb\nc\n", 2), "b\nc\n");
        assert_eq!(tail("a\nb\nc", 2), "b\nc");
        assert_eq!(tail("a\nb\n", 5), "a\nb\n");
        assert_eq!(tail("a\nb\n", 0), "");
        assert_eq!(tail("", 3), "");
    }

    #[tokio::test]
    async fn events_are_sorted_and_filtered_by_object() {
        let cluster = FakeCluster::healthy();
        cluster.add_event(event("BackOff", "Pod", "tasks-1", "2026-01-01T00:00:30Z"));
        cluster.add_event(event(
            "ScalingReplicaSet",
            "Deployment",
            "tasks",
            "2026-01-01T00:00:10Z",
        ));
        cluster.add_event(event("Unhealthy", "Pod", "tasks-1", "2026-01-01T00:00:20Z"));
        let pod = ObjectRef::Pod("tasks-1".to_owned());
        let deployment = ObjectRef::Deployment(Service::Tasks);
        let reasons = |events: Vec<Event>| -> Vec<String> {
            events.into_iter().map(|event| event.reason).collect()
        };

        assert_eq!(
            reasons(cluster.list_events(None).await.unwrap()),
            ["ScalingReplicaSet", "Unhealthy", "BackOff"]
        );
        assert_eq!(
            reasons(cluster.list_events(Some(&pod)).await.unwrap()),
            ["Unhealthy", "BackOff"]
        );
        assert_eq!(
            reasons(cluster.list_events(Some(&deployment)).await.unwrap()),
            ["ScalingReplicaSet"]
        );
        assert_eq!(
            cluster
                .list_events(Some(&ObjectRef::Pod("a,b=c".to_owned())))
                .await,
            Err(ClusterError::Invalid(
                "`a,b=c` is not a valid Pod name".to_owned()
            ))
        );
        assert_eq!(cluster.calls()[1], Call::ListEvents(Some(pod)));
    }

    #[tokio::test]
    async fn describe_returns_the_object_with_its_events() {
        let cluster = FakeCluster::healthy();
        cluster.add_event(event("BackOff", "Pod", "tasks-1", "2026-01-01T00:00:30Z"));
        let pod = ObjectRef::Pod("tasks-1".to_owned());
        let deployment = ObjectRef::Deployment(Service::Tasks);

        let Description::Pod {
            pod: described,
            events,
        } = cluster.describe(&pod).await.unwrap()
        else {
            panic!("expected a pod");
        };
        assert_eq!(described.name, "tasks-1");
        assert_eq!(events.len(), 1);

        let Description::Deployment {
            deployment: described,
            events,
        } = cluster.describe(&deployment).await.unwrap()
        else {
            panic!("expected a deployment");
        };
        assert_eq!(Some(described), cluster.deployment(Service::Tasks));
        assert_eq!(events, []);

        assert_eq!(
            cluster.calls(),
            [Call::Describe(pod), Call::Describe(deployment)]
        );
    }

    #[tokio::test]
    async fn describe_a_missing_object() {
        let cluster = FakeCluster::new();

        assert_eq!(
            cluster.describe(&ObjectRef::Pod("gone".to_owned())).await,
            Err(ClusterError::not_found("Pod", "gone"))
        );
        assert_eq!(
            cluster
                .describe(&ObjectRef::Deployment(Service::Gateway))
                .await,
            Err(ClusterError::not_found("Deployment", "gateway"))
        );
    }

    #[tokio::test]
    async fn scale_changes_the_desired_replicas_only() {
        let cluster = FakeCluster::healthy();

        cluster.scale(Service::Tasks, 0).await.unwrap();

        let deployment = cluster.deployment(Service::Tasks).unwrap();
        assert_eq!(deployment.replicas.desired, 0);
        // No controller runs: the pods are still there until the test
        // removes them.
        assert_eq!(deployment.replicas.ready, 2);
        assert_eq!(deployment.revision, Some(1));
        assert_eq!(
            cluster.calls(),
            [Call::Scale {
                service: Service::Tasks,
                replicas: 0
            }]
        );
    }

    #[tokio::test]
    async fn scale_errors() {
        let cluster = FakeCluster::new();
        cluster.add_deployment(Service::Tasks, 1, FakeCluster::template(Service::Tasks));

        assert_eq!(
            cluster.scale(Service::Gateway, 2).await,
            Err(ClusterError::not_found("Deployment", "gateway"))
        );
        assert_eq!(
            cluster.scale(Service::Tasks, u32::MAX).await,
            Err(ClusterError::Invalid(
                "4294967295 replicas is more than Kubernetes accepts".to_owned()
            ))
        );
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().replicas.desired,
            1
        );
    }

    #[tokio::test]
    async fn restart_creates_a_revision_stamped_with_the_clock() {
        let cluster = FakeCluster::healthy();

        cluster.restart(Service::Tasks).await.unwrap();
        cluster.restart(Service::Tasks).await.unwrap();

        let history = cluster.rollout_history(Service::Tasks).await.unwrap();
        let summary: Vec<(u64, &str, Option<&str>, bool, u32)> = history
            .iter()
            .map(|revision| {
                (
                    revision.revision,
                    revision.replica_set.as_str(),
                    revision.template.restarted_at.as_deref(),
                    revision.current,
                    revision.replicas,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (1, "tasks-rs1", None, false, 0),
                (2, "tasks-rs2", Some("2026-01-01T00:00:00Z"), false, 0),
                (3, "tasks-rs3", Some("2026-01-01T00:00:01Z"), true, 2),
            ]
        );
        assert_eq!(history[0].created_at, Some(at("2026-01-01T00:00:00Z")));
        assert_eq!(history[2].created_at, Some(at("2026-01-01T00:00:01Z")));
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().revision,
            Some(3)
        );
        assert_eq!(
            cluster.deployment(Service::Gateway).unwrap().revision,
            Some(1)
        );
    }

    #[tokio::test]
    async fn set_now_moves_the_clock() {
        let cluster = FakeCluster::healthy();
        cluster.set_now(at("2026-12-07T14:45:08Z"));

        cluster.restart(Service::Tasks).await.unwrap();

        assert_eq!(
            cluster
                .deployment(Service::Tasks)
                .unwrap()
                .template
                .restarted_at
                .as_deref(),
            Some("2026-12-07T14:45:08Z")
        );
    }

    #[tokio::test]
    async fn set_memory_limit_creates_a_revision() {
        let cluster = FakeCluster::healthy();

        cluster
            .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(512))
            .await
            .unwrap();

        assert_eq!(
            memory_limit(&cluster, Service::Tasks).as_deref(),
            Some("512Mi")
        );
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().revision,
            Some(2)
        );
        assert_eq!(
            cluster.calls(),
            [Call::SetMemoryLimit {
                service: Service::Tasks,
                limit: MemoryLimit::from_mebibytes(512),
            }]
        );
    }

    #[tokio::test]
    async fn an_unchanged_template_is_not_a_new_revision() {
        let cluster = FakeCluster::healthy();

        cluster
            .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(256))
            .await
            .unwrap();

        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().revision,
            Some(1)
        );
        assert_eq!(
            cluster.rollout_history(Service::Tasks).await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn a_template_seen_before_gets_its_replica_set_back() {
        let cluster = FakeCluster::healthy();
        let limit = |mebibytes| MemoryLimit::from_mebibytes(mebibytes);

        cluster
            .set_memory_limit(Service::Tasks, limit(512))
            .await
            .unwrap();
        cluster
            .set_memory_limit(Service::Tasks, limit(256))
            .await
            .unwrap();

        let history = cluster.rollout_history(Service::Tasks).await.unwrap();
        let summary: Vec<(u64, &str)> = history
            .iter()
            .map(|revision| (revision.revision, revision.replica_set.as_str()))
            .collect();
        assert_eq!(summary, [(2, "tasks-rs2"), (3, "tasks-rs1")]);
        // The ReplicaSet keeps its creation time.
        assert_eq!(history[1].created_at, Some(at("2026-01-01T00:00:00Z")));
    }

    #[tokio::test]
    async fn set_memory_limit_errors() {
        let cluster = FakeCluster::new();
        let mut template = FakeCluster::template(Service::Tasks);
        template.containers[0].name = "app".to_owned();
        template.containers.push(ContainerSpec {
            name: "proxy".to_owned(),
            image: "envoy:1".to_owned(),
            env: vec![],
            resources: Resources::default(),
        });
        cluster.add_deployment(Service::Tasks, 1, template);
        let limit = MemoryLimit::from_mebibytes(512);

        assert_eq!(
            cluster.set_memory_limit(Service::Tasks, limit).await,
            Err(ClusterError::AmbiguousContainer {
                service: Service::Tasks,
                containers: vec!["app".to_owned(), "proxy".to_owned()],
            })
        );
        assert_eq!(
            cluster.set_memory_limit(Service::Gateway, limit).await,
            Err(ClusterError::not_found("Deployment", "gateway"))
        );
    }

    #[tokio::test]
    async fn set_memory_limit_patches_the_only_container_whatever_its_name() {
        let cluster = FakeCluster::new();
        let mut template = FakeCluster::template(Service::Tasks);
        template.containers[0].name = "app".to_owned();
        cluster.add_deployment(Service::Tasks, 1, template);

        cluster
            .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(64))
            .await
            .unwrap();

        assert_eq!(
            memory_limit(&cluster, Service::Tasks).as_deref(),
            Some("64Mi")
        );
    }

    fn env(cluster: &FakeCluster, service: Service) -> Vec<(String, Option<String>)> {
        cluster.deployment(service).unwrap().template.containers[0]
            .env
            .iter()
            .map(|variable| (variable.name.clone(), variable.value.clone()))
            .collect()
    }

    fn variable(name: &str, value: &str) -> (String, Option<String>) {
        (name.to_owned(), Some(value.to_owned()))
    }

    #[tokio::test]
    async fn set_env_var_adds_a_variable_and_creates_a_revision() {
        let cluster = FakeCluster::healthy();

        cluster
            .set_env_var(Service::Gateway, "UPSTREAM_TIMEOUT_MS", Some("1"))
            .await
            .unwrap();

        assert_eq!(
            env(&cluster, Service::Gateway),
            [variable("UPSTREAM_TIMEOUT_MS", "1")]
        );
        assert_eq!(
            cluster.deployment(Service::Gateway).unwrap().revision,
            Some(2)
        );
        assert_eq!(env(&cluster, Service::Tasks), []);
        assert_eq!(
            cluster.calls(),
            [Call::SetEnvVar {
                service: Service::Gateway,
                name: "UPSTREAM_TIMEOUT_MS".to_owned(),
                value: Some("1".to_owned()),
            }]
        );
    }

    #[tokio::test]
    async fn set_env_var_changes_a_variable_in_place() {
        let cluster = FakeCluster::new();
        let mut template = FakeCluster::template(Service::Tasks);
        template.containers[0].env = vec![
            EnvVar {
                name: "NOTIFIER_URL".to_owned(),
                value: Some("http://notifier:8080".to_owned()),
                value_from: None,
            },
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
        cluster.add_deployment(Service::Tasks, 1, template);

        cluster
            .set_env_var(Service::Tasks, "NOTIFIER_URL", Some("http://nowhere:8080"))
            .await
            .unwrap();
        cluster
            .set_env_var(Service::Tasks, "DATABASE_URL", Some("postgres://db/tasks"))
            .await
            .unwrap();

        let template = cluster.deployment(Service::Tasks).unwrap().template;
        assert_eq!(
            env(&cluster, Service::Tasks),
            [
                variable("NOTIFIER_URL", "http://nowhere:8080"),
                variable("DATABASE_URL", "postgres://db/tasks"),
                variable("NOTIFIER_TIMEOUT_MS", "2000"),
            ]
        );
        // The value replaces the source it came from.
        assert_eq!(template.containers[0].env[1].value_from, None);
    }

    #[tokio::test]
    async fn set_env_var_removes_a_variable() {
        let cluster = FakeCluster::healthy();
        cluster
            .set_env_var(Service::Gateway, "UPSTREAM_TIMEOUT_MS", Some("1"))
            .await
            .unwrap();

        cluster
            .set_env_var(Service::Gateway, "UPSTREAM_TIMEOUT_MS", None)
            .await
            .unwrap();

        assert_eq!(env(&cluster, Service::Gateway), []);
        // Back to the first template: its ReplicaSet returns under a new
        // revision number.
        let history = cluster.rollout_history(Service::Gateway).await.unwrap();
        let summary: Vec<(u64, &str)> = history
            .iter()
            .map(|revision| (revision.revision, revision.replica_set.as_str()))
            .collect();
        assert_eq!(summary, [(2, "gateway-rs2"), (3, "gateway-rs1")]);
    }

    #[tokio::test]
    async fn set_env_var_without_a_change_is_not_a_new_revision() {
        let cluster = FakeCluster::healthy();

        cluster
            .set_env_var(Service::Gateway, "UPSTREAM_TIMEOUT_MS", None)
            .await
            .unwrap();
        cluster
            .set_env_var(Service::Gateway, "UPSTREAM_TIMEOUT_MS", Some("1"))
            .await
            .unwrap();
        cluster
            .set_env_var(Service::Gateway, "UPSTREAM_TIMEOUT_MS", Some("1"))
            .await
            .unwrap();

        assert_eq!(
            cluster.deployment(Service::Gateway).unwrap().revision,
            Some(2)
        );
        assert_eq!(cluster.calls().len(), 3);
    }

    #[tokio::test]
    async fn set_env_var_errors() {
        let cluster = FakeCluster::new();
        let mut template = FakeCluster::template(Service::Tasks);
        template.containers[0].name = "app".to_owned();
        template.containers.push(ContainerSpec {
            name: "proxy".to_owned(),
            image: "envoy:1".to_owned(),
            env: vec![],
            resources: Resources::default(),
        });
        cluster.add_deployment(Service::Tasks, 1, template);

        assert_eq!(
            cluster
                .set_env_var(Service::Tasks, "NOTIFIER_TIMEOUT_MS", Some("1"))
                .await,
            Err(ClusterError::AmbiguousContainer {
                service: Service::Tasks,
                containers: vec!["app".to_owned(), "proxy".to_owned()],
            })
        );
        assert_eq!(
            cluster
                .set_env_var(Service::Gateway, "UPSTREAM_TIMEOUT_MS", Some("1"))
                .await,
            Err(ClusterError::not_found("Deployment", "gateway"))
        );
        assert_eq!(
            cluster.set_env_var(Service::Tasks, "A=B", Some("1")).await,
            Err(ClusterError::Invalid(
                "`A=B` is not a valid environment variable name".to_owned()
            ))
        );
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().revision,
            Some(1)
        );
    }

    #[tokio::test]
    async fn rollback_restores_the_previous_template_under_a_new_revision() {
        let cluster = FakeCluster::healthy();
        cluster
            .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(64))
            .await
            .unwrap();

        let rollback = cluster.rollback(Service::Tasks).await.unwrap();

        assert_eq!(rollback, Rollback { from: 2, to: 1 });
        assert_eq!(
            memory_limit(&cluster, Service::Tasks).as_deref(),
            Some("256Mi")
        );
        let history = cluster.rollout_history(Service::Tasks).await.unwrap();
        let summary: Vec<(u64, &str, bool)> = history
            .iter()
            .map(|revision| {
                (
                    revision.revision,
                    revision.replica_set.as_str(),
                    revision.current,
                )
            })
            .collect();
        assert_eq!(summary, [(2, "tasks-rs2", false), (3, "tasks-rs1", true)]);
    }

    #[tokio::test]
    async fn a_second_rollback_undoes_the_first() {
        let cluster = FakeCluster::healthy();
        cluster
            .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(64))
            .await
            .unwrap();

        let first = cluster.rollback(Service::Tasks).await.unwrap();
        let second = cluster.rollback(Service::Tasks).await.unwrap();

        assert_eq!(first, Rollback { from: 2, to: 1 });
        assert_eq!(second, Rollback { from: 3, to: 2 });
        assert_eq!(
            memory_limit(&cluster, Service::Tasks).as_deref(),
            Some("64Mi")
        );
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().revision,
            Some(4)
        );
    }

    #[tokio::test]
    async fn rollback_after_a_restart_returns_to_the_template_before_the_restart() {
        let cluster = FakeCluster::healthy();
        cluster
            .set_memory_limit(Service::Tasks, MemoryLimit::from_mebibytes(64))
            .await
            .unwrap();
        cluster.restart(Service::Tasks).await.unwrap();

        cluster.rollback(Service::Tasks).await.unwrap();

        // Still the lowered limit: "previous" is not "last known good".
        let template = cluster.deployment(Service::Tasks).unwrap().template;
        assert_eq!(
            template.containers[0].resources.memory_limit.as_deref(),
            Some("64Mi")
        );
        assert_eq!(template.restarted_at, None);
    }

    #[tokio::test]
    async fn rollback_errors() {
        let cluster = FakeCluster::healthy();

        assert_eq!(
            cluster.rollback(Service::Tasks).await,
            Err(ClusterError::NoPreviousRevision(Service::Tasks))
        );

        cluster.restart(Service::Tasks).await.unwrap();
        cluster.set_paused(Service::Tasks, true);
        cluster.set_paused(Service::Notifier, true);
        assert!(cluster.deployment(Service::Tasks).unwrap().paused);
        assert_eq!(
            cluster.rollback(Service::Tasks).await,
            Err(ClusterError::Paused(Service::Tasks))
        );

        cluster.set_paused(Service::Tasks, false);
        assert_eq!(
            cluster.rollback(Service::Tasks).await,
            Ok(Rollback { from: 2, to: 1 })
        );

        let empty = FakeCluster::new();
        empty.set_paused(Service::Tasks, true);
        assert_eq!(
            empty.rollback(Service::Tasks).await,
            Err(ClusterError::not_found("Deployment", "tasks"))
        );
        assert_eq!(
            empty.rollout_history(Service::Tasks).await,
            Err(ClusterError::not_found("Deployment", "tasks"))
        );
        assert_eq!(
            empty.restart(Service::Tasks).await,
            Err(ClusterError::not_found("Deployment", "tasks"))
        );
    }

    #[tokio::test]
    async fn custom_objects_are_created_listed_and_deleted() {
        let cluster = FakeCluster::new();
        let network = chaos("NetworkChaos", "networkchaos");
        let pod_kill = chaos("PodChaos", "podchaos");
        cluster
            .create_object(&object(&network, "round-12-b", "12"))
            .await
            .unwrap();
        cluster
            .create_object(&object(&network, "round-12-a", "12"))
            .await
            .unwrap();
        cluster
            .create_object(&object(&network, "round-13", "13"))
            .await
            .unwrap();
        cluster
            .create_object(&object(&pod_kill, "round-12", "12"))
            .await
            .unwrap();
        let names = |objects: Vec<CustomObject>| -> Vec<String> {
            objects.into_iter().map(|object| object.name).collect()
        };

        assert_eq!(
            names(cluster.list_objects(&network, &round("12")).await.unwrap()),
            ["round-12-a", "round-12-b"]
        );
        assert_eq!(
            names(
                cluster
                    .list_objects(&network, &BTreeMap::new())
                    .await
                    .unwrap()
            ),
            ["round-12-a", "round-12-b", "round-13"]
        );
        assert_eq!(
            names(cluster.list_objects(&pod_kill, &round("13")).await.unwrap()),
            Vec::<String>::new()
        );

        cluster.delete_object(&network, "round-12-a").await.unwrap();

        assert_eq!(
            names(cluster.objects()),
            ["round-12-b", "round-13", "round-12"]
        );
        assert_eq!(
            cluster.calls()[4],
            Call::ListObjects {
                kind: network.clone(),
                labels: round("12"),
            }
        );
        assert_eq!(
            cluster.calls().last(),
            Some(&Call::DeleteObject {
                kind: network,
                name: "round-12-a".to_owned(),
            })
        );
    }

    #[tokio::test]
    async fn custom_object_errors() {
        let cluster = FakeCluster::new();
        let network = chaos("NetworkChaos", "networkchaos");
        let attack = object(&network, "round-12", "12");
        cluster.create_object(&attack).await.unwrap();

        assert_eq!(
            cluster.create_object(&attack).await,
            Err(ClusterError::Conflict(
                "networkchaos.chaos-mesh.org \"round-12\" already exists".to_owned()
            ))
        );
        assert_eq!(
            cluster
                .create_object(&object(&network, "Round 12", "12"))
                .await,
            Err(ClusterError::Invalid(
                "`Round 12` is not a valid NetworkChaos name".to_owned()
            ))
        );
        assert_eq!(
            cluster.delete_object(&network, "round-99").await,
            Err(ClusterError::not_found("NetworkChaos", "round-99"))
        );
        assert_eq!(
            cluster.delete_object(&network, "a/b").await,
            Err(ClusterError::Invalid(
                "`a/b` is not a valid NetworkChaos name".to_owned()
            ))
        );
        // Same name, other kind: not the same object.
        assert_eq!(
            cluster
                .delete_object(&chaos("PodChaos", "podchaos"), "round-12")
                .await,
            Err(ClusterError::not_found("PodChaos", "round-12"))
        );
        assert_eq!(cluster.objects(), std::slice::from_ref(&attack));
        assert_eq!(cluster.calls()[0], Call::CreateObject(attack));
    }

    #[tokio::test]
    async fn fail_next_fails_one_call_of_the_operation_and_records_it() {
        let cluster = FakeCluster::healthy();
        let timeout = ClusterError::Unreachable("timeout".to_owned());
        let forbidden = ClusterError::Forbidden("no".to_owned());
        cluster.fail_next(Operation::Scale, timeout.clone());
        cluster.fail_next(Operation::Scale, forbidden.clone());
        cluster.fail_next(Operation::Restart, timeout.clone());

        // Other operations are not affected.
        assert!(cluster.list_pods(None).await.is_ok());

        assert_eq!(cluster.scale(Service::Tasks, 3).await, Err(timeout.clone()));
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().replicas.desired,
            2
        );
        assert_eq!(cluster.scale(Service::Tasks, 3).await, Err(forbidden));
        assert_eq!(cluster.scale(Service::Tasks, 3).await, Ok(()));
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().replicas.desired,
            3
        );

        assert_eq!(cluster.restart(Service::Tasks).await, Err(timeout));
        assert_eq!(
            cluster.deployment(Service::Tasks).unwrap().revision,
            Some(1)
        );

        let scale = Call::Scale {
            service: Service::Tasks,
            replicas: 3,
        };
        assert_eq!(
            cluster.calls(),
            [
                Call::ListPods(None),
                scale.clone(),
                scale.clone(),
                scale,
                Call::Restart(Service::Tasks),
            ]
        );
    }

    #[tokio::test]
    async fn every_operation_can_be_made_to_fail() {
        let cluster = FakeCluster::healthy();
        let down = ClusterError::Unreachable("down".to_owned());
        let kind = chaos("NetworkChaos", "networkchaos");
        let pod = ObjectRef::Pod("tasks-1".to_owned());
        let limit = MemoryLimit::from_mebibytes(512);
        let operations = [
            Operation::ListPods,
            Operation::Logs,
            Operation::ListEvents,
            Operation::Describe,
            Operation::RolloutHistory,
            Operation::Scale,
            Operation::Restart,
            Operation::Rollback,
            Operation::SetMemoryLimit,
            Operation::SetEnvVar,
            Operation::CreateObject,
            Operation::DeleteObject,
            Operation::ListObjects,
        ];
        for operation in operations {
            cluster.fail_next(operation, down.clone());
        }

        assert_eq!(cluster.list_pods(None).await, Err(down.clone()));
        assert_eq!(
            cluster.logs(&LogQuery::tail("tasks-1", 1)).await,
            Err(down.clone())
        );
        assert_eq!(cluster.list_events(None).await, Err(down.clone()));
        assert_eq!(cluster.describe(&pod).await, Err(down.clone()));
        assert_eq!(
            cluster.rollout_history(Service::Tasks).await,
            Err(down.clone())
        );
        assert_eq!(cluster.scale(Service::Tasks, 1).await, Err(down.clone()));
        assert_eq!(cluster.restart(Service::Tasks).await, Err(down.clone()));
        assert_eq!(cluster.rollback(Service::Tasks).await, Err(down.clone()));
        assert_eq!(
            cluster.set_memory_limit(Service::Tasks, limit).await,
            Err(down.clone())
        );
        assert_eq!(
            cluster
                .set_env_var(Service::Tasks, "NOTIFIER_TIMEOUT_MS", Some("1"))
                .await,
            Err(down.clone())
        );
        assert_eq!(
            cluster.create_object(&object(&kind, "round-1", "1")).await,
            Err(down.clone())
        );
        assert_eq!(
            cluster.delete_object(&kind, "round-1").await,
            Err(down.clone())
        );
        assert_eq!(
            cluster.list_objects(&kind, &BTreeMap::new()).await,
            Err(down)
        );

        let called: Vec<Operation> = cluster.calls().iter().map(Call::operation).collect();
        assert_eq!(called, operations);
    }

    #[tokio::test]
    async fn the_fake_is_usable_as_a_shared_trait_object() {
        let fake = Arc::new(FakeCluster::healthy());
        let cluster: Arc<dyn Cluster> = fake.clone();

        let task = tokio::spawn(async move { cluster.scale(Service::Gateway, 5).await });
        task.await.unwrap().unwrap();

        assert_eq!(
            fake.deployment(Service::Gateway).unwrap().replicas.desired,
            5
        );
    }
}
