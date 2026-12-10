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
use common::read_api::{IntensityLevel, Rules, TournamentConfig};
use common::{Attack, Diagnosis, DiagnosisOutcome, Fault, FaultKind, GradedDiagnosis, Round, Side};
use common::{Service, SloSample, ToolCall, ToolResult};
use serde::Serialize;

use super::settings::{Settings, DIAGNOSIS_ATTEMPTS};
use crate::cluster::{Pod, PodPhase};
use crate::db::tool_calls::Used;
use crate::faults::{AttackError, Catalogue, FaultSpec, Unit, ValidAttack};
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
/// kinds the tournament allows, the kinds of the previous round, and the
/// pair rules of a combined attack.
#[derive(Debug, Clone, Copy)]
pub struct AttackRules<'a> {
    /// The fault catalogue.
    pub catalogue: &'a Catalogue,
    /// The kinds the configuration of the tournament allows.
    pub allowed: &'a BTreeSet<FaultKind>,
    /// The kinds of the attack of the previous round: none when it had no
    /// attack, two after a combined attack.
    pub previous: &'a [FaultKind],
    /// The one kind the round allows, when the tournament alternates roles
    /// ([`TournamentConfig::pair_fault`](common::read_api::TournamentConfig::pair_fault)):
    /// both rounds of a pair get the same kind, and "not twice in a row"
    /// does not apply.
    pub imposed: Option<FaultKind>,
    /// The rules of play of the tournament: how many faults an attack may
    /// combine, how strong they may be, whether the balance rules of a pair
    /// are lifted.
    pub game: Rules,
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
        let choice_left = self
            .allowed
            .iter()
            .any(|allowed| !self.previous.contains(allowed));
        if self.previous.contains(&kind) && choice_left && !self.game.relaxed_pairs {
            return Some(format!(
                "`{kind}` was a fault of the previous round: the same kind cannot be played \
                 twice in a row"
            ));
        }
        None
    }

    /// Why `kind` may not be the other fault of a combined attack in this
    /// round, or `None` when it may: the rules of
    /// [`unavailable`](Self::unavailable), but in a round that imposes its
    /// kind, any kind the tournament allows may join the imposed one.
    fn not_combinable(&self, kind: FaultKind) -> Option<String> {
        if !self.game.allows_combined() {
            return Some("this tournament allows one fault per attack".to_owned());
        }
        if self.imposed.is_none() {
            return self.unavailable(kind);
        }
        if self.catalogue.spec(kind).is_none() {
            return Some(format!("`{kind}` is not in the fault catalogue"));
        }
        if !self.allowed.contains(&kind) {
            return Some(format!("`{kind}` is switched off for this tournament"));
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
                    max: self.max_intensity(spec).unwrap_or(intensity.max),
                }),
                available: self.unavailable(spec.kind).is_none(),
                combinable: self.not_combinable(spec.kind).is_none(),
            })
            .collect()
    }

    /// The largest intensity of `spec` this tournament allows: the default of
    /// the kind with gentle intensities, the maximum of the catalogue
    /// otherwise. `None` for a kind that takes no intensity.
    fn max_intensity(&self, spec: &FaultSpec) -> Option<u32> {
        spec.intensity
            .as_ref()
            .map(|intensity| match self.game.intensity {
                IntensityLevel::Gentle => intensity.default.max(intensity.min),
                IntensityLevel::Full => intensity.max,
            })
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
        self.judge_fault(&attack.first(), self.unavailable(attack.kind))
    }

    /// Judges a whole attack: each fault as [`judge`](Self::judge) does, the
    /// first one first, then the pair rules
    /// ([`check_pair`](crate::faults::check_pair)). Returns the valid faults,
    /// the first one first.
    ///
    /// In a round that imposes its kind, one of the two faults must be of
    /// that kind, and the other may be any kind the tournament allows.
    ///
    /// # Errors
    ///
    /// The first refusal, with a message for Red's model.
    pub fn judge_attack(&self, attack: &Attack) -> Result<Vec<ValidAttack>, AttackRefusal> {
        let Some(second) = attack.second else {
            return self.judge(attack).map(|valid| vec![valid]);
        };
        if !self.game.allows_combined() {
            return Err(AttackRefusal {
                reason: AttackRefusalReason::PairNotAllowed,
                message: "this tournament allows one fault per attack: leave `second` out"
                    .to_owned(),
            });
        }
        let first = attack.first();
        // In an imposed round the imposed kind may come second.
        let first_is_free = self.imposed.is_some() && self.imposed == Some(second.kind);
        let (first_rule, second_rule) = if first_is_free {
            (
                self.not_combinable(first.kind),
                self.unavailable(second.kind),
            )
        } else {
            (
                self.unavailable(first.kind),
                self.not_combinable(second.kind),
            )
        };
        let first_valid = self.judge_fault(&first, first_rule)?;
        let second_valid = self.judge_fault(&second, second_rule)?;
        crate::faults::check_pair(&first, &second, self.game.relaxed_pairs).map_err(|error| {
            AttackRefusal {
                reason: AttackRefusalReason::PairNotAllowed,
                message: error.to_string(),
            }
        })?;
        Ok(vec![first_valid, second_valid])
    }

    /// Judges one fault, `unavailable` being why its kind may not be chosen.
    fn judge_fault(
        &self,
        fault: &Fault,
        unavailable: Option<String>,
    ) -> Result<ValidAttack, AttackRefusal> {
        let refuse = |reason, message: String| Err(AttackRefusal { reason, message });
        let kind = fault.kind;

        if let Some(message) = unavailable {
            return refuse(AttackRefusalReason::KindUnavailable, message);
        }
        let Some(spec) = self.catalogue.spec(kind) else {
            return refuse(
                AttackRefusalReason::KindUnavailable,
                format!("`{kind}` is not in the fault catalogue"),
            );
        };
        let cap = self.max_intensity(spec);
        if let (Some(intensity), None) = (&spec.intensity, fault.intensity) {
            // Checked before the catalogue, which would apply its default.
            if spec.targets.contains(&fault.target) {
                return refuse(
                    AttackRefusalReason::InvalidIntensity,
                    format!(
                        "`{kind}` needs an intensity between {} and {} {}",
                        intensity.min,
                        cap.unwrap_or(intensity.max),
                        intensity.unit
                    ),
                );
            }
        }
        if let (Some(intensity), Some(cap), Some(value)) = (&spec.intensity, cap, fault.intensity) {
            if value > cap && intensity.contains(value) {
                return refuse(
                    AttackRefusalReason::OutOfBounds,
                    format!(
                        "`{kind}` is capped at {cap} {} in this tournament (gentle intensities), \
                         got {value}",
                        intensity.unit
                    ),
                );
            }
        }

        self.catalogue.validate_fault(fault).map_err(|error| {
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

/// Compares a diagnosis with the answer sheet of an attack of one fault:
/// `correct` when the service and the kind are those of the attack,
/// `partial` when exactly one is, `wrong` otherwise.
#[must_use]
pub fn grade(attack: &Attack, diagnosis: &Diagnosis) -> DiagnosisOutcome {
    grade_against(&[attack.first()], diagnosis).0
}

/// Compares a diagnosis with the faults of the round that are still active
/// (not named yet): `correct` when it names one of them, service and kind,
/// with the index of that fault in `active`; otherwise `partial` when its
/// service or its kind is that of one of them, `wrong` when neither is.
/// With no fault left, every diagnosis is `wrong`.
#[must_use]
pub fn grade_against(active: &[Fault], diagnosis: &Diagnosis) -> (DiagnosisOutcome, Option<usize>) {
    let named = active
        .iter()
        .position(|fault| fault.target == diagnosis.service && fault.kind == diagnosis.kind);
    if let Some(index) = named {
        return (DiagnosisOutcome::Correct, Some(index));
    }
    let half = active
        .iter()
        .any(|fault| fault.target == diagnosis.service || fault.kind == diagnosis.kind);
    if half {
        (DiagnosisOutcome::Partial, None)
    } else {
        (DiagnosisOutcome::Wrong, None)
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

/// The text of a `correct` diagnosis that leaves a fault of a combined
/// attack active: Blue is told the round goes on, as the phase it reads
/// says anyway; which fault remains is not said.
#[must_use]
pub fn declare_output_with_fault_left(graded: &GradedDiagnosis) -> String {
    format!(
        "{}; {}",
        declare_output(graded),
        common::ANOTHER_FAULT_ACTIVE
    )
}

/// The text of the `correct` diagnosis that names the last fault in a
/// tournament whose referee does not lift faults: Blue is told the fault
/// stays in place and the round goes on until the service is repaired.
#[must_use]
pub fn declare_output_with_repair_left(graded: &GradedDiagnosis) -> String {
    format!("{}; {}", declare_output(graded), common::REPAIR_REQUIRED)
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
    use common::read_api::{BlueBudget, IntensityLevel, Rules, RulesPreset, TournamentConfig};
    use common::{
        Attack, Diagnosis, DiagnosisOutcome, Fault, FaultKind, Phase, Round, RoundId, Score,
        Service, Side, SloSample, ToolCall, ToolCallId, ToolName, ToolResult, ToolVerdict,
        TournamentId,
    };
    use sqlx::types::Uuid;

    use super::{
        budget, cluster_state, cursor, declare_output, declare_output_with_fault_left, grade,
        grade_against, graded, limits, load_generator_running, lost_result, AttackRules,
        Fingerprint,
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
            previous: &[FaultKind::PacketLoss],
            imposed: Some(FaultKind::PacketLoss),
            game: Rules::default(),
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
            previous: &[FaultKind::ScaleToZero],
            imposed: None,
            game: Rules::default(),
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
            previous: &[],
            imposed: None,
            game: Rules::default(),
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
            previous: &[FaultKind::PacketLoss],
            imposed: None,
            game: Rules::default(),
        };

        let repeat = attack(FaultKind::PacketLoss, Service::Notifier, Some(40));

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
            previous: &[FaultKind::PodKill],
            imposed: None,
            game: Rules::default(),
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
            previous: &[FaultKind::ScaleToZero],
            imposed: None,
            game: Rules::default(),
        };

        let (reason, message) = refusal(
            &rules,
            &attack(FaultKind::ScaleToZero, Service::Tasks, None),
        );

        assert_eq!(reason, AttackRefusalReason::KindUnavailable);
        assert_eq!(
            message,
            "`scale_to_zero` was a fault of the previous round: the same kind cannot be \
             played twice in a row"
        );
    }

    // --- Combined attacks ---------------------------------------------------

    fn combined(
        first: (FaultKind, Service, Option<u32>),
        second: (FaultKind, Service, Option<u32>),
    ) -> Attack {
        Attack {
            second: Some(Fault {
                kind: second.0,
                target: second.1,
                intensity: second.2,
            }),
            ..attack(first.0, first.1, first.2)
        }
    }

    #[test]
    fn a_combined_attack_is_judged_fault_by_fault_then_as_a_pair() {
        let catalogue = Catalogue::standard();
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: &[],
            imposed: None,
            game: Rules::default(),
        };
        let latency = (FaultKind::NetworkLatency, Service::Notifier, Some(1000));
        let errors = (FaultKind::HttpError, Service::Tasks, None);

        let valid = rules.judge_attack(&combined(latency, errors)).unwrap();
        assert_eq!(valid.len(), 2);
        assert_eq!(
            (valid[0].kind(), valid[0].target()),
            (FaultKind::NetworkLatency, Service::Notifier)
        );
        assert_eq!(
            (valid[1].kind(), valid[1].target()),
            (FaultKind::HttpError, Service::Tasks)
        );
        assert_eq!(
            rules
                .judge_attack(&attack(FaultKind::PodKill, Service::Tasks, None))
                .unwrap()
                .len(),
            1
        );

        // Each fault within its own bounds.
        let (reason, message) = rules
            .judge_attack(&combined(
                latency,
                (FaultKind::PacketLoss, Service::Tasks, Some(100)),
            ))
            .map(|_| ())
            .map_err(|refusal| (refusal.reason, refusal.message))
            .unwrap_err();
        assert_eq!(reason, AttackRefusalReason::OutOfBounds);
        assert!(message.contains("packet_loss"), "{message}");
    }

    #[test]
    fn the_rules_of_play_cap_the_attack_and_lift_the_balance_rules() {
        let catalogue = Catalogue::standard();
        let allowed = every_kind();
        let previous = [FaultKind::BadConfig];
        let with = |game: Rules| AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: &previous,
            imposed: None,
            game,
        };
        let two_deployments = combined(
            (FaultKind::BadConfig, Service::Tasks, None),
            (FaultKind::ScaleToZero, Service::Notifier, None),
        );
        let latency_at_the_top = combined(
            (FaultKind::NetworkLatency, Service::Tasks, Some(1000)),
            (FaultKind::HttpError, Service::Notifier, None),
        );

        // Standard: two deployment faults and a repeated kind are refused.
        let standard = with(Rules::default());
        assert!(standard.judge_attack(&two_deployments).is_err());
        // Max lifts both balance rules, and keeps the others.
        let max = with(Rules::of(RulesPreset::Max));
        assert_eq!(max.judge_attack(&two_deployments).unwrap().len(), 2);
        let same_service = combined(
            (FaultKind::ScaleToZero, Service::Tasks, None),
            (FaultKind::PodKill, Service::Tasks, None),
        );
        assert_eq!(
            max.judge_attack(&same_service).unwrap_err().reason,
            AttackRefusalReason::PairNotAllowed
        );

        // Restricted: one fault, at most the default intensity.
        let restricted = with(Rules::of(RulesPreset::Restricted));
        assert_eq!(
            restricted
                .judge_attack(&latency_at_the_top)
                .unwrap_err()
                .reason,
            AttackRefusalReason::PairNotAllowed
        );
        let strong = Attack {
            second: None,
            ..latency_at_the_top.clone()
        };
        let refusal = restricted.judge_attack(&strong).unwrap_err();
        assert_eq!(refusal.reason, AttackRefusalReason::OutOfBounds);
        assert!(
            refusal.message.contains("capped at 600 ms"),
            "{}",
            refusal.message
        );
        let gentle = Attack {
            intensity: Some(600),
            ..strong.clone()
        };
        assert!(restricted.judge_attack(&gentle).is_ok());
        assert!(with(Rules::default()).judge_attack(&strong).is_ok());

        // The briefing shows the capped bounds and no combinable kind.
        let entries = restricted.entries();
        let latency = entries
            .iter()
            .find(|entry| entry.kind == FaultKind::NetworkLatency)
            .unwrap();
        assert_eq!(latency.intensity.as_ref().unwrap().max, 600);
        assert!(entries.iter().all(|entry| !entry.combinable));
        let custom = Rules {
            intensity: IntensityLevel::Gentle,
            ..Rules::of(RulesPreset::Custom)
        };
        assert!(with(custom).entries().iter().any(|entry| entry.combinable));
    }

    #[test]
    fn the_pair_rules_refuse_what_would_hide_or_end_the_other_fault() {
        let catalogue = Catalogue::standard();
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: &[],
            imposed: None,
            game: Rules::default(),
        };
        let refused = [
            // Twice the same kind, even on two services.
            combined(
                (FaultKind::HttpError, Service::Tasks, None),
                (FaultKind::HttpError, Service::Notifier, None),
            ),
            // Two deployment faults.
            combined(
                (FaultKind::BadConfig, Service::Tasks, None),
                (FaultKind::ScaleToZero, Service::Notifier, None),
            ),
            // A stopped service hides the other fault.
            combined(
                (FaultKind::ScaleToZero, Service::Tasks, None),
                (FaultKind::PodKill, Service::Tasks, None),
            ),
            combined(
                (FaultKind::HttpError, Service::Tasks, None),
                (FaultKind::PodKill, Service::Tasks, None),
            ),
            // A rollout ends a Chaos Mesh fault on the same pods.
            combined(
                (FaultKind::BadConfig, Service::Notifier, None),
                (FaultKind::CpuStress, Service::Notifier, Some(8)),
            ),
            // A restarted container ends the other stress.
            combined(
                (FaultKind::MemoryStress, Service::Tasks, Some(1024)),
                (FaultKind::CpuStress, Service::Tasks, Some(8)),
            ),
            // The same mechanism twice on the same pods.
            combined(
                (FaultKind::NetworkLatency, Service::Gateway, Some(1000)),
                (FaultKind::PacketLoss, Service::Gateway, Some(60)),
            ),
        ];
        for attack in refused {
            let refusal = rules.judge_attack(&attack).unwrap_err();
            assert_eq!(
                refusal.reason,
                AttackRefusalReason::PairNotAllowed,
                "{attack:?}"
            );
        }

        let allowed_pairs = [
            combined(
                (FaultKind::NetworkLatency, Service::Tasks, Some(1000)),
                (FaultKind::CpuStress, Service::Tasks, Some(8)),
            ),
            combined(
                (FaultKind::PacketLoss, Service::Gateway, Some(60)),
                (FaultKind::HttpError, Service::Gateway, None),
            ),
            combined(
                (FaultKind::ScaleToZero, Service::Notifier, None),
                (FaultKind::NetworkLatency, Service::Tasks, Some(1000)),
            ),
            combined(
                (FaultKind::PodKill, Service::Gateway, None),
                (FaultKind::BadConfig, Service::Tasks, None),
            ),
        ];
        for attack in allowed_pairs {
            assert!(rules.judge_attack(&attack).is_ok(), "{attack:?}");
        }
    }

    #[test]
    fn both_kinds_of_a_combined_attack_are_barred_in_the_next_round() {
        let catalogue = Catalogue::standard();
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: &[FaultKind::HttpError, FaultKind::NetworkLatency],
            imposed: None,
            game: Rules::default(),
        };

        for kind in [FaultKind::HttpError, FaultKind::NetworkLatency] {
            let entry = rules
                .entries()
                .into_iter()
                .find(|entry| entry.kind == kind)
                .unwrap();
            assert!(!entry.available && !entry.combinable, "{kind}");
        }
        let second_barred = combined(
            (FaultKind::PodKill, Service::Tasks, None),
            (FaultKind::HttpError, Service::Notifier, None),
        );
        assert_eq!(
            rules.judge_attack(&second_barred).unwrap_err().reason,
            AttackRefusalReason::KindUnavailable
        );

        // With only those two kinds allowed, the rule would leave no choice.
        let two = BTreeSet::from([FaultKind::HttpError, FaultKind::NetworkLatency]);
        let relaxed = AttackRules {
            allowed: &two,
            ..rules
        };
        assert!(relaxed
            .entries()
            .iter()
            .all(|entry| !two.contains(&entry.kind) || entry.available));
    }

    #[test]
    fn an_imposed_round_combines_the_imposed_kind_with_any_other() {
        let catalogue = Catalogue::standard();
        let allowed = every_kind();
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: &[FaultKind::PodKill],
            imposed: Some(FaultKind::PacketLoss),
            game: Rules::default(),
        };
        let entries = rules.entries();
        let entry = |kind| entries.iter().find(|entry| entry.kind == kind).unwrap();

        assert!(entry(FaultKind::PacketLoss).available);
        assert!(!entry(FaultKind::HttpError).available);
        assert!(entry(FaultKind::HttpError).combinable);
        assert!(entry(FaultKind::PodKill).combinable);

        let loss = (FaultKind::PacketLoss, Service::Tasks, Some(50));
        let errors = (FaultKind::HttpError, Service::Notifier, None);
        assert!(rules.judge_attack(&combined(loss, errors)).is_ok());
        // The imposed kind may come second.
        assert!(rules.judge_attack(&combined(errors, loss)).is_ok());
        // But it must be there.
        let without = combined(errors, (FaultKind::PodKill, Service::Gateway, None));
        assert_eq!(
            rules.judge_attack(&without).unwrap_err().reason,
            AttackRefusalReason::KindUnavailable
        );
    }

    #[test]
    fn a_diagnosis_is_graded_against_the_faults_still_active() {
        let latency = Fault {
            kind: FaultKind::NetworkLatency,
            target: Service::Notifier,
            intensity: Some(1000),
        };
        let errors = Fault {
            kind: FaultKind::HttpError,
            target: Service::Tasks,
            intensity: None,
        };
        let diagnosis = |service, kind| Diagnosis { service, kind };
        let both = [latency, errors];

        assert_eq!(
            grade_against(&both, &diagnosis(Service::Tasks, FaultKind::HttpError)),
            (DiagnosisOutcome::Correct, Some(1))
        );
        assert_eq!(
            grade_against(
                &both,
                &diagnosis(Service::Notifier, FaultKind::NetworkLatency)
            ),
            (DiagnosisOutcome::Correct, Some(0))
        );
        // Half of one fault, or one half of each: partial.
        assert_eq!(
            grade_against(&both, &diagnosis(Service::Tasks, FaultKind::PodKill)),
            (DiagnosisOutcome::Partial, None)
        );
        assert_eq!(
            grade_against(&both, &diagnosis(Service::Tasks, FaultKind::NetworkLatency)),
            (DiagnosisOutcome::Partial, None)
        );
        assert_eq!(
            grade_against(&both, &diagnosis(Service::Gateway, FaultKind::PodKill)),
            (DiagnosisOutcome::Wrong, None)
        );
        // A fault already named is no longer on the sheet.
        assert_eq!(
            grade_against(
                &[errors],
                &diagnosis(Service::Notifier, FaultKind::NetworkLatency)
            ),
            (DiagnosisOutcome::Wrong, None)
        );
        assert_eq!(
            grade_against(&[], &diagnosis(Service::Tasks, FaultKind::HttpError)),
            (DiagnosisOutcome::Wrong, None)
        );
    }

    #[test]
    fn a_correct_diagnosis_that_leaves_a_fault_says_so_without_naming_it() {
        let graded = graded(
            Diagnosis {
                service: Service::Tasks,
                kind: FaultKind::HttpError,
            },
            DiagnosisOutcome::Correct,
            0,
        );

        assert_eq!(
            declare_output_with_fault_left(&graded),
            "correct: 2 attempt(s) left; another fault is still active"
        );
    }

    #[test]
    fn every_refusal_reason_in_the_order_of_the_contract() {
        let catalogue = Catalogue::standard();
        let allowed = BTreeSet::from([FaultKind::NetworkLatency, FaultKind::PodKill]);
        let rules = AttackRules {
            catalogue: &catalogue,
            allowed: &allowed,
            previous: &[],
            imposed: None,
            game: Rules::default(),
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
            previous: &[],
            imposed: None,
            game: Rules::default(),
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
            previous: &[],
            imposed: None,
            game: Rules::default(),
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
        let answer = attack(FaultKind::PacketLoss, Service::Notifier, Some(40));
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
