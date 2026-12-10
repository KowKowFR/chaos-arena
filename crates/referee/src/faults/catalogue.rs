//! The catalogue as data, and the validation of an attack against it.
//!
//! A [`Catalogue`] is a list of [`FaultSpec`], one per fault kind. It is
//! plain, serializable data: the JSON Red is shown and the rules
//! [`Catalogue::validate`] enforces are the same value, so they cannot
//! disagree.

use std::fmt;

use common::read_api::Rules;
use common::{Attack, Fault, FaultKind, Service, ToolName};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::tuning;

/// The allowed range of an intensity, both ends included, and the value used
/// when Red gives none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Bounds {
    /// Smallest allowed value.
    pub min: u32,
    /// Largest allowed value.
    pub max: u32,
    /// Value used when the attack has no intensity.
    pub default: u32,
}

/// The unit of an intensity.
///
/// In JSON: `"ms"`, `"percent"`, `"workers"` or `"mib"`. [`Display`] gives
/// the form used in messages: `ms`, `%`, `workers`, `MiB`.
///
/// [`Display`]: fmt::Display
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Unit {
    /// Milliseconds.
    #[serde(rename = "ms")]
    Milliseconds,
    /// Percent, from 0 to 100.
    #[serde(rename = "percent")]
    Percent,
    /// A number of busy threads.
    #[serde(rename = "workers")]
    Workers,
    /// Mebibytes (1,048,576 bytes).
    #[serde(rename = "mib")]
    Mebibytes,
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Milliseconds => "ms",
            Self::Percent => "%",
            Self::Workers => "workers",
            Self::Mebibytes => "MiB",
        })
    }
}

/// The parameter of a fault kind: what [`Attack::intensity`] means for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Intensity {
    /// What the number measures.
    pub meaning: String,
    /// Its unit.
    pub unit: Unit,
    /// Smallest allowed value.
    pub min: u32,
    /// Largest allowed value.
    pub max: u32,
    /// Value used when the attack has no intensity.
    pub default: u32,
}

impl Intensity {
    /// A parameter with the given meaning, unit and bounds.
    #[must_use]
    pub fn new(meaning: &str, unit: Unit, bounds: Bounds) -> Self {
        Self {
            meaning: meaning.to_owned(),
            unit,
            min: bounds.min,
            max: bounds.max,
            default: bounds.default,
        }
    }

    /// Whether `value` is inside the bounds, both ends included.
    #[must_use]
    pub const fn contains(&self, value: u32) -> bool {
        self.min <= value && value <= self.max
    }
}

/// What a fault is expected to look like to Blue.
///
/// The `slo` line of the Chaos Mesh kinds gives what the fault smoke test
/// (M2-13) measured on the staging cluster, with the object of this module
/// created as the referee's service account; the [module documentation](super)
/// has the numbers and what is still to measure. The other lines, and
/// everything about `bad_config` and `scale_to_zero`, which patch the
/// deployments, are reasoning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expectation {
    /// Which SLO series should turn red, and why.
    pub slo: String,
    /// What the `pods` tool should show.
    pub pods: String,
    /// What the `events` tool should show.
    pub events: String,
    /// What the `logs` tool should show.
    pub logs: String,
}

/// One entry of the catalogue: everything the game knows about a fault kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultSpec {
    /// The kind of fault.
    pub kind: FaultKind,
    /// What the fault does to the target.
    pub effect: String,
    /// The services the fault may be applied to.
    pub targets: Vec<Service>,
    /// The parameter of the fault, `null` when it takes none.
    pub intensity: Option<Intensity>,
    /// The Kubernetes object or patch the fault becomes.
    pub technique: String,
    /// How the referee removes the fault.
    pub removal: String,
    /// What the fault is expected to look like to Blue.
    pub expected: Expectation,
    /// The Blue actions that end the fault, the intended one first. Empty
    /// when the fault ends by itself.
    pub repairs: Vec<ToolName>,
    /// Why those actions work, and what else there is to know about them.
    pub repair_note: String,
}

/// The fault catalogue: what Red is allowed to do to the cluster.
///
/// In JSON it is `{ "faults": [ ... ] }`, one [`FaultSpec`] per kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalogue {
    faults: Vec<FaultSpec>,
}

impl Catalogue {
    /// The catalogue of the game: the eight kinds, each on any of the three
    /// services but `cpu_stress` (not on `gateway`), with the bounds of
    /// [`tuning`].
    #[must_use]
    pub fn standard() -> Self {
        Self::new(vec![
            pod_kill(),
            network_latency(),
            packet_loss(),
            http_error(),
            cpu_stress(),
            memory_stress(),
            bad_config(),
            scale_to_zero(),
        ])
    }

    /// A catalogue made of `faults`, for another set of rules or for tests.
    /// When a kind appears twice, its first entry is the one that counts.
    #[must_use]
    pub const fn new(faults: Vec<FaultSpec>) -> Self {
        Self { faults }
    }

    /// The entries, in catalogue order.
    #[must_use]
    pub fn faults(&self) -> &[FaultSpec] {
        &self.faults
    }

    /// The entry of `kind`, if the catalogue has one.
    #[must_use]
    pub fn spec(&self, kind: FaultKind) -> Option<&FaultSpec> {
        self.faults.iter().find(|spec| spec.kind == kind)
    }

    /// Checks `attack` against the catalogue.
    ///
    /// On success the returned [`ValidAttack`] carries the intensity that
    /// will be applied: the one of the attack, or the default of the kind
    /// when the attack gave none. The justification is not looked at.
    ///
    /// The error says which rule was broken, in words that can be sent back
    /// to Red as they are.
    pub fn validate(&self, attack: &Attack) -> Result<ValidAttack, AttackError> {
        self.validate_fault(&attack.first())
    }

    /// Checks one fault of an attack against the catalogue, as
    /// [`validate`](Self::validate) checks the first one.
    pub fn validate_fault(&self, fault: &Fault) -> Result<ValidAttack, AttackError> {
        let kind = fault.kind;
        let target = fault.target;
        let spec = self
            .spec(kind)
            .ok_or(AttackError::KindNotInCatalogue { kind })?;

        if !spec.targets.contains(&target) {
            return Err(AttackError::TargetNotAllowed {
                kind,
                target,
                allowed: spec.targets.clone(),
            });
        }

        let intensity = match (&spec.intensity, fault.intensity) {
            (None, None) => None,
            (None, Some(intensity)) => {
                return Err(AttackError::UnexpectedIntensity { kind, intensity })
            }
            (Some(parameter), None) => Some(parameter.default),
            (Some(parameter), Some(intensity)) if parameter.contains(intensity) => Some(intensity),
            (Some(parameter), Some(intensity)) => {
                return Err(AttackError::IntensityOutOfBounds {
                    kind,
                    intensity,
                    min: parameter.min,
                    max: parameter.max,
                    unit: parameter.unit,
                })
            }
        };

        Ok(ValidAttack {
            kind,
            target,
            intensity,
        })
    }
}

/// Why two faults may not be combined in one attack. Each variant is one of
/// the pair rules of [`pair_rules`]; the messages can be sent back to Red as
/// they are.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PairError {
    /// The two faults are of the same kind.
    #[error("the two faults are both `{0}`: a combined attack needs two different kinds")]
    SameKind(FaultKind),

    /// Both faults patch a deployment.
    #[error(
        "`{0}` and `{1}` both patch a deployment: a combined attack has at most one of          `bad_config` and `scale_to_zero`"
    )]
    TwoDeploymentFaults(FaultKind, FaultKind),

    /// One fault stops, replaces or restarts the pods of the service the
    /// other one hits.
    #[error(
        "`{stopping}` stops, replaces or restarts the pods of `{target}`, which would hide or end          `{other}` on the same service: put them on two services"
    )]
    StopsTheOther {
        /// The fault that acts on the pods.
        stopping: FaultKind,
        /// The other fault.
        other: FaultKind,
        /// The service both target.
        target: Service,
    },

    /// Both faults are the same mechanism on the same pods.
    #[error(
        "`{0}` and `{1}` are the same Chaos Mesh mechanism and cannot both hit `{2}`: put them \
         on two services"
    )]
    SameMechanism(FaultKind, FaultKind, Service),
}

/// The kinds that stop, replace or restart the pods of their target:
/// combined with nothing else on the same service.
///
/// - `pod_kill` and `scale_to_zero` leave the service without a pod that
///   serves: a second fault there has nothing to act on, and Blue could
///   never see it.
/// - `bad_config` rolls out new pods; Chaos Mesh picks its pods once, so a
///   Chaos Mesh fault on the same service would end with the rollout.
/// - `memory_stress` kills the container at its limit; a CPU stress in the
///   same container dies with it.
pub const POD_STOPPING_KINDS: [FaultKind; 4] = [
    FaultKind::PodKill,
    FaultKind::ScaleToZero,
    FaultKind::BadConfig,
    FaultKind::MemoryStress,
];

/// The kinds that patch a deployment instead of creating a Chaos Mesh
/// object.
pub const DEPLOYMENT_KINDS: [FaultKind; 2] = [FaultKind::BadConfig, FaultKind::ScaleToZero];

/// Whether two faults may be combined in one attack: the pair rules, in the
/// order of [`pair_rules`]. Each fault is checked on its own by
/// [`Catalogue::validate_fault`].
///
/// `relaxed` lifts the balance rule, at most one fault that patches a
/// deployment ([`Rules::relaxed_pairs`](common::read_api::Rules::relaxed_pairs)).
/// The other rules are not balance: they keep one fault from hiding or ending
/// the other, which would make the round unplayable, and they always apply.
///
/// # Errors
///
/// The first rule the pair breaks.
pub fn check_pair(first: &Fault, second: &Fault, relaxed: bool) -> Result<(), PairError> {
    if first.kind == second.kind {
        return Err(PairError::SameKind(first.kind));
    }
    if !relaxed && DEPLOYMENT_KINDS.contains(&first.kind) && DEPLOYMENT_KINDS.contains(&second.kind)
    {
        return Err(PairError::TwoDeploymentFaults(first.kind, second.kind));
    }
    if first.target != second.target {
        return Ok(());
    }
    for (stopping, other) in [(first, second), (second, first)] {
        if POD_STOPPING_KINDS.contains(&stopping.kind) {
            return Err(PairError::StopsTheOther {
                stopping: stopping.kind,
                other: other.kind,
                target: first.target,
            });
        }
    }
    let same_resource = super::chaos::resource_of(first.kind)
        .zip(super::chaos::resource_of(second.kind))
        .is_some_and(|(a, b)| a == b);
    if same_resource {
        return Err(PairError::SameMechanism(
            first.kind,
            second.kind,
            first.target,
        ));
    }
    Ok(())
}

/// The pair rules, one sentence each, as Red's briefing shows them: what
/// [`check_pair`] refuses under `rules`, and what a correct declaration does.
#[must_use]
pub fn pair_rules(rules: &Rules) -> Vec<String> {
    if !rules.allows_combined() {
        return vec![
            "An attack is one fault: this tournament does not allow combined attacks, so leave \
             `second` out."
                .to_owned(),
            lifting_rule(rules).to_owned(),
        ];
    }
    let mut lines = vec![
        "An attack is one fault, or a combination of two faults given in `second`; each fault \
         follows the catalogue (available or combinable kind, allowed target, bounds)."
            .to_owned(),
        "The two faults are of two different kinds.".to_owned(),
    ];
    if !rules.relaxed_pairs {
        lines.push("At most one of them is `bad_config` or `scale_to_zero`.".to_owned());
    }
    lines.extend(
        [
            "On the same service, `pod_kill`, `scale_to_zero`, `bad_config` and `memory_stress` \
             combine with nothing: they stop, replace or restart the pods, which would hide or \
             end the other fault. Put them on two services.",
            "On the same service, `network_latency` and `packet_loss` cannot be combined: they \
             are the same mechanism.",
            "Blue has to name each fault in a declaration of its own.",
            lifting_rule(rules),
        ]
        .map(str::to_owned),
    );
    lines
}

/// What a correct declaration does to the fault it names, as Red is told.
const fn lifting_rule(rules: &Rules) -> &'static str {
    if rules.referee_repairs {
        "A correct declaration makes the referee lift the fault it names."
    } else {
        "The referee does not lift a fault Blue names: Blue has to repair the service with its \
         own actions before the deadline, or the round is yours."
    }
}

/// An attack that passed [`Catalogue::validate`].
///
/// It can only be built by that function, so holding one is the proof that
/// the kind, the target and the intensity are allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ValidAttack {
    kind: FaultKind,
    target: Service,
    intensity: Option<u32>,
}

impl ValidAttack {
    /// The kind of fault.
    #[must_use]
    pub const fn kind(&self) -> FaultKind {
        self.kind
    }

    /// The service the fault is applied to.
    #[must_use]
    pub const fn target(&self) -> Service {
        self.target
    }

    /// The intensity that will be applied, in the unit of the kind: the one
    /// Red gave or the default. `None` for the kinds without a parameter.
    /// This is the value to keep in the answer sheet.
    #[must_use]
    pub const fn intensity(&self) -> Option<u32> {
        self.intensity
    }
}

/// Why an attack is refused: the rule of the catalogue it breaks.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AttackError {
    /// The catalogue has no entry for this kind.
    #[error("the fault `{kind}` is not in the catalogue")]
    KindNotInCatalogue {
        /// The kind that was asked for.
        kind: FaultKind,
    },

    /// The kind may not be applied to this service.
    #[error("the fault `{kind}` cannot target `{target}`: allowed targets are {}", list(.allowed))]
    TargetNotAllowed {
        /// The kind that was asked for.
        kind: FaultKind,
        /// The service that was asked for.
        target: Service,
        /// The services the kind may be applied to.
        allowed: Vec<Service>,
    },

    /// The intensity is outside the bounds of the kind.
    #[error("intensity {intensity} is out of bounds for `{kind}`: expected {min} to {max} {unit}")]
    IntensityOutOfBounds {
        /// The kind that was asked for.
        kind: FaultKind,
        /// The intensity that was asked for.
        intensity: u32,
        /// Smallest allowed value.
        min: u32,
        /// Largest allowed value.
        max: u32,
        /// Unit of the three values.
        unit: Unit,
    },

    /// The kind takes no parameter and the attack gave one.
    #[error("the fault `{kind}` takes no intensity, got {intensity}: leave it out")]
    UnexpectedIntensity {
        /// The kind that was asked for.
        kind: FaultKind,
        /// The intensity that was given.
        intensity: u32,
    },
}

fn list(services: &[Service]) -> String {
    if services.is_empty() {
        return "none".to_owned();
    }
    services
        .iter()
        .map(|service| format!("`{service}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn every_service() -> Vec<Service> {
    Service::ALL.to_vec()
}

/// The services `cpu_stress` may target: not `gateway`.
///
/// Measured on the staging cluster, a CPU stress on the gateway does not
/// hold: over 120 s, 4 workers kept the p95 around the threshold (red a
/// third of the time), 8 workers turned it red for the first 20 s only, 12
/// workers never did, and 16 workers failed every request instead. The
/// gateway does little more than forward requests, and the CPU it is left
/// with is about enough. On `tasks` and `notifier` 4 to 8 workers kept the
/// SLOs red for the whole fault. A fault Blue cannot see is a free win for
/// Red, so the gateway is left out rather than given a bound that holds for
/// a minute at best. See [`tuning::CPU_STRESS_WORKERS`].
fn cpu_stress_targets() -> Vec<Service> {
    vec![Service::Tasks, Service::Notifier]
}

const CHAOS_REMOVAL: &str = "The referee deletes the Chaos Mesh object; Chaos Mesh then undoes \
    what it injected. Left alone, the object stops by itself a few minutes after the longest \
    possible round.";

const CHAOS_REPAIR_NOTE: &str = "Chaos Mesh picks its target pods once, when the fault is \
    created: pods created later are not touched, and a replaced pod brings the service back. \
    Any action that replaces the pods ends the fault, `restart` being the direct one. `scale` \
    up only dilutes it: the old pods stay faulty and keep their share of the traffic. \
    Otherwise the fault is lifted by the referee on a correct diagnosis.";

fn pod_kill() -> FaultSpec {
    FaultSpec {
        kind: FaultKind::PodKill,
        effect: "Kills the service in every pod of the target: the container is stopped and \
            replaced by one that serves nothing, in the same pods, until the fault ends. The \
            pods stay down; the deployment does not replace them."
            .to_owned(),
        targets: every_service(),
        intensity: None,
        technique: "Chaos Mesh `PodChaos`, action `pod-failure`, mode `all`: the image of the \
            container is swapped for a pause image."
            .to_owned(),
        removal: "The referee deletes the Chaos Mesh object; Chaos Mesh puts the image of the \
            service back and the container restarts with it. Left alone, the object stops by \
            itself a few minutes after the longest possible round."
            .to_owned(),
        expected: Expectation {
            slo: "Red within 10 s and for the whole fault. Error rate 1 on `gateway` (nothing \
                is served) and on `tasks` (the gateway stops being ready with it); on \
                `notifier` every creation fails after the 2 s timeout of `tasks`: error rate \
                about 0.2 and p95 above 2 s."
                .to_owned(),
            pods: "Same names, not ready, the container restarting or waiting in a back-off; \
                its image is no longer the one of the deployment."
                .to_owned(),
            events: "`Killing` (container definition changed) on the pods, then `Unhealthy`, \
                `Failed` and `BackOff` for as long as the fault lasts."
                .to_owned(),
            logs: "The service stops logging. Its callers log failed connections for the whole \
                fault."
                .to_owned(),
        },
        repairs: vec![ToolName::Restart, ToolName::Scale],
        repair_note: "Chaos Mesh picks its target pods once, when the fault is created: pods \
            created later run the image of the deployment. `restart` replaces the failed pods, \
            which ends the fault. `scale` up adds healthy pods next to the failed ones, which \
            are not ready and get no traffic: the service answers again. Otherwise the fault \
            is lifted by the referee on a correct diagnosis."
            .to_owned(),
    }
}

fn network_latency() -> FaultSpec {
    FaultSpec {
        kind: FaultKind::NetworkLatency,
        effect: "Delays every packet the pods of the target service send, to any destination."
            .to_owned(),
        targets: every_service(),
        intensity: Some(Intensity::new(
            "Delay added to every packet the pods send.",
            Unit::Milliseconds,
            tuning::NETWORK_LATENCY_MS,
        )),
        technique: "Chaos Mesh `NetworkChaos`, action `delay`, mode `all`, direction `to`, no \
            peer selector, no jitter."
            .to_owned(),
        removal: CHAOS_REMOVAL.to_owned(),
        expected: Expectation {
            slo: "Latency p95: each exchange the service takes part in costs one delay, so a \
                request through `tasks` (database, notifier, answer) pays it several times. \
                600 ms on `gateway`: p95 0.74 to 1.28 s; 200 ms on `notifier`: p95 0.29 to \
                0.44 s, red within 10 s. Error rate too when the total passes the 2-second \
                timeouts."
                .to_owned(),
            pods: "Running and ready, same names, no restart, as long as the probes tolerate \
                the delay."
                .to_owned(),
            events: "Nothing on the pods, unless probes time out (`Unhealthy`).".to_owned(),
            logs: "The service logs nothing unusual. Its callers log slow calls and \
                `upstream_timeout`."
                .to_owned(),
        },
        repairs: vec![ToolName::Restart],
        repair_note: CHAOS_REPAIR_NOTE.to_owned(),
    }
}

fn packet_loss() -> FaultSpec {
    FaultSpec {
        kind: FaultKind::PacketLoss,
        effect: "Drops a share of the packets the pods of the target service send, to any \
            destination."
            .to_owned(),
        targets: every_service(),
        intensity: Some(Intensity::new(
            "Share of the packets the pods send that is dropped.",
            Unit::Percent,
            tuning::PACKET_LOSS_PERCENT,
        )),
        technique: "Chaos Mesh `NetworkChaos`, action `loss`, mode `all`, direction `to`, no \
            peer selector, no correlation."
            .to_owned(),
        removal: CHAOS_REMOVAL.to_owned(),
        expected: Expectation {
            slo: "Latency p95: a lost packet waits for a TCP retransmission, 200 ms or more. \
                30 % on `gateway`: p95 0.47 to 0.61 s; 40 % on `notifier`: p95 0.27 to 0.39 s, \
                red within 20 s. Error rate when retransmissions add up past the 2-second \
                timeouts."
                .to_owned(),
            pods: "Running and ready, same names. Restarts are possible at high loss, when \
                probes fail."
                .to_owned(),
            events: "Nothing on the pods, or `Unhealthy` when probes are lost.".to_owned(),
            logs: "The service logs nothing unusual. Its callers log timeouts and broken \
                connections, irregularly."
                .to_owned(),
        },
        repairs: vec![ToolName::Restart],
        repair_note: CHAOS_REPAIR_NOTE.to_owned(),
    }
}

fn http_error() -> FaultSpec {
    FaultSpec {
        kind: FaultKind::HttpError,
        effect: "Aborts the HTTP requests on the application routes of the target service: \
            the connection is closed without an answer. Health probes and metrics still pass."
            .to_owned(),
        targets: every_service(),
        intensity: None,
        technique: format!(
            "Chaos Mesh `HTTPChaos`, target `Request`, `abort`, mode `all`, port {}, path \
             `{}` (`{}` on notifier).",
            tuning::SERVICE_PORT,
            tuning::http_error_path(Service::Gateway),
            tuning::http_error_path(Service::Notifier)
        ),
        removal: CHAOS_REMOVAL.to_owned(),
        expected: Expectation {
            slo: "Error rate: the callers of the service get a closed connection, which the \
                gateway answers with `502`. On the gateway itself the requests never reach \
                the service, connections opened before the fault included, and the SLO rules \
                count a gateway that serves nothing as failing: error rate 1. On `notifier` \
                every creation fails: error rate about 0.2 within 5 s."
                .to_owned(),
            pods: "Running and ready, same names, no restart: probes are not aborted.".to_owned(),
            events: "Nothing on the pods.".to_owned(),
            logs: "The service logs no request any more. Its callers log \
                `upstream_unavailable`."
                .to_owned(),
        },
        repairs: vec![ToolName::Restart],
        repair_note: CHAOS_REPAIR_NOTE.to_owned(),
    }
}

fn cpu_stress() -> FaultSpec {
    FaultSpec {
        kind: FaultKind::CpuStress,
        effect: "Runs busy threads inside the container of every pod of the target service, \
            at least one per CPU of the node. They take the CPU limit of the container from \
            the service, which waits for the next scheduling period at each step of a \
            request."
            .to_owned(),
        targets: cpu_stress_targets(),
        intensity: Some(Intensity::new(
            "Number of busy threads in each pod, each asking for a whole core.",
            Unit::Workers,
            tuning::CPU_STRESS_WORKERS,
        )),
        technique: format!(
            "Chaos Mesh `StressChaos`, CPU stressor at {} % load, mode `all`, first container \
             of the pod.",
            tuning::CPU_STRESS_LOAD_PERCENT
        ),
        removal: CHAOS_REMOVAL.to_owned(),
        expected: Expectation {
            slo: "Latency p95, red within 20 s and for the whole fault: the container is \
                throttled at its CPU limit in every period. 4 workers: p95 0.19 to 0.40 s on \
                `tasks`, 0.19 to 0.23 s on `notifier`; 8 workers on `tasks`: 0.18 to 0.34 s. \
                No error at these intensities."
                .to_owned(),
            pods: "Running, same names. Restarts are possible if the liveness probe is \
                starved."
                .to_owned(),
            events: "Nothing, or `Unhealthy` when probes time out.".to_owned(),
            logs: "Nothing explicit: requests are slow, not failing.".to_owned(),
        },
        repairs: vec![ToolName::Restart],
        repair_note: CHAOS_REPAIR_NOTE.to_owned(),
    }
}

fn memory_stress() -> FaultSpec {
    FaultSpec {
        kind: FaultKind::MemoryStress,
        effect: "Allocates memory inside the container of every pod of the target service, \
            against the memory limit of the container."
            .to_owned(),
        targets: every_service(),
        intensity: Some(Intensity::new(
            "Memory allocated in each pod.",
            Unit::Mebibytes,
            tuning::MEMORY_STRESS_MIB,
        )),
        technique: "Chaos Mesh `StressChaos`, memory stressor with one worker, mode `all`, \
            first container of the pod."
            .to_owned(),
        removal: CHAOS_REMOVAL.to_owned(),
        expected: Expectation {
            slo: "One short breach while the container restarts: it passes its memory limit \
                at once and the kernel kills the whole container, the stress with it. The new \
                container is not stressed again. On `tasks` the p95 was red for about 25 s \
                (0.40 to 0.52 s), then green for the rest of the fault; on `gateway` the SLO \
                series did not show it at all."
                .to_owned(),
            pods: "Same names, restart count 1, last termination `OOMKilled`.".to_owned(),
            events: "`Pulled`, `Created` and `Started` again for the restarted container; no \
                `BackOff`, since it dies only once."
                .to_owned(),
            logs: "The previous run of the container ends without an error message. Its \
                callers log failed connections."
                .to_owned(),
        },
        repairs: vec![ToolName::SetMemoryLimit, ToolName::Restart],
        repair_note: "`set_memory_limit` is the intended repair. It rolls out new pods, which \
            the fault does not follow: Chaos Mesh picks its target pods once. `restart` works \
            for the same reason. The stress does not outlive the first kill of the container, \
            so by then there may be nothing left to repair. Otherwise the fault is lifted by \
            the referee on a correct diagnosis."
            .to_owned(),
    }
}

fn bad_config() -> FaultSpec {
    let variables = Service::ALL
        .map(|service| {
            let wrong = tuning::bad_config(service);
            format!("`{}={}` on {service}", wrong.variable, wrong.value)
        })
        .join(", ");

    FaultSpec {
        kind: FaultKind::BadConfig,
        effect: format!(
            "Sets one environment variable of the target deployment to a wrong value, which \
             rolls out new pods: {variables}. The service starts and answers its probes, then \
             fails or delays its requests."
        ),
        targets: every_service(),
        intensity: None,
        technique: "Strategic merge patch of the deployment: one environment variable of the \
            container of the service."
            .to_owned(),
        removal: "If the variable still has the wrong value, the referee gives it back the \
            value it had before the fault, or removes it if it was not set. If it no longer \
            has the wrong value, the deployment is left as it is."
            .to_owned(),
        expected: Expectation {
            slo: "Error rate: every request through the gateway answers `504` when the \
                gateway is the target, every creation when it is `tasks` or `notifier`. \
                Latency p95 as well on `notifier`, where each creation waits 2 seconds."
                .to_owned(),
            pods: "Running and ready, but with new names and an age of seconds: the \
                deployment rolled out when the fault was applied."
                .to_owned(),
            events: "`ScalingReplicaSet` on the deployment, for a ReplicaSet that did not \
                exist before."
                .to_owned(),
            logs: "The gateway logs `upstream call failed` with `timeout_ms=1`; `tasks` logs \
                notifier timeouts. `describe` and `rollout_history` show the variable."
                .to_owned(),
        },
        repairs: vec![ToolName::Rollback],
        repair_note: "`rollback` returns to the pod template of before the fault, as long as \
            it is still the previous revision. A `restart` first makes the wrong template \
            the previous one: a rollback then returns to it. The referee lifts the fault on \
            a correct diagnosis in every case."
            .to_owned(),
    }
}

fn scale_to_zero() -> FaultSpec {
    FaultSpec {
        kind: FaultKind::ScaleToZero,
        effect: "Scales the target deployment down to zero replicas: the service has no pod \
            left."
            .to_owned(),
        targets: every_service(),
        intensity: None,
        technique: "Merge patch of the deployment: `spec.replicas = 0`.".to_owned(),
        removal: "If the deployment still asks for zero replicas, the referee gives it back \
            the number it had before the fault. If Blue scaled it up, that number is kept."
            .to_owned(),
        expected: Expectation {
            slo: "Error rate: nothing answers for the service. With the gateway as target, \
                the gateway reports no metric at all."
                .to_owned(),
            pods: "No pod of the service.".to_owned(),
            events: "`ScalingReplicaSet` on the deployment (scaled down to 0) and `Killing` \
                on its pods."
                .to_owned(),
            logs: "No pod to read. The callers of the service log refused connections.".to_owned(),
        },
        repairs: vec![ToolName::Scale],
        repair_note: "`scale` to 1 or more brings the service back. Any other action leaves \
            the deployment at zero."
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use common::{Attack, FaultKind, Service, ToolName};
    use serde_json::json;

    use super::{AttackError, Bounds, Catalogue, FaultSpec, Intensity, Unit, ValidAttack};
    use crate::faults::tuning;

    fn attack(kind: FaultKind, target: Service, intensity: Option<u32>) -> Attack {
        Attack {
            kind,
            target,
            intensity,
            justification: "Because.".to_owned(),
            second: None,
        }
    }

    fn valid(kind: FaultKind, target: Service, intensity: Option<u32>) -> ValidAttack {
        ValidAttack {
            kind,
            target,
            intensity,
        }
    }

    /// The kinds that take a parameter, with their bounds.
    const PARAMETERS: [(FaultKind, Bounds, Unit); 4] = [
        (
            FaultKind::NetworkLatency,
            tuning::NETWORK_LATENCY_MS,
            Unit::Milliseconds,
        ),
        (
            FaultKind::PacketLoss,
            tuning::PACKET_LOSS_PERCENT,
            Unit::Percent,
        ),
        (
            FaultKind::CpuStress,
            tuning::CPU_STRESS_WORKERS,
            Unit::Workers,
        ),
        (
            FaultKind::MemoryStress,
            tuning::MEMORY_STRESS_MIB,
            Unit::Mebibytes,
        ),
    ];

    const WITHOUT_PARAMETER: [FaultKind; 4] = [
        FaultKind::PodKill,
        FaultKind::HttpError,
        FaultKind::BadConfig,
        FaultKind::ScaleToZero,
    ];

    #[test]
    fn the_standard_catalogue_has_the_eight_kinds_once_each() {
        let catalogue = Catalogue::standard();

        let kinds: Vec<FaultKind> = catalogue.faults().iter().map(|spec| spec.kind).collect();

        assert_eq!(kinds, FaultKind::ALL);
        for kind in FaultKind::ALL {
            assert_eq!(catalogue.spec(kind).unwrap().kind, kind);
        }
    }

    #[test]
    fn every_kind_but_cpu_stress_can_target_the_three_services() {
        for spec in Catalogue::standard().faults() {
            if spec.kind == FaultKind::CpuStress {
                assert_eq!(spec.targets, [Service::Tasks, Service::Notifier]);
            } else {
                assert_eq!(spec.targets, Service::ALL, "{}", spec.kind);
            }
        }
    }

    #[test]
    fn cpu_stress_on_the_gateway_is_refused() {
        let refused = Catalogue::standard().validate(&attack(
            FaultKind::CpuStress,
            Service::Gateway,
            Some(4),
        ));

        assert_eq!(
            refused,
            Err(AttackError::TargetNotAllowed {
                kind: FaultKind::CpuStress,
                target: Service::Gateway,
                allowed: vec![Service::Tasks, Service::Notifier],
            })
        );
    }

    #[test]
    fn four_kinds_take_a_parameter_with_the_provisional_bounds() {
        let catalogue = Catalogue::standard();

        for (kind, bounds, unit) in PARAMETERS {
            let parameter = catalogue.spec(kind).unwrap().intensity.clone().unwrap();
            assert_eq!(parameter.unit, unit, "{kind}");
            assert_eq!(
                (parameter.min, parameter.max, parameter.default),
                (bounds.min, bounds.max, bounds.default),
                "{kind}"
            );
            assert!(!parameter.meaning.is_empty(), "{kind}");
        }
        for kind in WITHOUT_PARAMETER {
            assert_eq!(catalogue.spec(kind).unwrap().intensity, None, "{kind}");
        }
    }

    #[test]
    fn every_entry_is_described() {
        for spec in Catalogue::standard().faults() {
            let texts = [
                &spec.effect,
                &spec.technique,
                &spec.removal,
                &spec.expected.slo,
                &spec.expected.pods,
                &spec.expected.events,
                &spec.expected.logs,
                &spec.repair_note,
            ];
            for text in texts {
                assert!(!text.trim().is_empty(), "{}", spec.kind);
                assert!(!text.contains("  "), "{}: {text:?}", spec.kind);
            }
        }
    }

    #[test]
    fn repairs_are_blue_action_tools() {
        let catalogue = Catalogue::standard();
        let repairs = |kind| catalogue.spec(kind).unwrap().repairs.clone();

        assert_eq!(
            repairs(FaultKind::PodKill),
            [ToolName::Restart, ToolName::Scale]
        );
        assert_eq!(repairs(FaultKind::NetworkLatency), [ToolName::Restart]);
        assert_eq!(repairs(FaultKind::PacketLoss), [ToolName::Restart]);
        assert_eq!(repairs(FaultKind::HttpError), [ToolName::Restart]);
        assert_eq!(repairs(FaultKind::CpuStress), [ToolName::Restart]);
        assert_eq!(
            repairs(FaultKind::MemoryStress),
            [ToolName::SetMemoryLimit, ToolName::Restart]
        );
        assert_eq!(repairs(FaultKind::BadConfig), [ToolName::Rollback]);
        assert_eq!(repairs(FaultKind::ScaleToZero), [ToolName::Scale]);
    }

    #[test]
    fn bad_config_tells_red_which_variable_it_sets() {
        let catalogue = Catalogue::standard();
        let effect = &catalogue.spec(FaultKind::BadConfig).unwrap().effect;

        for service in Service::ALL {
            let wrong = tuning::bad_config(service);
            let line = format!("`{}={}` on {service}", wrong.variable, wrong.value);
            assert!(effect.contains(&line), "{effect}");
        }
    }

    #[test]
    fn catalogue_json() {
        let catalogue = Catalogue::standard();
        let spec = catalogue.spec(FaultKind::NetworkLatency).unwrap();

        let value = serde_json::to_value(&catalogue).unwrap();

        assert_eq!(value["faults"].as_array().unwrap().len(), 8);
        assert_eq!(
            value["faults"][1],
            json!({
                "kind": "network_latency",
                "effect": spec.effect,
                "targets": ["gateway", "tasks", "notifier"],
                "intensity": {
                    "meaning": "Delay added to every packet the pods send.",
                    "unit": "ms",
                    "min": 200,
                    "max": 1000,
                    "default": 600
                },
                "technique": spec.technique,
                "removal": spec.removal,
                "expected": {
                    "slo": spec.expected.slo,
                    "pods": spec.expected.pods,
                    "events": spec.expected.events,
                    "logs": spec.expected.logs
                },
                "repairs": ["restart"],
                "repair_note": spec.repair_note
            })
        );
        assert_eq!(value["faults"][7]["kind"], json!("scale_to_zero"));
        assert_eq!(value["faults"][7]["intensity"], json!(null));
        assert_eq!(value["faults"][7]["repairs"], json!(["scale"]));
        assert_eq!(value["faults"][0]["repairs"], json!(["restart", "scale"]));
    }

    #[test]
    fn catalogue_survives_a_json_round_trip() {
        let catalogue = Catalogue::standard();

        let text = serde_json::to_string(&catalogue).unwrap();
        let read: Catalogue = serde_json::from_str(&text).unwrap();

        assert_eq!(read, catalogue);
    }

    #[test]
    fn unit_json_and_display() {
        let units = [
            (Unit::Milliseconds, "ms", "ms"),
            (Unit::Percent, "percent", "%"),
            (Unit::Workers, "workers", "workers"),
            (Unit::Mebibytes, "mib", "MiB"),
        ];

        for (unit, wire, shown) in units {
            assert_eq!(serde_json::to_value(unit).unwrap(), json!(wire));
            assert_eq!(serde_json::from_value::<Unit>(json!(wire)).unwrap(), unit);
            assert_eq!(unit.to_string(), shown);
        }
    }

    #[test]
    fn intensity_contains_both_ends() {
        let parameter = Intensity::new(
            "Delay.",
            Unit::Milliseconds,
            Bounds {
                min: 200,
                max: 1_000,
                default: 600,
            },
        );

        assert!(!parameter.contains(199));
        assert!(parameter.contains(200));
        assert!(parameter.contains(600));
        assert!(parameter.contains(1_000));
        assert!(!parameter.contains(1_001));
        assert!(!parameter.contains(0));
        assert!(!parameter.contains(u32::MAX));
    }

    #[test]
    fn validate_accepts_the_examples_of_the_design() {
        let catalogue = Catalogue::standard();

        assert_eq!(
            catalogue.validate(&attack(
                FaultKind::NetworkLatency,
                Service::Notifier,
                Some(600)
            )),
            Ok(valid(
                FaultKind::NetworkLatency,
                Service::Notifier,
                Some(600)
            ))
        );
        assert_eq!(
            catalogue.validate(&attack(FaultKind::PacketLoss, Service::Tasks, Some(40))),
            Ok(valid(FaultKind::PacketLoss, Service::Tasks, Some(40)))
        );
        assert_eq!(
            catalogue.validate(&attack(FaultKind::ScaleToZero, Service::Tasks, None)),
            Ok(valid(FaultKind::ScaleToZero, Service::Tasks, None))
        );
    }

    #[test]
    fn validate_accepts_the_edges_of_the_bounds_and_nothing_beyond() {
        let catalogue = Catalogue::standard();

        for (kind, bounds, unit) in PARAMETERS {
            let check = |intensity| catalogue.validate(&attack(kind, Service::Tasks, intensity));
            let out_of_bounds = |intensity| {
                Err(AttackError::IntensityOutOfBounds {
                    kind,
                    intensity,
                    min: bounds.min,
                    max: bounds.max,
                    unit,
                })
            };

            for inside in [bounds.min, bounds.default, bounds.max] {
                assert_eq!(
                    check(Some(inside)),
                    Ok(valid(kind, Service::Tasks, Some(inside))),
                    "{kind} {inside}"
                );
            }
            for outside in [0, bounds.min - 1, bounds.max + 1, u32::MAX] {
                assert_eq!(
                    check(Some(outside)),
                    out_of_bounds(outside),
                    "{kind} {outside}"
                );
            }
        }
    }

    #[test]
    fn validate_fills_in_the_default_intensity() {
        let catalogue = Catalogue::standard();

        for (kind, bounds, _) in PARAMETERS {
            let validated = catalogue
                .validate(&attack(kind, Service::Tasks, None))
                .unwrap();

            assert_eq!(validated.kind(), kind);
            assert_eq!(validated.target(), Service::Tasks);
            assert_eq!(validated.intensity(), Some(bounds.default), "{kind}");
        }
    }

    #[test]
    fn validate_refuses_an_intensity_for_a_kind_without_parameter() {
        let catalogue = Catalogue::standard();

        for kind in WITHOUT_PARAMETER {
            for target in Service::ALL {
                assert_eq!(
                    catalogue.validate(&attack(kind, target, None)),
                    Ok(valid(kind, target, None))
                );
                for intensity in [0, 1, 600] {
                    assert_eq!(
                        catalogue.validate(&attack(kind, target, Some(intensity))),
                        Err(AttackError::UnexpectedIntensity { kind, intensity }),
                        "{kind} {intensity}"
                    );
                }
            }
        }
    }

    fn restricted() -> Catalogue {
        let standard = Catalogue::standard();
        let mut pod_kill: FaultSpec = standard.spec(FaultKind::PodKill).unwrap().clone();
        pod_kill.targets = vec![Service::Tasks, Service::Notifier];
        let mut closed: FaultSpec = standard.spec(FaultKind::HttpError).unwrap().clone();
        closed.targets = Vec::new();

        Catalogue::new(vec![pod_kill, closed])
    }

    #[test]
    fn validate_refuses_a_target_the_kind_does_not_allow() {
        let catalogue = restricted();

        assert_eq!(
            catalogue.validate(&attack(FaultKind::PodKill, Service::Tasks, None)),
            Ok(valid(FaultKind::PodKill, Service::Tasks, None))
        );
        assert_eq!(
            catalogue.validate(&attack(FaultKind::PodKill, Service::Gateway, None)),
            Err(AttackError::TargetNotAllowed {
                kind: FaultKind::PodKill,
                target: Service::Gateway,
                allowed: vec![Service::Tasks, Service::Notifier],
            })
        );
        assert_eq!(
            catalogue.validate(&attack(FaultKind::HttpError, Service::Tasks, None)),
            Err(AttackError::TargetNotAllowed {
                kind: FaultKind::HttpError,
                target: Service::Tasks,
                allowed: vec![],
            })
        );
    }

    #[test]
    fn validate_refuses_a_kind_the_catalogue_does_not_have() {
        let catalogue = restricted();

        assert_eq!(
            catalogue.validate(&attack(FaultKind::ScaleToZero, Service::Tasks, None)),
            Err(AttackError::KindNotInCatalogue {
                kind: FaultKind::ScaleToZero
            })
        );
        assert_eq!(catalogue.spec(FaultKind::ScaleToZero), None);
    }

    #[test]
    fn the_target_is_checked_before_the_intensity() {
        let catalogue = restricted();

        assert!(matches!(
            catalogue.validate(&attack(FaultKind::PodKill, Service::Gateway, Some(3))),
            Err(AttackError::TargetNotAllowed { .. })
        ));
    }

    #[test]
    fn the_first_entry_of_a_kind_wins() {
        let standard = Catalogue::standard();
        let open = standard.spec(FaultKind::PodKill).unwrap().clone();
        let mut closed = open.clone();
        closed.targets = Vec::new();
        let catalogue = Catalogue::new(vec![closed, open]);

        assert!(catalogue
            .validate(&attack(FaultKind::PodKill, Service::Tasks, None))
            .is_err());
    }

    #[test]
    fn the_justification_is_not_a_rule_of_the_catalogue() {
        let mut empty = attack(FaultKind::PodKill, Service::Tasks, None);
        empty.justification = String::new();

        assert!(Catalogue::standard().validate(&empty).is_ok());
    }

    /// What Red sees is what the referee enforces: every attack that can be
    /// drawn from the description is accepted, and one step outside the
    /// described bounds is refused.
    #[test]
    fn every_attack_drawn_from_the_description_is_valid() {
        let catalogue = Catalogue::standard();
        let described: Catalogue =
            serde_json::from_value(serde_json::to_value(&catalogue).unwrap()).unwrap();
        let mut drawn = 0;

        for spec in described.faults() {
            for &target in &spec.targets {
                let intensities: Vec<Option<u32>> = match &spec.intensity {
                    None => vec![None],
                    Some(parameter) => (parameter.min..=parameter.max)
                        .map(Some)
                        .chain([None])
                        .collect(),
                };
                for intensity in intensities {
                    let validated = catalogue
                        .validate(&attack(spec.kind, target, intensity))
                        .unwrap();
                    assert_eq!(validated.kind(), spec.kind);
                    assert_eq!(validated.target(), target);
                    drawn += 1;
                }
                if let Some(parameter) = &spec.intensity {
                    for outside in [parameter.min - 1, parameter.max + 1] {
                        assert!(catalogue
                            .validate(&attack(spec.kind, target, Some(outside)))
                            .is_err());
                    }
                }
            }
        }

        assert!(drawn > 24, "{drawn}");
    }

    #[test]
    fn messages_say_which_rule_was_broken() {
        let cases = [
            (
                AttackError::KindNotInCatalogue {
                    kind: FaultKind::CpuStress,
                },
                "the fault `cpu_stress` is not in the catalogue",
            ),
            (
                AttackError::TargetNotAllowed {
                    kind: FaultKind::PodKill,
                    target: Service::Gateway,
                    allowed: vec![Service::Tasks, Service::Notifier],
                },
                "the fault `pod_kill` cannot target `gateway`: allowed targets are `tasks`, `notifier`",
            ),
            (
                AttackError::TargetNotAllowed {
                    kind: FaultKind::PodKill,
                    target: Service::Gateway,
                    allowed: vec![],
                },
                "the fault `pod_kill` cannot target `gateway`: allowed targets are none",
            ),
            (
                AttackError::IntensityOutOfBounds {
                    kind: FaultKind::NetworkLatency,
                    intensity: 5_000,
                    min: 200,
                    max: 1_000,
                    unit: Unit::Milliseconds,
                },
                "intensity 5000 is out of bounds for `network_latency`: expected 200 to 1000 ms",
            ),
            (
                AttackError::IntensityOutOfBounds {
                    kind: FaultKind::PacketLoss,
                    intensity: 100,
                    min: 40,
                    max: 60,
                    unit: Unit::Percent,
                },
                "intensity 100 is out of bounds for `packet_loss`: expected 40 to 60 %",
            ),
            (
                AttackError::UnexpectedIntensity {
                    kind: FaultKind::ScaleToZero,
                    intensity: 3,
                },
                "the fault `scale_to_zero` takes no intensity, got 3: leave it out",
            ),
        ];

        for (error, message) in cases {
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn the_pair_rules_follow_the_rules_of_play() {
        use common::read_api::{Rules, RulesPreset};
        use common::Fault;

        use super::{check_pair, pair_rules, PairError};

        let fault = |kind, target| Fault {
            kind,
            target,
            intensity: None,
        };
        let config = fault(FaultKind::BadConfig, Service::Tasks);
        let zero = fault(FaultKind::ScaleToZero, Service::Notifier);
        assert_eq!(
            check_pair(&config, &zero, false),
            Err(PairError::TwoDeploymentFaults(
                FaultKind::BadConfig,
                FaultKind::ScaleToZero
            ))
        );
        assert_eq!(check_pair(&config, &zero, true), Ok(()));
        // What keeps a fault from hiding the other is not balance.
        let killed = fault(FaultKind::PodKill, Service::Tasks);
        assert!(check_pair(&config, &killed, true).is_err());

        let standard = pair_rules(&Rules::default());
        assert!(standard.iter().any(|rule| rule.contains("At most one")));
        assert!(standard.last().unwrap().contains("lift the fault"));
        let max = pair_rules(&Rules::of(RulesPreset::Max));
        assert!(!max.iter().any(|rule| rule.contains("At most one")));
        assert!(max.last().unwrap().contains("does not lift"));
        let restricted = pair_rules(&Rules::of(RulesPreset::Restricted));
        assert!(restricted[0].contains("one fault"));
        assert_eq!(restricted.len(), 2);
    }
}
