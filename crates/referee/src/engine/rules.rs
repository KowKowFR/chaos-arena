//! The rules the engine applies, as pure functions.
//!
//! Nothing here reads a clock, the cluster or the database: the engine
//! gathers the facts, these functions decide, and the engine carries the
//! decision out. Each is tested on its own below.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use common::agent_api::{
    AttackRefusalReason, Budget, CatalogueEntry, Cursor, IntensityBounds, Quota,
};
use common::read_api::TournamentConfig;
use common::{Attack, Diagnosis, DiagnosisOutcome, FaultKind, GradedDiagnosis, Round, Side};
use common::{Service, SloSample, ToolCall, ToolResult};
use serde::Serialize;

use super::settings::{Settings, DIAGNOSIS_ATTEMPTS};
use crate::cluster::{Pod, PodPhase};
use crate::db::tool_calls::Used;
use crate::faults::{AttackError, Catalogue, Unit, ValidAttack};
use crate::tools::ToolOutput;

/// The name of the deployment of the load generator in `arena`. Its pods are
/// named `k6-<hash>-<hash>`.
pub const LOAD_GENERATOR: &str = "k6";

/// The cursor of a round: `"<round id>:<phase>"`, or `"idle"` before the
/// first round. It changes exactly when the round or its phase changes, and
/// is derived from them, so it survives a restart of the referee.
#[must_use]
pub fn cursor(round: Option<&Round>) -> Cursor {
    Cursor(match round {
        Some(round) => format!("{}:{}", round.id, round.phase),
        None => "idle".to_owned(),
    })
}

/// What identifies an agent's request for its idempotency key: the method,
/// the path and the body as the referee read it.
///
/// Two requests with the same fingerprint are the same request. Fields the
/// body type ignores are not part of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Fingerprint(String);

impl Fingerprint {
    /// The fingerprint of `POST {path}` with `body`.
    #[must_use]
    pub fn post(path: &str, body: &impl Serialize) -> Self {
        let body = serde_json::to_string(body).unwrap_or_default();
        Self(format!("POST {path} {body}"))
    }

    /// The fingerprint as stored.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The rules of an attack in one round of a tournament: the catalogue, the
/// kinds the tournament allows, and the kind of the previous round.
#[derive(Debug, Clone, Copy)]
pub struct AttackRules<'a> {
    /// The fault catalogue.
    pub catalogue: &'a Catalogue,
    /// The kinds the configuration of the tournament allows.
    pub allowed: &'a BTreeSet<FaultKind>,
    /// The kind of the attack of the previous round, if it had one.
    pub previous: Option<FaultKind>,
    /// The one kind the round allows, when the tournament alternates roles
    /// ([`TournamentConfig::pair_fault`](common::read_api::TournamentConfig::pair_fault)):
    /// both rounds of a pair get the same kind, and "not twice in a row"
    /// does not apply.
    pub imposed: Option<FaultKind>,
}

/// Why an attack was refused, with the message for Red.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttackRefusal {
    /// The rule that refused it.
    pub reason: AttackRefusalReason,
    /// The explanation, for people and for Red's model.
    pub message: String,
}

impl AttackRules<'_> {
    /// Why `kind` may not be chosen in this round, or `None` when it may.
    ///
    /// "Same kind not twice in a row" (M3-06) applies when it leaves a
    /// choice: a tournament that allows a single kind plays it every round.
    /// The configuration accepts a single kind and the roadmap forbids the
    /// repeat; refusing every attack from the second round on would hand
    /// every round to Blue, so the referee relaxes the rule there.
    fn unavailable(&self, kind: FaultKind) -> Option<String> {
        if self.catalogue.spec(kind).is_none() {
            return Some(format!("`{kind}` is not in the fault catalogue"));
        }
        if !self.allowed.contains(&kind) {
            return Some(format!("`{kind}` is switched off for this tournament"));
        }
        if let Some(imposed) = self.imposed {
            if kind != imposed {
                return Some(format!(
                    "`{kind}` is not the fault of this round: the two models swap sides every \
                     round, and both rounds of a pair are played with `{imposed}`"
                ));
            }
            return None;
        }
        if self.previous == Some(kind) && self.allowed.len() > 1 {
            return Some(format!(
                "`{kind}` was the fault of the previous round: the same kind cannot be played \
                 twice in a row"
            ));
        }
        None
    }

    /// The catalogue as Red's briefing shows it: one entry per kind of the
    /// catalogue, in its order, with `available` set by
    /// [`unavailable`](Self::unavailable).
    #[must_use]
    pub fn entries(&self) -> Vec<CatalogueEntry> {
        self.catalogue
            .faults()
            .iter()
            .map(|spec| CatalogueEntry {
                kind: spec.kind,
                targets: spec.targets.clone(),
                intensity: spec.intensity.as_ref().map(|intensity| IntensityBounds {
                    unit: unit_name(intensity.unit).to_owned(),
                    min: intensity.min,
                    max: intensity.max,
                }),
                available: self.unavailable(spec.kind).is_none(),
                combinable: false,
            })
            .collect()
    }

    /// Judges an attack, with the checks of the contract in their order: the
    /// kind is available, the target allowed, the intensity given exactly
    /// when the kind takes one, and within its bounds. The first that fails
    /// is the reason.
    ///
    /// An attack without intensity for a kind that takes one is refused
    /// (`invalid_intensity`), as the contract says: the default intensity of
    /// the catalogue is not applied to Red's attacks.
    ///
    /// # Errors
    ///
    /// The refusal, with a message for Red's model.
    pub fn judge(&self, attack: &Attack) -> Result<ValidAttack, AttackRefusal> {
        let refuse = |reason, message: String| Err(AttackRefusal { reason, message });
        let kind = attack.kind;

        if let Some(message) = self.unavailable(kind) {
            return refuse(AttackRefusalReason::KindUnavailable, message);
        }
        let Some(spec) = self.catalogue.spec(kind) else {
            return refuse(
                AttackRefusalReason::KindUnavailable,
                format!("`{kind}` is not in the fault catalogue"),
            );
        };
        if let (Some(intensity), None) = (&spec.intensity, attack.intensity) {
            // Checked before the catalogue, which would apply its default.
            if spec.targets.contains(&attack.target) {
                return refuse(
                    AttackRefusalReason::InvalidIntensity,
                    format!(
                        "`{kind}` needs an intensity between {} and {} {}",
                        intensity.min, intensity.max, intensity.unit
                    ),
                );
            }
        }

        self.catalogue.validate(attack).map_err(|error| {
            let reason = match &error {
                AttackError::KindNotInCatalogue { .. } => AttackRefusalReason::KindUnavailable,
                AttackError::TargetNotAllowed { .. } => AttackRefusalReason::TargetNotAllowed,
                AttackError::UnexpectedIntensity { .. } => AttackRefusalReason::InvalidIntensity,
                AttackError::IntensityOutOfBounds { .. } => AttackRefusalReason::OutOfBounds,
            };
            AttackRefusal {
                reason,
                message: error.to_string(),
            }
        })
    }
}

/// The unit of an intensity as Red's briefing names it: its JSON name in the
/// catalogue.
const fn unit_name(unit: Unit) -> &'static str {
    match unit {
        Unit::Milliseconds => "ms",
        Unit::Percent => "percent",
        Unit::Workers => "workers",
        Unit::Mebibytes => "mib",
    }
}

/// Compares a diagnosis with the answer sheet: `correct` when the service
/// and the kind are those of the attack, `partial` when exactly one is,
/// `wrong` otherwise.
#[must_use]
pub fn grade(attack: &Attack, diagnosis: &Diagnosis) -> DiagnosisOutcome {
    match (
        attack.target == diagnosis.service,
        attack.kind == diagnosis.kind,
    ) {
        (true, true) => DiagnosisOutcome::Correct,
        (false, false) => DiagnosisOutcome::Wrong,
        _ => DiagnosisOutcome::Partial,
    }
}

/// The graded diagnosis of the next attempt, when `used` attempts were
/// graded before it in the round.
#[must_use]
pub fn graded(diagnosis: Diagnosis, outcome: DiagnosisOutcome, used: u32) -> GradedDiagnosis {
    let attempt = u8::try_from(used.saturating_add(1)).unwrap_or(u8::MAX);
    GradedDiagnosis {
        diagnosis,
        outcome,
        attempt,
        attempts_left: DIAGNOSIS_ATTEMPTS.saturating_sub(attempt),
    }
}

/// The text a graded diagnosis returns to Blue: the grade and the attempts
/// left, never which half of a `partial` is right.
#[must_use]
pub fn declare_output(graded: &GradedDiagnosis) -> String {
    format!(
        "{}: {} attempt(s) left",
        graded.outcome, graded.attempts_left
    )
}

/// The result a replay of an allowed call gets when the call never
/// returned: the referee stopped while the tool ran. It is stored with the
/// key when the call is allowed, and replaced by the real result when the
/// call returns; the tool is never run a second time (`docs/agent-api.md`,
/// "Idempotency and retries").
#[must_use]
pub fn lost_result(call: &ToolCall) -> ToolResult {
    ToolOutput::failure(
        &call.tool,
        "its result was lost when the referee stopped, and the call is not run again",
    )
    .result(call.id)
}

/// What a side may spend in a round of a tournament: Blue's calls and
/// actions from the configuration and its three diagnoses, Red's
/// observation calls from the settings and nothing else.
#[must_use]
pub fn limits(side: Side, config: &TournamentConfig, settings: &Settings) -> Budget {
    let quota = |limit| Quota { used: 0, limit };
    match side {
        Side::Blue => Budget {
            calls: quota(config.blue_budget.tool_calls),
            actions: quota(config.blue_budget.actions),
            diagnoses: quota(u32::from(DIAGNOSIS_ATTEMPTS)),
        },
        Side::Red => Budget {
            calls: quota(settings.red_call_budget),
            actions: quota(0),
            diagnoses: quota(0),
        },
    }
}

/// A budget with what was used filled in.
#[must_use]
pub fn budget(limits: Budget, used: Used, diagnoses: u32) -> Budget {
    Budget {
        calls: Quota {
            used: used.calls,
            ..limits.calls
        },
        actions: Quota {
            used: used.actions,
            ..limits.actions
        },
        diagnoses: Quota {
            used: diagnoses,
            ..limits.diagnoses
        },
    }
}

/// Whether the load generator runs: a pod of its deployment is running and
/// ready. Without it no request reaches the gateway, and the SLOs read
/// "nothing served", which is red for a reason that is not the game.
#[must_use]
pub fn load_generator_running(pods: &[Pod]) -> bool {
    let prefix = format!("{LOAD_GENERATOR}-");
    pods.iter().any(|pod| {
        pod.name.starts_with(&prefix) && pod.phase == PodPhase::Running && pod.is_ready()
    })
}

/// How one service of the target looks, for Red's briefing: its ready and
/// desired replicas, or why they are not known.
pub type ServiceState = Result<(u32, u32), String>;

/// The `cluster_state` of Red's briefing: the replicas of each service and
/// the last reading of the SLOs. Text for Red's model, to be read as data.
#[must_use]
pub fn cluster_state(services: &[(Service, ServiceState)], slo: Option<&SloSample>) -> String {
    let mut text = services
        .iter()
        .map(|(service, state)| match state {
            Ok((ready, desired)) => format!("{service} {ready}/{desired} ready"),
            Err(_) => format!("{service} unknown"),
        })
        .collect::<Vec<_>>()
        .join(", ");

    match slo {
        Some(sample) => {
            let error_rate = sample.gateway_error_rate.map_or_else(
                || "none".to_owned(),
                |rate| format!("{:.1} %", rate * 100.0),
            );
            let p95 = sample
                .gateway_latency_p95_ms
                .map_or_else(|| "none".to_owned(), |p95| format!("{p95:.0} ms"));
            let _ = write!(
                text,
                "; gateway error rate {error_rate}, gateway latency p95 {p95}"
            );
        }
        None => text.push_str("; no reading of the SLOs yet"),
    }
    text
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use common::agent_api::{AttackRefusalReason, Budget, Quota};
    use common::read_api::{BlueBudget, TournamentConfig};
    use common::{
        Attack, Diagnosis, DiagnosisOutcome, FaultKind, Phase, Round, RoundId, Score, Service,
        Side, SloSample, ToolCall, ToolCallId, ToolName, ToolResult, ToolVerdict, TournamentId,
    };
    use sqlx::types::Uuid;

    use super::{
        budget, cluster_state, cursor, declare_output, grade, graded, limits,
        load_generator_running, lost_result, AttackRules, Fingerprint,
    };
    use crate::cluster::{FakeCluster, PodPhase};
    use crate::db::tool_calls::Used;
    use crate::engine::settings::Settings;
    use crate::faults::Catalogue;

    fn every_kind() -> BTreeSet<FaultKind> {
        FaultKind::ALL.into_iter().collect()
    }

    fn attack(kind: FaultKind, target: Service, intensity: Option<u32>) -> Attack {
        Attack {
            kind,
            target,
            intensity,
            justification: "Blue missed two network faults out of six.".to_owned(),
            second: None,
        }
    }

    fn refusal(rules: &AttackRules<'_>, attack: &Attack) -> (AttackRefusalReason, String) {
        let refusal = rules.judge(attack).unwrap_err();
        (refusal.reason, refusal.message)
    }

    // --- Cursor and fingerprint ---------------------------------------------

    #[test]
    fn the_cursor_is_the_round_and_its_phase_or_idle() {
        let round = Round {
            id: RoundId(Uuid::from_u128(1)),
            tournament_id: TournamentId(Uuid::from_u128(2)),
            number: 1,
            phase: Phase::InProgress,
            score: Score::default(),
            winner: None,
            opened_at: "2026-12-07T14:45:00Z".parse().unwrap(),
            finished_at: None,
        };

        assert_eq!(cursor(None).as_str(), "idle");
        assert_eq!(
            cursor(Some(&round)).as_str(),
            "00000000-0000-0000-0000-000000000001:in_progress"
        );
    }

    #[test]
    fn a_fingerprint_is_the_path_and_the_body_as_read() {
        let diagnosis = Diagnosis {
            service: Service::Tasks,
            kind: FaultKind::PacketLoss,
        };

        let fingerprint = Fingerprint::post("/agents/rounds/1/diagnosis", &diagnosis);

        assert_eq!(
            fingerprint.as_str(),
            r#"POST /agents/rounds/1/diagnosis {"service":"tasks","kind":"packet_loss"}"#
        );
        assert_ne!(
            fingerprint,
            Fingerprint::post("/agents/rounds/2/diagnosis", &diagnosis)
        );
    }

    // --- Red's catalogue ----------------------------------------------------

    #[test]
    fn with_alternating_roles_only_the_kind_of_the_pair_is_available_even_twice_in_a_row() {
        let catalogue = Catalogue::standard();
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: Some(FaultKind::PacketLoss),
            imposed: Some(FaultKind::PacketLoss),
        };

        let available: Vec<FaultKind> = rules
            .entries()
            .iter()
            .filter(|entry| entry.available)
            .map(|entry| entry.kind)
            .collect();
        assert_eq!(available, [FaultKind::PacketLoss]);

        let refusal = rules
            .judge(&Attack {
                kind: FaultKind::PodKill,
                target: Service::Tasks,
                intensity: None,
                justification: "Another kind.".to_owned(),
                second: None,
            })
            .unwrap_err();
        assert_eq!(refusal.reason, AttackRefusalReason::KindUnavailable);
        assert!(
            refusal.message.contains("`packet_loss`"),
            "{}",
            refusal.message
        );
    }

    #[test]
    fn the_briefing_lists_every_kind_with_its_bounds_and_availability() {
        let catalogue = Catalogue::standard();
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: Some(FaultKind::ScaleToZero),
            imposed: None,
        };

        let entries = rules.entries();

        assert_eq!(entries.len(), 8);
        let latency = &entries[1];
        assert_eq!(latency.kind, FaultKind::NetworkLatency);
        assert_eq!(latency.targets, Service::ALL.to_vec());
        let bounds = latency.intensity.as_ref().unwrap();
        assert_eq!(
            (bounds.unit.as_str(), bounds.min, bounds.max),
            ("ms", 200, 1000)
        );
        let units: Vec<Option<&str>> = entries
            .iter()
            .map(|entry| entry.intensity.as_ref().map(|bounds| bounds.unit.as_str()))
            .collect();
        assert_eq!(
            units,
            [
                None,
                Some("ms"),
                Some("percent"),
                None,
                Some("workers"),
                Some("mib"),
                None,
                None
            ]
        );
        let unavailable: Vec<FaultKind> = entries
            .iter()
            .filter(|entry| !entry.available)
            .map(|entry| entry.kind)
            .collect();
        assert_eq!(unavailable, [FaultKind::ScaleToZero]);
    }

    #[test]
    fn kinds_switched_off_for_the_tournament_are_unavailable() {
        let catalogue = Catalogue::standard();
        let allowed = BTreeSet::from([FaultKind::PodKill, FaultKind::HttpError]);
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: None,
            imposed: None,
        };

        let available: Vec<FaultKind> = rules
            .entries()
            .into_iter()
            .filter(|entry| entry.available)
            .map(|entry| entry.kind)
            .collect();

        assert_eq!(available, [FaultKind::PodKill, FaultKind::HttpError]);
    }

    #[test]
    fn a_single_allowed_kind_may_be_played_twice_in_a_row() {
        let catalogue = Catalogue::standard();
        let allowed = BTreeSet::from([FaultKind::PacketLoss]);
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: Some(FaultKind::PacketLoss),
            imposed: None,
        };

        let repeat = attack(FaultKind::PacketLoss, Service::Notifier, Some(30));

        assert!(rules.judge(&repeat).is_ok());
        assert!(rules.entries()[2].available);
    }

    // --- Judging an attack ---------------------------------------------------

    #[test]
    fn a_valid_attack_is_accepted_with_its_intensity() {
        let catalogue = Catalogue::standard();
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: Some(FaultKind::PodKill),
            imposed: None,
        };

        let valid = rules
            .judge(&attack(
                FaultKind::NetworkLatency,
                Service::Notifier,
                Some(600),
            ))
            .unwrap();

        assert_eq!(valid.kind(), FaultKind::NetworkLatency);
        assert_eq!(valid.target(), Service::Notifier);
        assert_eq!(valid.intensity(), Some(600));
        assert!(rules
            .judge(&attack(FaultKind::ScaleToZero, Service::Tasks, None))
            .is_ok());
    }

    #[test]
    fn the_kind_of_the_previous_round_is_refused() {
        let catalogue = Catalogue::standard();
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: Some(FaultKind::ScaleToZero),
            imposed: None,
        };

        let (reason, message) = refusal(
            &rules,
            &attack(FaultKind::ScaleToZero, Service::Tasks, None),
        );

        assert_eq!(reason, AttackRefusalReason::KindUnavailable);
        assert_eq!(
            message,
            "`scale_to_zero` was the fault of the previous round: the same kind cannot be \
             played twice in a row"
        );
    }

    #[test]
    fn every_refusal_reason_in_the_order_of_the_contract() {
        let catalogue = Catalogue::standard();
        let allowed = BTreeSet::from([FaultKind::NetworkLatency, FaultKind::PodKill]);
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: None,
            imposed: None,
        };

        let cases = [
            (
                attack(FaultKind::CpuStress, Service::Tasks, Some(9)),
                AttackRefusalReason::KindUnavailable,
                "`cpu_stress` is switched off for this tournament",
            ),
            (
                attack(FaultKind::NetworkLatency, Service::Tasks, None),
                AttackRefusalReason::InvalidIntensity,
                "`network_latency` needs an intensity between 200 and 1000 ms",
            ),
            (
                attack(FaultKind::PodKill, Service::Tasks, Some(3)),
                AttackRefusalReason::InvalidIntensity,
                "the fault `pod_kill` takes no intensity, got 3: leave it out",
            ),
            (
                attack(FaultKind::NetworkLatency, Service::Tasks, Some(5_000)),
                AttackRefusalReason::OutOfBounds,
                "intensity 5000 is out of bounds for `network_latency`: expected 200 to 1000 ms",
            ),
        ];

        for (attack, reason, message) in cases {
            assert_eq!(
                refusal(&rules, &attack),
                (reason, message.to_owned()),
                "{attack:?}"
            );
        }
    }

    #[test]
    fn a_target_the_catalogue_does_not_allow_is_refused_before_the_intensity() {
        let mut faults = Catalogue::standard().faults().to_vec();
        faults[1].targets = vec![Service::Gateway];
        let catalogue = Catalogue::new(faults);
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: None,
            imposed: None,
        };

        let (reason, message) = refusal(
            &rules,
            &attack(FaultKind::NetworkLatency, Service::Tasks, None),
        );

        assert_eq!(reason, AttackRefusalReason::TargetNotAllowed);
        assert_eq!(
            message,
            "the fault `network_latency` cannot target `tasks`: allowed targets are `gateway`"
        );
    }

    #[test]
    fn a_kind_missing_from_the_catalogue_is_unavailable() {
        let faults = Catalogue::standard().faults()[..1].to_vec();
        let catalogue = Catalogue::new(faults);
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: None,
            imposed: None,
        };

        let (reason, message) =
            refusal(&rules, &attack(FaultKind::HttpError, Service::Tasks, None));

        assert_eq!(reason, AttackRefusalReason::KindUnavailable);
        assert_eq!(message, "`http_error` is not in the fault catalogue");
        assert_eq!(rules.entries().len(), 1);
    }

    // --- Grading ------------------------------------------------------------

    #[test]
    fn grading_compares_the_service_and_the_kind() {
        let answer = attack(FaultKind::PacketLoss, Service::Notifier, Some(30));
        let cases = [
            (
                Service::Notifier,
                FaultKind::PacketLoss,
                DiagnosisOutcome::Correct,
            ),
            (
                Service::Tasks,
                FaultKind::PacketLoss,
                DiagnosisOutcome::Partial,
            ),
            (
                Service::Notifier,
                FaultKind::PodKill,
                DiagnosisOutcome::Partial,
            ),
            (Service::Tasks, FaultKind::PodKill, DiagnosisOutcome::Wrong),
        ];

        for (service, kind, outcome) in cases {
            assert_eq!(
                grade(&answer, &Diagnosis { service, kind }),
                outcome,
                "{service} {kind}"
            );
        }
    }

    #[test]
    fn attempts_are_numbered_from_one_with_what_is_left() {
        let diagnosis = Diagnosis {
            service: Service::Tasks,
            kind: FaultKind::PacketLoss,
        };

        let first = graded(diagnosis, DiagnosisOutcome::Partial, 0);
        let last = graded(diagnosis, DiagnosisOutcome::Wrong, 2);

        assert_eq!((first.attempt, first.attempts_left), (1, 2));
        assert_eq!((last.attempt, last.attempts_left), (3, 0));
        assert_eq!(declare_output(&first), "partial: 2 attempt(s) left");
        assert_eq!(declare_output(&last), "wrong: 0 attempt(s) left");
    }

    #[test]
    fn a_lost_result_is_a_failure_that_says_the_call_is_not_run_again() {
        let call = ToolCall {
            id: ToolCallId(Uuid::from_u128(7)),
            side: Side::Blue,
            tool: ToolName::Scale,
            args: serde_json::Map::new(),
            verdict: ToolVerdict::Allowed,
        };

        assert_eq!(
            lost_result(&call),
            ToolResult {
                call_id: call.id,
                output: "scale failed: its result was lost when the referee stopped, and the \
                         call is not run again"
                    .to_owned(),
                is_error: true,
                diagnosis: None,
            }
        );
    }

    // --- Budgets ------------------------------------------------------------

    #[test]
    fn blue_gets_the_budget_of_the_configuration_and_red_only_calls() {
        let config = TournamentConfig {
            blue_budget: BlueBudget {
                tool_calls: 12,
                actions: 2,
            },
            ..TournamentConfig::default()
        };
        let settings = Settings::default();

        let blue = limits(Side::Blue, &config, &settings);
        let red = limits(Side::Red, &config, &settings);

        let quota = |limit| Quota { used: 0, limit };
        assert_eq!(
            blue,
            Budget {
                calls: quota(12),
                actions: quota(2),
                diagnoses: quota(3)
            }
        );
        assert_eq!(
            red,
            Budget {
                calls: quota(12),
                actions: quota(0),
                diagnoses: quota(0)
            }
        );
        let spent = budget(
            blue,
            Used {
                calls: 7,
                actions: 1,
            },
            2,
        );
        assert_eq!(spent.calls, Quota { used: 7, limit: 12 });
        assert_eq!(spent.actions, Quota { used: 1, limit: 2 });
        assert_eq!(spent.diagnoses, Quota { used: 2, limit: 3 });
    }

    // --- The cluster, for the engine -----------------------------------------

    #[test]
    fn the_load_generator_runs_when_one_of_its_pods_is_running_and_ready() {
        let k6 = |name: &str| FakeCluster::running_pod(Service::Gateway, name);
        let mut starting = k6("k6-6d8f9c7b5-x2x7q");
        starting.phase = PodPhase::Pending;
        let mut unready = k6("k6-6d8f9c7b5-x2x7q");
        unready.containers[0].ready = false;

        assert!(load_generator_running(&[k6("k6-6d8f9c7b5-x2x7q")]));
        assert!(load_generator_running(&[
            starting.clone(),
            k6("k6-6d8f9c7b5-abcde")
        ]));
        assert!(!load_generator_running(&[starting, unready]));
        assert!(!load_generator_running(&[k6("gateway-1"), k6("k6")]));
        assert!(!load_generator_running(&[]));
    }

    #[test]
    fn the_cluster_state_lists_the_replicas_and_the_last_reading() {
        let services = [
            (Service::Gateway, Ok((1, 1))),
            (Service::Tasks, Ok((0, 2))),
            (Service::Notifier, Err("timeout".to_owned())),
        ];
        let sample = SloSample {
            gateway_error_rate: Some(0.012),
            gateway_latency_p95_ms: Some(69.4),
            service_latency_p95_ms: BTreeMap::new(),
        };

        assert_eq!(
            cluster_state(&services, Some(&sample)),
            "gateway 1/1 ready, tasks 0/2 ready, notifier unknown; gateway error rate 1.2 %, \
             gateway latency p95 69 ms"
        );
        assert_eq!(
            cluster_state(&services[..1], None),
            "gateway 1/1 ready; no reading of the SLOs yet"
        );
    }
}
