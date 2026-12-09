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
//!     second: None,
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
//! Every kind may target any of the three services, except `cpu_stress`,
//! which does not hold on `gateway` and targets `tasks` and `notifier` only.
//!
//! | Kind | Intensity (default) | Becomes | Removed by |
//! | --- | --- | --- | --- |
//! | `pod_kill` | none | `PodChaos`, `pod-failure`: the image of every pod of the service swapped for a pause image | deleting the object; Chaos Mesh puts the image back |
//! | `network_latency` | 200 to 1,000 ms (600) | `NetworkChaos`, `delay` on everything the pods send | deleting the object |
//! | `packet_loss` | 40 to 60 % (40) | `NetworkChaos`, `loss` on everything the pods send | deleting the object |
//! | `http_error` | none | `HTTPChaos`, `abort` of the requests on port 8080 and path `/api/*` (`/events` on notifier) | deleting the object |
//! | `cpu_stress` | 4 to 8 workers (4), not on `gateway` | `StressChaos`, CPU stressor at 100 % load | deleting the object |
//! | `memory_stress` | 256 to 1,024 MiB (512) | `StressChaos`, memory stressor with one worker | deleting the object |
//! | `bad_config` | none | strategic merge patch: one environment variable of the deployment | putting the previous value back, if the wrong one is still there |
//! | `scale_to_zero` | none | merge patch: `spec.replicas = 0` | putting the previous count back, if it is still zero |
//!
//! An attack without intensity gets the default of its kind; an intensity
//! on a kind that takes none is refused, like one outside the bounds. Why
//! each bound has its value is written on its constant in [`tuning`]; what
//! each fault is expected to look like to Blue, and which Blue action is the
//! intended repair, is in the [`FaultSpec`] of the kind
//! ([`FaultSpec::expected`], [`FaultSpec::repairs`]). What the smoke test
//! measured is [below](#measured-on-the-staging-cluster).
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
//! Every Chaos Mesh object is named `fault-<round id>` (`fault-<round id>-2`
//! for the second fault of a combined attack) and labelled with
//! `app.kubernetes.io/managed-by: referee` and `arena/round: <round id>`
//! (plus `arena/fault`, `arena/target` and `app.kubernetes.io/part-of`).
//!
//! # Combined attacks
//!
//! An attack may combine two faults. [`check_pair`] says which pairs are
//! allowed, [`pair_rules`] says it to Red; each fault is planned
//! ([`plan_fault`]) and stored before either is applied, and each is an
//! [`Injection`] of its own, removed on its own when Blue names it.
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
//! # Measured on the staging cluster
//!
//! The fault smoke test (M2-13) applied the Chaos Mesh faults to the staging
//! cluster on 2026-12-08 and 2026-12-09: one node with 4 CPUs, k3s 1.37,
//! Chaos Mesh 2.8.9, one replica per service, the load generator at 20
//! requests per second (a fifth of them creations), the network policies in
//! force. Each object was
//! the one [`ChaosFault::object`] builds, created as the referee's service
//! account. "Red" is the referee's rule: an error rate above 0.01, or a
//! gateway p95 above 150 ms or absent. Without a fault: error rate 0, p95
//! 0.068 s.
//!
//! | Kind | Target | Red | Peak | Back to green |
//! | --- | --- | --- | --- | --- |
//! | `pod_kill` | `gateway` | from 7 s, the whole fault (300 s, then 120 s in a second run) | error rate 1, no p95 | 9 s after the removal |
//! | `pod_kill` | `tasks` | from 7 s, the whole 240 s | error rate 1 | 7 s after the removal |
//! | `pod_kill` | `notifier` | from 9 s, the whole 240 s | error rate 0.21, p95 2.35 s | 31 s after the pod was replaced, object still there |
//! | `network_latency`, 200 ms | `notifier` | from 9 s, the whole 120 s | p95 0.44 s | 22 s after the removal |
//! | `packet_loss`, 10 % | `notifier` | never, in 120 s | p95 0.072 s | |
//! | `packet_loss`, 20 % | `notifier` | never, in 120 s | p95 0.074 s | |
//! | `packet_loss`, 30 % | `notifier` | from 25 s, with short green dips | p95 0.33 s | 9 s after the removal |
//! | `packet_loss`, 40 % | `notifier` | from 18 s, the whole 120 s | p95 0.39 s, error rate under 0.005 | 12 s after the removal |
//! | `http_error` | `notifier` | from 5 s, the whole 120 s | error rate 0.21 | 29 s after the removal |
//! | `cpu_stress`, 1 worker | `tasks` | never, in 123 s | p95 0.117 s | |
//! | `cpu_stress`, 1 worker | `notifier` | never, in 180 s | p95 0.073 s | |
//! | `cpu_stress`, 4 workers | `tasks` | from 9 s, the whole 150 s; from 10 s, the whole 212 s in a second run | p95 0.40 s | 22 s after the removal |
//! | `cpu_stress`, 4 workers | `notifier` | from 17 s, the whole 150 s | p95 0.23 s | 18 s after the removal |
//! | `cpu_stress`, 8 workers | `tasks` | from 12 s, the whole 120 s | p95 0.34 s | 22 s after the removal |
//! | `cpu_stress`, 4 workers | `gateway` | a third of the 120 s, in bursts | p95 0.18 s | 6 s after the removal |
//! | `cpu_stress`, 8 workers | `gateway` | the first 20 s of 120 s only | p95 0.18 s | |
//! | `cpu_stress`, 12 workers | `gateway` | never, in 116 s | p95 0.150 s | |
//! | `cpu_stress`, 16 workers | `gateway` | from 5 s, the whole 150 s | error rate 1, p95 8.2 s | 27 s after the removal |
//! | `memory_stress`, 256 MiB | `tasks` | from 10 s, for about 25 s of 90 s | p95 0.52 s, one `OOMKilled` | by itself, object still in place |
//!
//! Measured earlier the same day, with the objects as they were then, all on
//! `gateway`: `network_latency` 600 ms red (p95 0.74 to 1.28 s),
//! `packet_loss` 30 % red (p95 0.47 to 0.61 s), `http_error` red (error rate
//! 1), `pod_kill` as a `pod-kill` red for 2 s only, `cpu_stress` with 2
//! workers never red (p95 0.083 s), `memory_stress` never red.
//!
//! Measured on 2026-12-09, on the same cluster, with no other Chaos Mesh
//! object in place: the second `pod_kill` on `gateway` (with the new pause
//! image), every `notifier` row but `pod_kill` and `cpu_stress`, `cpu_stress`
//! with 8 workers on `tasks` and with 4 to 12 on `gateway`, the second run
//! at 4 on `tasks` and `memory_stress`. The two deployment faults are
//! outside the smoke test: it only creates Chaos Mesh objects.
//!
//! What the measurements settled or corrected:
//!
//! - **Chaos Mesh picks the target pods of an object once.** Confirmed: a
//!   pod created later is not injected, which is why the Blue actions that
//!   replace the pods end a Chaos Mesh fault. With `pod_kill` in place on
//!   `notifier`, replacing the pod brought the SLOs back to green in 31 s
//!   while the object was still there.
//! - **A container restarted in place is not injected again either.** Chaos
//!   Mesh applies a stress once per container. An OOM kill under
//!   `memory_stress` kills the whole container, the stress with it, and the
//!   container comes back clean: a single short outage
//!   ([`tuning::MEMORY_STRESS_MIB`]).
//! - **A killed pod comes back too fast.** The deployment replaces a pod in
//!   about 2 s, which the gateway series barely see. `pod_kill` is therefore
//!   a `pod-failure`: the pods stay, their container runs a pause image, and
//!   they serve nothing until the object goes.
//! - **`HTTPChaos` aborts requests on connections opened before the fault**
//!   too (on `gateway`: error rate 1), whatever the Chaos Mesh documentation
//!   says. Its rules also apply to the calls a pod makes on the port, which
//!   changes nothing here: on `gateway` every request is aborted on the way
//!   in, and `tasks` calls `notifier` on `/events`, outside `/api/*`.
//! - **`cpu_stress` depends on the number of workers, not on the limit
//!   alone.** One worker throttled the container in every period and still
//!   left the SLOs green; one worker per CPU of the node turned them red
//!   ([`tuning::CPU_STRESS_WORKERS`]).
//! - **A gateway that serves nothing is red, not silent,** for as long as it
//!   lasts: the SLO rules turn "no request counted" into an error rate of 1.
//!   An outage shorter than a few seconds (the old `pod-kill`, an OOM kill)
//!   does not show at all.
//! - **The pause image of `pod-failure`** configured in the Chaos Mesh
//!   deployment used to be `gcr.io/google-containers/pause:latest`, which
//!   cannot be pulled any more (403): the failed containers waited in
//!   `ErrImagePull`. The deployment now names the sandbox image of k3s
//!   (arena-deploy#27): the containers run it, are not ready, and are
//!   restarted by their liveness probe every half minute or so, with no
//!   image error.
//! - **`cpu_stress` does not hold on `gateway`**: see
//!   [`tuning::CPU_STRESS_WORKERS`]. The catalogue leaves the gateway out.
//! - **A start of the referee lifts any fault in place**: its start-up
//!   cleanup deletes every object with its labels.

mod catalogue;
pub mod chaos;
mod injection;
pub mod tuning;

pub use self::catalogue::{
    check_pair, pair_rules, AttackError, Bounds, Catalogue, Expectation, FaultSpec, Intensity,
    PairError, Unit, ValidAttack, DEPLOYMENT_KINDS, POD_STOPPING_KINDS,
};
pub use self::chaos::ChaosFault;
pub use self::injection::{
    plan, plan_fault, remove_chaos, safety_duration, Applied, FaultError, Injection, Mechanism,
    Removed,
};
