//! A round as the read API describes it: how it ended and what it measured.

use serde::{Deserialize, Serialize};

use super::{RoundPlayers, UsageBySide};
use crate::wire::wire_names;
use crate::{Attack, DiagnosisOutcome, GradedDiagnosis, Phase, Round};

/// How a round ended.
///
/// In JSON each outcome is its snake_case name. The six values are the six
/// ways the referee's round state machine reaches `finished`:
///
/// | JSON | The round ended because | Winner |
/// | --- | --- | --- |
/// | `"recovered"` | the SLOs came back to green after a correct diagnosis | Blue |
/// | `"open_timed_out"` | the target was not calm in time; no attack was applied | none |
/// | `"attack_timed_out"` | Red applied no attack in time | Blue |
/// | `"in_progress_timed_out"` | Blue gave no correct diagnosis in time | Red |
/// | `"recovering_timed_out"` | the diagnosis was correct but the SLOs stayed red | Red |
/// | `"stopped"` | the operator stopped the tournament while the round was played | none |
///
/// The winner column is the referee's rule and travels in
/// [`Round::winner`]; it is repeated here for readers only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RoundOutcome {
    /// The fault was diagnosed, lifted, and the SLOs came back to green.
    Recovered,
    /// The round never got past `open`.
    OpenTimedOut,
    /// The round never got past `attack`.
    AttackTimedOut,
    /// The round timed out while the fault was active.
    InProgressTimedOut,
    /// The round timed out while waiting for the SLOs to turn green.
    RecoveringTimedOut,
    /// The round was cut short, in whatever phase it was: the operator
    /// stopped its tournament (`POST /api/tournaments/{id}/stop`). Its fault,
    /// if it had one, was removed like the fault of any other round.
    Stopped,
    /// The preventive defences absorbed the fault: the SLOs stayed green
    /// after the attack. Blue wins.
    Parried,
}

wire_names!(RoundOutcome as "round outcome" {
    Recovered => "recovered",
    OpenTimedOut => "open_timed_out",
    AttackTimedOut => "attack_timed_out",
    InProgressTimedOut => "in_progress_timed_out",
    RecoveringTimedOut => "recovering_timed_out",
    Stopped => "stopped",
    Parried => "parried",
});

impl RoundOutcome {
    /// Whether the round is **resolved**: the one word every "resolved
    /// rounds" and "resolution rate" of the API is built on. Only
    /// [`RoundOutcome::Recovered`] is.
    #[must_use]
    pub const fn is_resolved(self) -> bool {
        matches!(self, Self::Recovered)
    }

    /// Whether a round that ended this way counts in the statistics: an
    /// attack was applied and the round was played to its end, so its
    /// outcome says how Blue did against the fault. That is `recovered`,
    /// `in_progress_timed_out`, `recovering_timed_out` and `parried`. The two timeouts
    /// that precede the fault have nothing to measure, and a `stopped` round
    /// was cut short, whatever it had reached.
    #[must_use]
    pub const fn counts(self) -> bool {
        matches!(
            self,
            Self::Recovered | Self::InProgressTimedOut | Self::RecoveringTimedOut | Self::Parried
        )
    }
}

/// One round with what the referee measured in it: a row of the Results and
/// Usage tables, a cell of the rounds strip, the header of a replay.
///
/// # Secrecy
///
/// Red's answer sheet is served only once the round is finished. **While
/// `round.phase` is not `finished`, `attack`, `outcome` and
/// `attack_effective` are `null`**, whatever the referee already knows; the
/// other fields are live values that only become final with the round.
/// [`RoundSummary::redacted`] enforces it and
/// [`RoundSummary::keeps_the_secret`] checks it.
///
/// # Durations
///
/// Both durations start when the attack is applied, which is when the round
/// enters `in_progress`.
///
/// ```json
/// {
///   "round": { "id": "0193a0c2-...", "number": 5, "phase": "finished", "winner": "red", "...": "..." },
///   "outcome": "in_progress_timed_out",
///   "attack": { "kind": "packet_loss", "target": "notifier", "intensity": 30, "justification": "..." },
///   "attack_effective": true,
///   "detection_ms": 37000,
///   "recovery_ms": null,
///   "diagnoses": [],
///   "useless_actions": 1,
///   "usage": { "red": { "...": "..." }, "blue": { "...": "..." }, "total": { "...": "..." } },
///   "players": { "red": { "kind": "ai", "...": "..." }, "blue": { "kind": "ai", "...": "..." } },
///   "attack_ms": 64000,
///   "defence_ms": 300000
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RoundSummary {
    /// The round: its number, phase, score, winner and times.
    pub round: Round,
    /// How the round ended. `null` until it is finished.
    pub outcome: Option<RoundOutcome>,
    /// Red's attack. `null` until the round is finished, and for a round
    /// that ended before an attack was applied.
    pub attack: Option<Attack>,
    /// Whether the fault degraded the target, as the referee's scoring
    /// engine judged it ("attacks without effect" are the `false` ones).
    /// `null` until the round is finished, and without an attack.
    pub attack_effective: Option<bool>,
    /// Detection time, in milliseconds: from the attack being applied to the
    /// instant the scoring engine counts the fault as detected by Blue; for
    /// a combined attack, the instant both faults are. `null` when Blue has
    /// not detected it, or never did.
    pub detection_ms: Option<u64>,
    /// Time to recovery, in milliseconds: from the attack being applied to
    /// the end of the round. `null` unless the outcome is `recovered`.
    pub recovery_ms: Option<u64>,
    /// Blue's graded diagnoses, in the order they were declared. At most
    /// three. A combined attack needs one `correct` per fault.
    pub diagnoses: Vec<GradedDiagnosis>,
    /// Blue's actions the scoring engine counted as useless.
    pub useless_actions: u32,
    /// The model calls made for the round.
    pub usage: UsageBySide,
    /// Who played each side of the round, as the referee recorded it when
    /// it opened the round: in a tournament that
    /// [alternates roles](super::TournamentConfig::alternate_roles), the two
    /// models swap sides every round. `null` for a round recorded before the
    /// referee kept it; its players are then those of the configuration
    /// ([`TournamentConfig::players_in_round`](super::TournamentConfig::players_in_round)).
    pub players: Option<RoundPlayers>,
    /// Red's time to attack, in milliseconds: from the opening of the round
    /// to the attack being applied. `null` without an attack, and for a
    /// round recorded before the referee served it.
    #[serde(default)]
    pub attack_ms: Option<u64>,
    /// Blue's time on the round, in milliseconds: from the attack being
    /// applied to the end of the round, whoever won. `null` until the round
    /// is finished, and without an attack.
    #[serde(default)]
    pub defence_ms: Option<u64>,
}

impl RoundSummary {
    /// Whether the round is over, which is when its answer sheet may be
    /// served.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.round.phase == Phase::Finished
    }

    /// Whether Blue named every fault of the attack in a correct diagnosis:
    /// one for an attack of one fault, two for a combined attack. While the
    /// attack is not served (the round is not finished), one correct
    /// diagnosis is enough.
    #[must_use]
    pub fn is_diagnosed(&self) -> bool {
        let correct = self
            .diagnoses
            .iter()
            .filter(|graded| graded.outcome == DiagnosisOutcome::Correct)
            .count();
        let faults = self
            .attack
            .as_ref()
            .map_or(1, |attack| attack.faults().len());
        correct >= faults
    }

    /// The summary as the read API may serve it: unchanged when the round is
    /// finished, without what gives the answer sheet away otherwise.
    #[must_use]
    pub fn redacted(mut self) -> Self {
        if !self.is_finished() {
            self.outcome = None;
            self.attack = None;
            self.attack_effective = None;
        }
        self
    }

    /// Whether the summary respects the secrecy rule of this type.
    #[must_use]
    pub fn keeps_the_secret(&self) -> bool {
        self.is_finished()
            || (self.outcome.is_none() && self.attack.is_none() && self.attack_effective.is_none())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{RoundOutcome, RoundSummary};
    use crate::read_api::samples;
    use crate::testing::{assert_json, assert_wire_names, ROUND_ID, TOURNAMENT_ID};
    use crate::{Phase, Side};

    #[test]
    fn outcome_wire_names() {
        assert_wire_names(
            &RoundOutcome::ALL,
            &[
                "recovered",
                "open_timed_out",
                "attack_timed_out",
                "in_progress_timed_out",
                "recovering_timed_out",
                "stopped",
                "parried",
            ],
        );
    }

    #[test]
    fn only_a_recovered_round_is_resolved() {
        let resolved: Vec<RoundOutcome> = RoundOutcome::ALL
            .into_iter()
            .filter(|outcome| outcome.is_resolved())
            .collect();

        assert_eq!(resolved, [RoundOutcome::Recovered]);
    }

    #[test]
    fn rounds_that_ended_before_the_fault_or_were_stopped_count_for_nothing() {
        let without: Vec<RoundOutcome> = RoundOutcome::ALL
            .into_iter()
            .filter(|outcome| !outcome.counts())
            .collect();

        assert_eq!(
            without,
            [
                RoundOutcome::OpenTimedOut,
                RoundOutcome::AttackTimedOut,
                RoundOutcome::Stopped
            ]
        );
    }

    #[test]
    fn running_round_json() {
        let running = samples::running_round();
        let usage = serde_json::to_value(running.usage).unwrap();
        let players = json!({
            "red": { "kind": "ai", "model": "claude-sonnet-5-5", "connection": "api_credits" },
            "blue": { "kind": "ai", "model": "claude-opus-5-5", "connection": "api_credits" }
        });

        assert_json(
            &running,
            json!({
                "round": {
                    "id": ROUND_ID,
                    "tournament_id": TOURNAMENT_ID,
                    "number": 3,
                    "phase": "in_progress",
                    "score": { "red": 15, "blue": 10 },
                    "winner": null,
                    "opened_at": "2026-12-07T15:05:00Z",
                    "finished_at": null
                },
                "outcome": null,
                "attack": null,
                "attack_effective": null,
                "detection_ms": 37_000,
                "recovery_ms": null,
                "diagnoses": [],
                "useless_actions": 0,
                "usage": usage,
                "players": players,
                "attack_ms": null,
                "defence_ms": null
            }),
        );
    }

    #[test]
    fn finished_round_json() {
        let lost = samples::lost_round();
        let usage = serde_json::to_value(lost.usage).unwrap();
        let players = serde_json::to_value(&lost.players).unwrap();

        assert_json(
            &lost,
            json!({
                "round": {
                    "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d12",
                    "tournament_id": TOURNAMENT_ID,
                    "number": 2,
                    "phase": "finished",
                    "score": { "red": 135, "blue": 40 },
                    "winner": "red",
                    "opened_at": "2026-12-07T14:52:00Z",
                    "finished_at": "2026-12-07T14:58:04Z"
                },
                "outcome": "in_progress_timed_out",
                "attack": {
                    "kind": "packet_loss",
                    "target": "notifier",
                    "intensity": 30,
                    "justification": "Blue often blames the wrong service."
                },
                "attack_effective": true,
                "detection_ms": 37_000,
                "recovery_ms": null,
                "diagnoses": [
                    {
                        "diagnosis": { "service": "tasks", "kind": "packet_loss" },
                        "outcome": "partial",
                        "attempt": 1,
                        "attempts_left": 2
                    },
                    {
                        "diagnosis": { "service": "tasks", "kind": "network_latency" },
                        "outcome": "wrong",
                        "attempt": 2,
                        "attempts_left": 1
                    }
                ],
                "useless_actions": 1,
                "usage": usage,
                "players": players,
                "attack_ms": null,
                "defence_ms": null
            }),
        );
    }

    #[test]
    fn optional_fields_may_be_omitted_on_input() {
        let running = samples::running_round();
        let mut json = serde_json::to_value(&running).unwrap();
        let object = json.as_object_mut().unwrap();
        for field in [
            "outcome",
            "attack",
            "attack_effective",
            "detection_ms",
            "recovery_ms",
        ] {
            object.remove(field);
        }
        object.insert("detection_ms".to_owned(), json!(37_000));

        assert_eq!(
            serde_json::from_value::<RoundSummary>(json).unwrap(),
            running
        );
    }

    #[test]
    fn a_round_is_diagnosed_by_one_correct_diagnosis() {
        assert!(samples::won_round().is_diagnosed());
        assert!(!samples::lost_round().is_diagnosed());
        assert!(!samples::running_round().is_diagnosed());
    }

    #[test]
    fn the_answer_sheet_of_a_running_round_is_removed() {
        let leaking = RoundSummary {
            round: samples::running_round().round,
            ..samples::lost_round()
        };
        assert!(leaking.attack.is_some());
        assert!(!leaking.keeps_the_secret());

        let served = leaking.clone().redacted();

        assert!(served.keeps_the_secret());
        assert_eq!(served.outcome, None);
        assert_eq!(served.attack, None);
        assert_eq!(served.attack_effective, None);
        // What Blue did is not a secret.
        assert_eq!(served.diagnoses, leaking.diagnoses);
        assert_eq!(served.detection_ms, leaking.detection_ms);
        assert_eq!(served.usage, leaking.usage);
        assert_eq!(served.round, leaking.round);
    }

    #[test]
    fn the_secret_is_kept_in_every_phase_but_finished() {
        for phase in Phase::ALL {
            let mut summary = samples::lost_round();
            summary.round.phase = phase;

            let served = summary.clone().redacted();

            assert!(served.keeps_the_secret());
            assert_eq!(served.attack.is_some(), phase == Phase::Finished);
            assert_eq!(summary.keeps_the_secret(), phase == Phase::Finished);
        }
    }

    #[test]
    fn a_finished_round_is_served_unchanged() {
        let lost = samples::lost_round();

        assert!(lost.is_finished());
        assert!(lost.keeps_the_secret());
        assert_eq!(lost.clone().redacted(), lost);
        assert_eq!(lost.round.winner, Some(Side::Red));
    }
}
