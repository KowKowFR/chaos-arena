//! The fault catalogue: what Red is allowed to do to the cluster.
//!
//! This module is the single place that says which faults exist, with which
//! parameter and bounds, on which services, what each becomes in Kubernetes
//! and how it is undone. Nothing else in the referee builds a Chaos Mesh
//! object or patches a deployment on behalf of Red.
//!
//! - [`Catalogue`] is the catalogue as data. It serializes: the JSON Red is
//!   shown and the rules [`Catalogue::validate`] enforces are one value.
//! - [`plan`], [`Injection::apply`] and [`Injection::remove`] inject and
//!   remove a fault through the [`Cluster`](crate::cluster::Cluster) trait.
//! - [`remove_chaos`] deletes by label whatever Chaos Mesh object the
//!   referee left in the namespace.
//! - [`tuning`] holds every number, all provisional.
//!
//! ```
//! use std::time::Duration;
//!
//! use common::{Attack, FaultKind, RoundId, Service};
//! use referee::cluster::FakeCluster;
//! use referee::faults::{self, Applied, Catalogue, Removed};
//!
//! # tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
//! let cluster = FakeCluster::healthy();
//! let round: RoundId = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01".parse().unwrap();
//! let attack = Attack {
//!     kind: FaultKind::NetworkLatency,
//!     target: Service::Notifier,
//!     intensity: Some(600),
//!     justification: "Blue missed two network faults out of six.".to_owned(),
//! };
//!
//! // Refuse what the catalogue does not allow, with a message for Red.
//! let attack = Catalogue::standard().validate(&attack)?;
//!
//! // Read the target, then inject. `injection` is what to store.
//! let longest_round = Duration::from_secs(600);
//! let injection = faults::plan(&cluster, round, &attack, longest_round).await?;
//! assert_eq!(injection.apply(&cluster).await?, Applied::Injected);
//!
//! // On a correct diagnosis, or when the round ends.
//! assert_eq!(injection.remove(&cluster).await?, Removed::Lifted);
//! assert_eq!(faults::remove_chaos(&cluster, Some(round)).await?, 0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! # }).unwrap();
//! ```
//!
//! # The eight faults
//!
//! Every kind may target any of the three services.
//!
//! | Kind | Intensity (default) | Becomes | Removed by |
//! | --- | --- | --- | --- |
//! | `pod_kill` | none | `PodChaos`, `pod-failure`: the image of every pod of the service swapped for a pause image | deleting the object; Chaos Mesh puts the image back |
//! | `network_latency` | 200 to 1,000 ms (600) | `NetworkChaos`, `delay` on everything the pods send | deleting the object |
//! | `packet_loss` | 10 to 60 % (30) | `NetworkChaos`, `loss` on everything the pods send | deleting the object |
//! | `http_error` | none | `HTTPChaos`, `abort` of the requests on port 8080 and path `/api/*` (`/events` on notifier) | deleting the object |
//! | `cpu_stress` | 4 to 8 workers (4) | `StressChaos`, CPU stressor at 100 % load | deleting the object |
//! | `memory_stress` | 256 to 1,024 MiB (512) | `StressChaos`, memory stressor with one worker | deleting the object |
//! | `bad_config` | none | strategic merge patch: one environment variable of the deployment | putting the previous value back, if the wrong one is still there |
//! | `scale_to_zero` | none | merge patch: `spec.replicas = 0` | putting the previous count back, if it is still zero |
//!
//! An attack without intensity gets the default of its kind; an intensity
//! on a kind that takes none is refused, like one outside the bounds. Why
//! each bound has its value is written on its constant in [`tuning`]; what
//! each fault is expected to look like to Blue, and which Blue action is the
//! intended repair, is in the [`FaultSpec`] of the kind
//! ([`FaultSpec::expected`], [`FaultSpec::repairs`]). Those expectations are
//! reasoning, not measurements.
//!
//! # Blast radius
//!
//! Whatever Red asks for, a Chaos Mesh object generated here:
//!
//! - is created in `arena`: every operation refuses a cluster client bound
//!   to another namespace ([`FaultError::WrongNamespace`]);
//! - selects with `namespaces: [arena]` and
//!   `labelSelectors: { app.kubernetes.io/name: <service> }`, which Chaos
//!   Mesh combines with "and", and with no other selector field. `pods` in
//!   particular is never written: Chaos Mesh would then ignore the rest;
//! - has no `target` selector, no external target and no free-form stress
//!   option;
//! - uses `mode: all`, so the effect does not depend on which pod was drawn.
//!
//! Nothing from the attack reaches the object but the name of the target
//! service and one bounded number. The tests of [`chaos`] check every object
//! the catalogue can generate against pods of the other services, of other
//! namespaces and of the load generator.
//!
//! ## What the manifests of the target application must provide
//!
//! - **Labels.** The pods of each service carry
//!   `app.kubernetes.io/name: gateway`, `tasks` or `notifier`, and no other
//!   pod of `arena` (the load generator, a database) carries one of those
//!   three values.
//! - **Port.** Each service listens on 8080 and serves its probes and its
//!   metrics outside `/api/` and `/events`.
//! - **One container** runs the service; it is the first of the pod, the one
//!   the stress faults go to.
//! - **Memory limit of at most 256 MiB**, the weakest `memory_stress`.
//! - **A CPU limit** on the container: `cpu_stress` takes it from the
//!   service. The minimum number of workers assumes a node of 4 CPUs.
//! - **Probe timeouts** above 2 seconds, twice the strongest
//!   `network_latency`, or that fault restarts the containers.
//! - **Readiness** that does not depend on the variable `bad_config`
//!   changes, or the new pods never take traffic and the fault does nothing.
//!
//! # How a fault ends
//!
//! - **During a round, only by removal or by a repair.** The six Chaos Mesh
//!   faults carry a `duration` of the longest possible round plus five
//!   minutes ([`safety_duration`]), counted by Chaos Mesh from the creation
//!   of the object. None can stop while the round is played.
//! - **After a crash of the referee, by itself.** That `duration` is also
//!   the safety net: a forgotten object stops injecting at its deadline, and
//!   [`remove_chaos`] finds it by label at the next cleanup. The referee runs
//!   that cleanup when it starts, so a redeployment of the referee lifts
//!   whatever fault was in place (seen on the staging cluster).
//! - **The two deployment faults have no deadline.** A forgotten one stays
//!   until its [`Injection`] is removed or the deployments are restored from
//!   Git, which is what the cleanup of a round does.
//!
//! Every Chaos Mesh object is named `fault-<round id>` and labelled with
//! `app.kubernetes.io/managed-by: referee` and `arena/round: <round id>`
//! (plus `arena/fault`, `arena/target` and `app.kubernetes.io/part-of`).
//!
//! Removing a deployment fault restores what [`plan`] read from the live
//! deployment just before the fault, and only if the fault is still there;
//! see [`Injection::remove`]. A rollback or a scale by Blue is a repair, and
//! is neither undone nor applied a second time.
//!
//! # What Blue must not be shown
//!
//! Chaos Mesh records events in `arena` about its objects, and their kind
//! and name give the fault away. The `events` tool has to leave out the
//! events about the resources of [`chaos::resources`] and about the per-pod
//! objects Chaos Mesh derives from them. An [`Injection`] is as secret as
//! the attack it comes from.
//!
//! # Read in the documentation, not seen on a cluster
//!
//! No cluster was available: field names, selector semantics and the
//! `duration` rule come from the documentation and the API types of Chaos
//! Mesh 2.8.9. The points below follow from that reading and still need the
//! fault smoke test.
//!
//! - Chaos Mesh picks the target pods of an object once. Pods created later
//!   (a restart, a rollback, a new memory limit) are not injected, which is
//!   why those Blue actions end a Chaos Mesh fault.
//! - `HTTPChaos` does not affect requests on a TCP connection opened before
//!   the fault. Callers that keep their connections (the gateway's client,
//!   the load generator) may not see `http_error` at all.
//! - `HTTPChaos` rules apply to both directions on the port: on the gateway,
//!   the calls to `tasks` match `/api/*` as well.
//! - What `memory_stress` kills, the service or the stressor, and whether
//!   the stress survives a restart of the container, depends on the kernel
//!   and on the kubelet. If the container is killed once and comes back
//!   clean, the fault is a single short outage.
//! - `cpu_stress` is nearly all-or-nothing under a tight CPU limit: the
//!   number of workers may change little.
//! - A fault that stops the gateway from answering (`http_error`,
//!   `scale_to_zero` or `pod_kill` on the gateway) leaves the gateway SLO
//!   series without samples instead of red.

mod catalogue;
pub mod chaos;
mod injection;
pub mod tuning;

pub use self::catalogue::{
    AttackError, Bounds, Catalogue, Expectation, FaultSpec, Intensity, Unit, ValidAttack,
};
pub use self::chaos::ChaosFault;
pub use self::injection::{
    plan, remove_chaos, safety_duration, Applied, FaultError, Injection, Mechanism, Removed,
};
