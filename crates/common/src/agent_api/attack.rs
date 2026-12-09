//! Red's side of the API: the briefing it decides from and the answer to its
//! attack.

use serde::{Deserialize, Serialize};

use crate::wire::wire_names;
use crate::{Attack, DiagnosisOutcome, FaultKind, Service, Side};

/// What Red needs to choose its attack, the answer to
/// `GET /agents/rounds/{id}/briefing`.
///
/// Only Red may read it, and only on its turn. It holds the three things the
/// roadmap gives Red: the fault catalogue with its bounds, the state of the
/// cluster and the history of its own attacks; and the rules a combined
/// attack of two faults must follow.
///
/// ```json
/// {
///   "catalogue": [
///     {
///       "kind": "network_latency",
///       "targets": ["gateway", "tasks", "notifier"],
///       "intensity": { "unit": "ms", "min": 100, "max": 2000 },
///       "available": true,
///       "combinable": true
///     },
///     {
///       "kind": "scale_to_zero",
///       "targets": ["tasks", "notifier"],
///       "intensity": null,
///       "available": false,
///       "combinable": false
///     }
///   ],
///   "pair_rules": [
///     "the two faults are of two different kinds",
///     "at most one of them is `bad_config` or `scale_to_zero`"
///   ],
///   "cluster_state": "gateway 2/2 ready, tasks 2/2 ready, notifier 1/1 ready",
///   "history": [
///     {
///       "round_number": 6,
///       "attack": {
///         "kind": "scale_to_zero",
///         "target": "tasks",
///         "intensity": null,
///         "justification": "No replica, no service."
///       },
///       "diagnosis": "correct",
///       "winner": "blue"
///     }
///   ]
/// }
/// ```
///
/// The numbers and the text of this example are placeholders: the bounds, the
/// units and the content of `cluster_state` are decided by the referee.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedBriefing {
    /// The fault kinds of the catalogue, one entry per kind.
    pub catalogue: Vec<CatalogueEntry>,
    /// The state of the target application, as text written by the referee
    /// for Red's model. Its content is the referee's choice.
    pub cluster_state: String,
    /// Red's attacks in the earlier rounds of the tournament, oldest first.
    pub history: Vec<PastAttack>,
    /// The rules of a combined attack, one sentence each, written by the
    /// referee for Red's model: which pairs of faults it refuses. Empty when
    /// the round allows no combined attack. A briefing written before
    /// combined attacks has none.
    #[serde(default)]
    pub pair_rules: Vec<String>,
}

impl RedBriefing {
    /// The catalogue entry of `kind`, if the catalogue has one.
    #[must_use]
    pub fn entry(&self, kind: FaultKind) -> Option<&CatalogueEntry> {
        self.catalogue.iter().find(|entry| entry.kind == kind)
    }
}

/// One fault kind of the catalogue, with what Red may ask of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CatalogueEntry {
    /// The kind of fault.
    pub kind: FaultKind,
    /// The services this kind may be applied to.
    pub targets: Vec<Service>,
    /// The bounds of [`Attack::intensity`] for this kind; `null` when the
    /// kind takes no intensity, and the attack must then leave it `null`.
    pub intensity: Option<IntensityBounds>,
    /// Whether Red may choose this kind in this round. `false` for the
    /// kinds of the previous round (the same kind is not allowed twice in a
    /// row) and for a kind the referee has taken out of the tournament.
    pub available: bool,
    /// Whether this kind may be the other fault of a combined attack whose
    /// first fault is available. The same as `available`, but in a round
    /// that imposes its kind: only that kind is available, and any other
    /// kind of the tournament may be combined with it. `false` in a
    /// briefing written before combined attacks.
    #[serde(default)]
    pub combinable: bool,
}

/// The allowed range of an attack's intensity, bounds included.
///
/// ```json
/// { "unit": "ms", "min": 100, "max": 2000 }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IntensityBounds {
    /// What the number measures, as text for Red's model, e.g. `"ms"` or
    /// `"percent"`.
    pub unit: String,
    /// The lowest intensity the referee accepts.
    pub min: u32,
    /// The highest intensity the referee accepts.
    pub max: u32,
}

impl IntensityBounds {
    /// Whether `intensity` is within the bounds.
    #[must_use]
    pub const fn contains(&self, intensity: u32) -> bool {
        self.min <= intensity && intensity <= self.max
    }
}

/// One of Red's earlier attacks and how the round went.
///
/// Every round it describes is finished, so its answer sheet is no longer a
/// secret.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PastAttack {
    /// The number of the round in the tournament, starting at 1.
    pub round_number: u32,
    /// The attack Red made.
    pub attack: Attack,
    /// The grade of Blue's last diagnosis in that round; `null` when Blue
    /// declared nothing.
    pub diagnosis: Option<DiagnosisOutcome>,
    /// The side that won the round; `null` when it had no winner.
    pub winner: Option<Side>,
}

/// Why the referee refused an attack.
///
/// In JSON each reason is its snake_case name, e.g. `"kind_unavailable"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttackRefusalReason {
    /// The kind may not be chosen in this round: it has no catalogue entry,
    /// or [`CatalogueEntry::available`] is `false` (it was the kind of the
    /// previous round, or it is switched off for the tournament).
    KindUnavailable,
    /// The catalogue does not allow this kind on this target.
    TargetNotAllowed,
    /// The intensity is missing for a kind that takes one, or given for a
    /// kind that takes none.
    InvalidIntensity,
    /// The intensity is outside the bounds of the catalogue.
    OutOfBounds,
    /// The two faults of a combined attack may not be played together: see
    /// [`RedBriefing::pair_rules`].
    PairNotAllowed,
}

wire_names!(AttackRefusalReason as "attack refusal reason" {
    KindUnavailable => "kind_unavailable",
    TargetNotAllowed => "target_not_allowed",
    InvalidIntensity => "invalid_intensity",
    OutOfBounds => "out_of_bounds",
    PairNotAllowed => "pair_not_allowed",
});

/// The referee's decision on an attack.
///
/// In JSON it is an object tagged by `status`:
///
/// ```json
/// { "status": "accepted" }
/// ```
///
/// ```json
/// {
///   "status": "refused",
///   "reason": "out_of_bounds",
///   "message": "intensity must be between 100 and 2000 ms"
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AttackVerdict {
    /// The attack is valid; the fault is applied and the round is now
    /// `in_progress`.
    Accepted,
    /// The attack is not applied. The round stays in `attack` and Red may
    /// submit another one until the phase times out.
    Refused {
        /// The rule that refused the attack.
        reason: AttackRefusalReason,
        /// Explanation for people and for Red's model.
        message: String,
    },
}

impl AttackVerdict {
    /// Whether the attack was applied.
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted)
    }
}

/// The answer to `POST /agents/rounds/{id}/attack`.
///
/// A refused attack is a normal answer, with status 200, so that Red's loop
/// can hand the reason back to its model and try again.
///
/// ```json
/// { "verdict": { "status": "accepted" } }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AttackResponse {
    /// The referee's decision.
    pub verdict: AttackVerdict,
}

impl AttackResponse {
    /// Whether the attack was applied.
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        self.verdict.is_accepted()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        AttackRefusalReason, AttackResponse, AttackVerdict, CatalogueEntry, IntensityBounds,
        PastAttack, RedBriefing,
    };
    use crate::testing::{assert_json, assert_wire_names};
    use crate::{Attack, DiagnosisOutcome, FaultKind, Service, Side};

    fn briefing() -> RedBriefing {
        RedBriefing {
            catalogue: vec![
                CatalogueEntry {
                    kind: FaultKind::NetworkLatency,
                    targets: Service::ALL.to_vec(),
                    intensity: Some(IntensityBounds {
                        unit: "ms".to_owned(),
                        min: 100,
                        max: 2000,
                    }),
                    available: true,
                    combinable: true,
                },
                CatalogueEntry {
                    kind: FaultKind::ScaleToZero,
                    targets: vec![Service::Tasks, Service::Notifier],
                    intensity: None,
                    available: false,
                    combinable: false,
                },
            ],
            cluster_state: "gateway 2/2 ready, tasks 2/2 ready, notifier 1/1 ready".to_owned(),
            history: vec![PastAttack {
                round_number: 6,
                attack: Attack {
                    kind: FaultKind::ScaleToZero,
                    target: Service::Tasks,
                    intensity: None,
                    justification: "No replica, no service.".to_owned(),
                    second: None,
                },
                diagnosis: Some(DiagnosisOutcome::Correct),
                winner: Some(Side::Blue),
            }],
            pair_rules: vec![
                "the two faults are of two different kinds".to_owned(),
                "at most one of them is `bad_config` or `scale_to_zero`".to_owned(),
            ],
        }
    }

    #[test]
    fn red_briefing_json() {
        assert_json(
            &briefing(),
            json!({
                "catalogue": [
                    {
                        "kind": "network_latency",
                        "targets": ["gateway", "tasks", "notifier"],
                        "intensity": { "unit": "ms", "min": 100, "max": 2000 },
                        "available": true,
                        "combinable": true
                    },
                    {
                        "kind": "scale_to_zero",
                        "targets": ["tasks", "notifier"],
                        "intensity": null,
                        "available": false,
                        "combinable": false
                    }
                ],
                "cluster_state": "gateway 2/2 ready, tasks 2/2 ready, notifier 1/1 ready",
                "history": [
                    {
                        "round_number": 6,
                        "attack": {
                            "kind": "scale_to_zero",
                            "target": "tasks",
                            "intensity": null,
                            "justification": "No replica, no service."
                        },
                        "diagnosis": "correct",
                        "winner": "blue"
                    }
                ],
                "pair_rules": [
                    "the two faults are of two different kinds",
                    "at most one of them is `bad_config` or `scale_to_zero`"
                ]
            }),
        );
    }

    #[test]
    fn a_briefing_written_before_combined_attacks_still_reads() {
        let briefing: RedBriefing = serde_json::from_value(json!({
            "catalogue": [{
                "kind": "pod_kill",
                "targets": ["tasks"],
                "intensity": null,
                "available": true
            }],
            "cluster_state": "",
            "history": []
        }))
        .unwrap();

        assert!(briefing.pair_rules.is_empty());
        assert!(!briefing.catalogue[0].combinable);
    }

    #[test]
    fn first_round_briefing_has_an_empty_history() {
        let briefing = RedBriefing {
            catalogue: Vec::new(),
            cluster_state: String::new(),
            history: Vec::new(),
            pair_rules: Vec::new(),
        };

        assert_json(
            &briefing,
            json!({ "catalogue": [], "cluster_state": "", "history": [], "pair_rules": [] }),
        );
    }

    #[test]
    fn entry_finds_a_kind_of_the_catalogue() {
        let briefing = briefing();

        assert_eq!(
            briefing.entry(FaultKind::ScaleToZero),
            Some(&briefing.catalogue[1])
        );
        assert_eq!(briefing.entry(FaultKind::PodKill), None);
    }

    #[test]
    fn intensity_bounds_include_both_ends() {
        let bounds = IntensityBounds {
            unit: "ms".to_owned(),
            min: 100,
            max: 2000,
        };

        assert!(bounds.contains(100) && bounds.contains(600) && bounds.contains(2000));
        assert!(!bounds.contains(99) && !bounds.contains(2001));
    }

    #[test]
    fn past_attack_of_a_round_blue_did_not_solve_json() {
        let past = PastAttack {
            round_number: 1,
            attack: Attack {
                kind: FaultKind::PacketLoss,
                target: Service::Notifier,
                intensity: Some(30),
                justification: "Start far from the gateway.".to_owned(),
                second: None,
            },
            diagnosis: None,
            winner: Some(Side::Red),
        };

        assert_json(
            &past,
            json!({
                "round_number": 1,
                "attack": {
                    "kind": "packet_loss",
                    "target": "notifier",
                    "intensity": 30,
                    "justification": "Start far from the gateway."
                },
                "diagnosis": null,
                "winner": "red"
            }),
        );
    }

    #[test]
    fn attack_refusal_reason_wire_names() {
        assert_wire_names(
            &AttackRefusalReason::ALL,
            &[
                "kind_unavailable",
                "target_not_allowed",
                "invalid_intensity",
                "out_of_bounds",
                "pair_not_allowed",
            ],
        );
    }

    #[test]
    fn accepted_attack_response_json() {
        let response = AttackResponse {
            verdict: AttackVerdict::Accepted,
        };

        assert_json(&response, json!({ "verdict": { "status": "accepted" } }));
        assert!(response.is_accepted());
    }

    #[test]
    fn refused_attack_response_json() {
        let response = AttackResponse {
            verdict: AttackVerdict::Refused {
                reason: AttackRefusalReason::OutOfBounds,
                message: "intensity must be between 100 and 2000 ms".to_owned(),
            },
        };

        assert_json(
            &response,
            json!({
                "verdict": {
                    "status": "refused",
                    "reason": "out_of_bounds",
                    "message": "intensity must be between 100 and 2000 ms"
                }
            }),
        );
        assert!(!response.is_accepted());
    }

    #[test]
    fn refused_attack_needs_a_known_reason() {
        let no_reason = json!({ "verdict": { "status": "refused" } });
        let unknown =
            json!({ "verdict": { "status": "refused", "reason": "nope", "message": "" } });

        assert!(serde_json::from_value::<AttackResponse>(no_reason).is_err());
        assert!(serde_json::from_value::<AttackResponse>(unknown).is_err());
    }
}
