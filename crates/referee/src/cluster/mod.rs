//! The referee's access to the Kubernetes cluster.
//!
//! The referee is the only component of the game that talks to Kubernetes
//! (ADR-002). Everything it does there goes through the [`Cluster`] trait:
//! the observation and action tools of Blue, the faults of Red, and the
//! cleanup of a round.
//!
//! - [`KubeCluster`] is the real implementation, on `kube`.
//! - [`FakeCluster`] is an in-memory implementation for tests: it is
//!   scripted by the test, records every call and can be told to fail.
//!
//! # Scope
//!
//! A client is bound to one namespace when it is built ([`ARENA_NAMESPACE`]
//! in the game) and no operation takes a namespace, so a caller cannot reach
//! outside of it. Deployments are designated by a [`Service`]: the three
//! services of the target application are the only deployments the client
//! can read or change.
//!
//! The client enforces no rule of the game. The bounds of the tools (1 to 5
//! replicas, at most 1 GiB, results truncated to 2,000 characters) and the
//! budgets belong to the callers; the types are made so that those checks
//! are one comparison away ([`MemoryLimit::bytes`], plain `u32` replicas,
//! `Serialize` outputs).
//!
//! # Rollout history and rollback
//!
//! Kubernetes has no API call for either; both are built on the ReplicaSets
//! of the deployment, like `kubectl rollout history` and `kubectl rollout
//! undo`.
//!
//! - A deployment keeps one ReplicaSet per distinct pod template it has had,
//!   numbered by the `deployment.kubernetes.io/revision` annotation. The
//!   history is the list of the ReplicaSets it owns, sorted by that number.
//! - A rollback replaces the pod template of the deployment with the one of
//!   the **second highest revision**, whatever state that revision was in.
//!   It is "the previous template", not "the last one that worked".
//! - Kubernetes then gives the restored ReplicaSet a new, highest revision
//!   number. So a second rollback in a row undoes the first one, and
//!   revision numbers are not contiguous.
//! - Only a change of the pod template creates a revision. A restart, a new
//!   memory limit and a changed environment variable each create one;
//!   scaling does not. After "bad config, then restart", a rollback
//!   therefore returns to the bad config.
//! - Only the pod template is restored: the replica count and the
//!   annotations of the deployment (among them `kubernetes.io/change-cause`)
//!   are left as they are.
//! - Old ReplicaSets are garbage-collected beyond `revisionHistoryLimit` (10
//!   by default). With a single revision left, a rollback fails with
//!   [`ClusterError::NoPreviousRevision`].
//! - A paused deployment is not rolled back ([`ClusterError::Paused`]).
//! - The read of the history and the patch are two requests: a rollout that
//!   happens in between is not detected.
//!
//! # Custom objects
//!
//! Six of the eight faults are Chaos Mesh objects. The client offers three
//! generic operations on namespaced custom objects ([`Cluster::create_object`],
//! [`Cluster::delete_object`], [`Cluster::list_objects`]) and knows nothing
//! about Chaos Mesh: which kinds exist and what their `spec` contains is the
//! business of the fault catalogue.
//!
//! The namespace of the client is where the object is created. It does not
//! constrain what the `spec` of a Chaos Mesh experiment selects: keeping
//! selectors inside the namespace is up to the catalogue.
//!
//! # Permissions used
//!
//! All in the namespace of the client:
//!
//! | Resource | Verbs | Used by |
//! | --- | --- | --- |
//! | `deployments` (`apps`) | `get`, `patch` | every deployment operation, the environment variable included |
//! | `replicasets` (`apps`) | `list` | rollout history, rollback |
//! | `pods` | `get`, `list` | pods, describe |
//! | `pods/log` | `get` | logs |
//! | `events` | `list` | events, describe |
//! | each custom resource | `create`, `delete`, `list` | custom objects |
//!
//! Scaling patches `spec.replicas` on the deployment, not the `scale`
//! subresource, so `deployments/scale` is not needed.

mod convert;
mod error;
mod fake;
mod real;
mod request;
mod types;
mod unavailable;

use std::collections::BTreeMap;

use async_trait::async_trait;
use common::Service;

pub use self::error::ClusterError;
pub use self::fake::{Call, FakeCluster, Operation};
pub use self::real::KubeCluster;
pub(crate) use self::real::{api_error, with_request_timeout};
pub(crate) use self::request::validate_name;
pub use self::types::{
    Condition, Container, ContainerSpec, ContainerState, CustomKind, CustomObject, Deployment,
    Description, EnvVar, Event, EventKind, LogQuery, MemoryLimit, ObjectRef, Pod, PodPhase,
    PodTemplate, Replicas, Resources, Revision, Rollback, Termination,
};
pub use self::unavailable::UnavailableCluster;

/// The namespace of the target application, the only one the game touches.
pub const ARENA_NAMESPACE: &str = "arena";

/// What the referee can do in the cluster, in the one namespace the
/// implementation is bound to.
///
/// See the [module documentation](self) for the scope, the semantics of the
/// rollback and the permissions each operation needs.
#[async_trait]
pub trait Cluster: Send + Sync {
    /// The namespace every operation is confined to.
    fn namespace(&self) -> &str;

    /// Lists the pods of a service, or every pod of the namespace when
    /// `service` is `None` (the load generator included).
    ///
    /// The pods of a service are those matched by the selector of its
    /// deployment. Pods are sorted by name.
    async fn list_pods(&self, service: Option<Service>) -> Result<Vec<Pod>, ClusterError>;

    /// Reads the logs of a container of a pod.
    async fn logs(&self, query: &LogQuery) -> Result<String, ClusterError>;

    /// Lists the events of the namespace, or only those about `about`,
    /// oldest first.
    ///
    /// Events about a deployment are its scaling decisions; what happens to
    /// its pods (probes, back-offs, kills) is reported on each pod.
    async fn list_events(&self, about: Option<&ObjectRef>) -> Result<Vec<Event>, ClusterError>;

    /// Describes a deployment or a pod, with the events about it.
    async fn describe(&self, object: &ObjectRef) -> Result<Description, ClusterError>;

    /// The rollout history of a deployment, oldest revision first.
    async fn rollout_history(&self, service: Service) -> Result<Vec<Revision>, ClusterError>;

    /// Sets the number of replicas of a deployment. Zero stops the service.
    async fn scale(&self, service: Service, replicas: u32) -> Result<(), ClusterError>;

    /// Restarts a deployment: its pods are replaced, following its rollout
    /// strategy. This creates a new revision.
    async fn restart(&self, service: Service) -> Result<(), ClusterError>;

    /// Rolls a deployment back to its previous pod template.
    async fn rollback(&self, service: Service) -> Result<Rollback, ClusterError>;

    /// Sets the memory limit of the container of a deployment. This creates
    /// a new revision and replaces the pods.
    ///
    /// The container is the one named after the service or, failing that,
    /// the only container of the pod template. The memory request is not
    /// touched: Kubernetes rejects a limit lower than the request
    /// ([`ClusterError::Invalid`]).
    async fn set_memory_limit(
        &self,
        service: Service,
        limit: MemoryLimit,
    ) -> Result<(), ClusterError>;

    /// Sets an environment variable of the container of a deployment, or
    /// removes it when `value` is `None`. This creates a new revision and
    /// replaces the pods, unless the variable already is as asked.
    ///
    /// The container is chosen like in
    /// [`set_memory_limit`](Self::set_memory_limit). Only a variable written
    /// in the pod template can be changed: one whose value comes from a
    /// secret or a config map is refused by Kubernetes
    /// ([`ClusterError::Invalid`]). Removing a variable that is not set
    /// changes nothing and succeeds.
    async fn set_env_var(
        &self,
        service: Service,
        name: &str,
        value: Option<&str>,
    ) -> Result<(), ClusterError>;

    /// Creates a custom object. Fails with [`ClusterError::Conflict`] if an
    /// object of that kind and name already exists.
    /// Sets the replicas of the spare copy of `service`, the deployment
    /// `<service>-spare`: a preventive defence the referee sets up at the
    /// start of a round. Git keeps it at 0.
    async fn scale_spare(&self, service: Service, replicas: u32) -> Result<(), ClusterError>;

    async fn create_object(&self, object: &CustomObject) -> Result<(), ClusterError>;

    /// Deletes a custom object. Fails with [`ClusterError::NotFound`] if it
    /// does not exist.
    async fn delete_object(&self, kind: &CustomKind, name: &str) -> Result<(), ClusterError>;

    /// Lists the custom objects of a kind that carry every given label,
    /// sorted by name. No label lists them all.
    async fn list_objects(
        &self,
        kind: &CustomKind,
        labels: &BTreeMap<String, String>,
    ) -> Result<Vec<CustomObject>, ClusterError>;
}
