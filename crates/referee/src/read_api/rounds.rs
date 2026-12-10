//! A stored round as the read API describes it.
//!
//! [`RoundRecord`] is what the referee stored about one round; its
//! [`summary`](RoundRecord::summary) is the [`RoundSummary`] of the contract:
//! how the round ended, Red's attack, the two durations, Blue's diagnoses,
//! the scoring facts and the usage.
//!
//! # How a round ended
//!
//! The outcome is not stored: it follows from what is
//! ([`RoundRecord::outcome`]), because the state machine gives each of its
//! six ways to reach `finished` a different winner, or a different record.
//! A round the operator stopped is marked so (`rounds.stopped`, migration
//! `0005`); the others follow from their attack, their winner and their
//! diagnoses:
//!
//! | Stopped | Attack recorded | Winner | Correct diagnosis | Outcome |
//! | --- | --- | --- | --- | --- |
//! | yes | | none | | `stopped` |
//! | no | no | none | | `open_timed_out` |
//! | no | no | Blue | | `attack_timed_out` |
//! | no | yes | Blue | | `recovered` |
//! | no | yes | Red | yes | `recovering_timed_out` |
//! | no | yes | Red | no | `in_progress_timed_out` |
//!
//! # The facts of the scoring
//!
//! [`ScoringFacts`] are what the scoring engine decided: stored with the
//! end of a finished round, scored live from the events of a round being
//! played ([`live_facts`]).
//!
//! # Secrecy
//!
//! The loader reads Red's attack only for a finished round, and the summary
//! is [redacted](RoundSummary::redacted): the answer sheet of a round being
//! played never leaves the database. Its live facts (the detection, the
//! useless actions) are live values of the contract, like its score: for
//! spectators, as the live stream, which no agent reaches.

use chrono::TimeDelta;
use common::read_api::{RoundOutcome, RoundPlayers, RoundSummary, UsageBySide};
use common::{Attack, DiagnosisOutcome, Event, GradedDiagnosis, Phase, Round, Side, Timestamp};

use crate::scoring::{score_round, RoundScore, ScoringRules};

/// What the scoring engine decided about a round, as the read API serves it.
///
/// Without a scoring (a tournament recorded without rules) a round has the
/// default: not detected, no judgement on the attack, no useless action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScoringFacts {
    /// From the attack being applied to the detection, in milliseconds.
    pub detection_ms: Option<u64>,
    /// Whether the attack degraded the target.
    pub attack_effective: Option<bool>,
    /// Blue's actions counted as useless.
    pub useless_actions: u32,
}

/// What the referee stored about one round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundRecord {
    /// The round.
    pub round: Round,
    /// Red's attack. The loaders read it for finished rounds only, so it is
    /// `None` while the round is played, and for a round that ended before
    /// an attack was applied.
    pub attack: Option<Attack>,
    /// Whether the round ended because the operator stopped its tournament
    /// while it was played (`rounds.stopped`).
    pub stopped: bool,
    /// When the attack was applied, which is when the round entered
    /// `in_progress`: where both durations of the round start. Known for the
    /// rounds whose attack was read.
    pub attacked_at: Option<Timestamp>,
    /// Blue's graded diagnoses, first attempt first.
    pub diagnoses: Vec<GradedDiagnosis>,
    /// The model calls made for the round.
    pub usage: UsageBySide,
    /// What the scoring engine decided.
    pub scoring: ScoringFacts,
    /// Who played each side, as recorded when the round was opened; `None`
    /// for a round stored before the referee recorded it.
    pub players: Option<RoundPlayers>,
}

impl RoundRecord {
    /// A round with nothing recorded but itself.
    #[must_use]
    pub fn new(round: Round) -> Self {
        Self {
            round,
            attack: None,
            stopped: false,
            attacked_at: None,
            diagnoses: Vec::new(),
            usage: UsageBySide::default(),
            scoring: ScoringFacts::default(),
            players: None,
        }
    }

    /// How the round ended; `None` until it is finished. See the table of
    /// the module.
    ///
    /// Two records the state machine never writes get the closest outcome:
    /// a winner without an attack is a forfeit (`attack_timed_out`), and an
    /// attack without a winner is read like a win of Red.
    #[must_use]
    pub fn outcome(&self) -> Option<RoundOutcome> {
        if self.round.phase != Phase::Finished {
            return None;
        }
        if self.stopped {
            return Some(RoundOutcome::Stopped);
        }
        let diagnosed = self
            .diagnoses
            .iter()
            .any(|graded| graded.outcome == DiagnosisOutcome::Correct);

        Some(match (self.attack.is_some(), self.round.winner) {
            (false, None) => RoundOutcome::OpenTimedOut,
            (false, Some(_)) => RoundOutcome::AttackTimedOut,
            (true, Some(Side::Blue)) if diagnosed => RoundOutcome::Recovered,
            (true, Some(Side::Blue)) => RoundOutcome::Parried,
            (true, _) if diagnosed => RoundOutcome::RecoveringTimedOut,
            (true, _) => RoundOutcome::InProgressTimedOut,
        })
    }

    /// The time to recovery, in milliseconds: from the attack being applied
    /// to the end of the round, for a `recovered` round only.
    #[must_use]
    pub fn recovery_ms(&self) -> Option<u64> {
        if self.outcome() != Some(RoundOutcome::Recovered) {
            return None;
        }
        let elapsed: TimeDelta = self.round.finished_at? - self.attacked_at?;
        u64::try_from(elapsed.num_milliseconds()).ok()
    }

    /// Red's time to attack, in milliseconds: from the opening of the round
    /// to the attack being applied.
    #[must_use]
    pub fn attack_ms(&self) -> Option<u64> {
        let elapsed: TimeDelta = self.attacked_at? - self.round.opened_at;
        u64::try_from(elapsed.num_milliseconds()).ok()
    }

    /// Blue's time on the round, in milliseconds: from the attack being
    /// applied to the end of the round, whoever won.
    #[must_use]
    pub fn defence_ms(&self) -> Option<u64> {
        let elapsed: TimeDelta = self.round.finished_at? - self.attacked_at?;
        u64::try_from(elapsed.num_milliseconds()).ok()
    }

    /// The round as the read API serves it: [redacted](RoundSummary::redacted),
    /// so nothing of the answer sheet of a round being played is in it.
    #[must_use]
    pub fn summary(&self) -> RoundSummary {
        let finished = self.round.phase == Phase::Finished;

        RoundSummary {
            round: self.round.clone(),
            outcome: self.outcome(),
            attack: self.attack.clone().filter(|_| finished),
            attack_effective: self.scoring.attack_effective,
            detection_ms: self.scoring.detection_ms,
            recovery_ms: self.recovery_ms(),
            diagnoses: self.diagnoses.clone(),
            useless_actions: self.scoring.useless_actions,
            usage: self.usage,
            players: self.players.clone(),
            attack_ms: self.attack_ms(),
            defence_ms: self.defence_ms(),
        }
        .redacted()
    }

    /// Whether the round counts in the statistics of the contract: finished,
    /// with an attack applied, played to its end
    /// ([`RoundOutcome::counts`]).
    #[must_use]
    pub fn counts(&self) -> bool {
        self.outcome().is_some_and(RoundOutcome::counts)
    }

    /// Whether the round is resolved: it ended as `recovered`.
    #[must_use]
    pub fn is_resolved(&self) -> bool {
        self.outcome().is_some_and(RoundOutcome::is_resolved)
    }
}

/// The scoring of a round from its stored events, with the rules of its
/// tournament, as the engine scored it live; `None` for a tournament without
/// rules.
#[must_use]
pub fn score(events: &[Event], rules: Option<&ScoringRules>) -> Option<RoundScore> {
    rules.map(|rules| score_round(events, None, rules))
}

/// The facts of a round being played, from the scoring of its events so
/// far: the detection and the useless actions until now. Whether the attack
/// is effective is only known at the end, and secret until then.
#[must_use]
pub fn live_facts(scored: Option<&RoundScore>) -> ScoringFacts {
    scored.map_or_else(ScoringFacts::default, |scored| ScoringFacts {
        detection_ms: scored.detection_ms,
        attack_effective: None,
        useless_actions: scored.useless_actions(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use common::read_api::RoundOutcome;
    use common::{
        Attack, Diagnosis, DiagnosisOutcome, FaultKind, GradedDiagnosis, Phase, Round, RoundId,
        Score, Service, Side, Timestamp, TournamentId,
    };
    use sqlx::types::Uuid;

    use super::{RoundRecord, ScoringFacts};

    pub(crate) fn at(rfc_3339: &str) -> Timestamp {
        rfc_3339.parse().unwrap()
    }

    pub(crate) fn attack() -> Attack {
        Attack {
            kind: FaultKind::PacketLoss,
            target: Service::Notifier,
            intensity: Some(30),
            justification: "Blue often blames the wrong service.".to_owned(),
            second: None,
        }
    }

    pub(crate) fn graded(attempt: u8, outcome: DiagnosisOutcome) -> GradedDiagnosis {
        GradedDiagnosis {
            diagnosis: Diagnosis {
                service: Service::Notifier,
                kind: FaultKind::PacketLoss,
            },
            outcome,
            attempt,
            attempts_left: 3 - attempt,
        }
    }

    /// Round `number` of tournament 1, opened at 14:45, finished at 14:55
    /// with `winner` when `phase` is `finished`.
    pub(crate) fn round(number: u32, phase: Phase, winner: Option<Side>) -> Round {
        let finished = phase == Phase::Finished;
        Round {
            id: RoundId(Uuid::from_u128(u128::from(number))),
            tournament_id: TournamentId(Uuid::from_u128(1000)),
            number,
            phase,
            score: Score { red: 10, blue: 40 },
            winner: winner.filter(|_| finished),
            opened_at: at("2026-12-07T14:45:00Z"),
            finished_at: finished.then(|| at("2026-12-07T14:55:00Z")),
        }
    }

    /// A finished round with an attack applied at 14:46 and these diagnoses.
    pub(crate) fn attacked(winner: Side, diagnoses: Vec<GradedDiagnosis>) -> RoundRecord {
        RoundRecord {
            attack: Some(attack()),
            attacked_at: Some(at("2026-12-07T14:46:00Z")),
            diagnoses,
            ..RoundRecord::new(round(1, Phase::Finished, Some(winner)))
        }
    }

    #[test]
    fn the_outcome_follows_from_the_attack_the_winner_and_the_diagnoses() {
        let correct = vec![graded(1, DiagnosisOutcome::Correct)];
        let wrong = vec![graded(1, DiagnosisOutcome::Wrong)];
        let cases = [
            (
                RoundRecord::new(round(1, Phase::Finished, None)),
                RoundOutcome::OpenTimedOut,
            ),
            (
                RoundRecord::new(round(1, Phase::Finished, Some(Side::Blue))),
                RoundOutcome::AttackTimedOut,
            ),
            (
                attacked(Side::Blue, correct.clone()),
                RoundOutcome::Recovered,
            ),
            (
                attacked(Side::Red, correct),
                RoundOutcome::RecoveringTimedOut,
            ),
            (attacked(Side::Red, wrong), RoundOutcome::InProgressTimedOut),
            (
                attacked(Side::Red, Vec::new()),
                RoundOutcome::InProgressTimedOut,
            ),
        ];

        for (record, outcome) in cases {
            assert_eq!(record.outcome(), Some(outcome), "{record:?}");
        }
    }

    #[test]
    fn a_stopped_round_is_stopped_whatever_it_reached_and_counts_for_nothing() {
        let mut in_progress = attacked(Side::Red, vec![graded(1, DiagnosisOutcome::Wrong)]);
        in_progress.round.winner = None;
        let in_attack = RoundRecord::new(round(1, Phase::Finished, None));
        let recovering = RoundRecord {
            round: round(1, Phase::Finished, None),
            ..attacked(Side::Blue, vec![graded(1, DiagnosisOutcome::Correct)])
        };

        for record in [in_progress, in_attack, recovering] {
            let stopped = RoundRecord {
                stopped: true,
                ..record
            };

            assert_eq!(
                stopped.outcome(),
                Some(RoundOutcome::Stopped),
                "{stopped:?}"
            );
            assert!(!stopped.counts());
            assert!(!stopped.is_resolved());
            assert_eq!(stopped.recovery_ms(), None);
            // Its answer sheet is served once it is over, like any other.
            assert_eq!(stopped.summary().attack, stopped.attack);
        }
    }

    #[test]
    fn a_round_being_played_has_no_outcome() {
        for phase in [
            Phase::Open,
            Phase::Attack,
            Phase::InProgress,
            Phase::Recovering,
        ] {
            let record = RoundRecord {
                diagnoses: vec![graded(1, DiagnosisOutcome::Correct)],
                ..RoundRecord::new(round(1, phase, None))
            };

            assert_eq!(record.outcome(), None, "{phase:?}");
            assert!(!record.counts());
            assert!(!record.is_resolved());
        }
    }

    #[test]
    fn records_the_state_machine_never_writes_get_the_closest_outcome() {
        let red_without_attack = RoundRecord::new(round(1, Phase::Finished, Some(Side::Red)));
        let attack_without_winner = RoundRecord {
            round: round(1, Phase::Finished, None),
            ..attacked(Side::Red, Vec::new())
        };

        assert_eq!(
            red_without_attack.outcome(),
            Some(RoundOutcome::AttackTimedOut)
        );
        assert_eq!(
            attack_without_winner.outcome(),
            Some(RoundOutcome::InProgressTimedOut)
        );
    }

    #[test]
    fn only_finished_rounds_with_an_attack_count_and_only_recovered_ones_are_resolved() {
        let forfeit = RoundRecord::new(round(1, Phase::Finished, Some(Side::Blue)));
        let lost = attacked(Side::Red, Vec::new());
        let won = attacked(Side::Blue, vec![graded(1, DiagnosisOutcome::Correct)]);

        assert!(!forfeit.counts());
        assert!(lost.counts() && !lost.is_resolved());
        assert!(won.counts() && won.is_resolved());
    }

    #[test]
    fn recovery_runs_from_the_attack_to_the_end_of_a_recovered_round() {
        let won = attacked(Side::Blue, vec![graded(1, DiagnosisOutcome::Correct)]);
        let lost = attacked(Side::Red, vec![graded(1, DiagnosisOutcome::Correct)]);
        let unknown_attack_time = RoundRecord {
            attacked_at: None,
            ..won.clone()
        };
        let attack_after_the_end = RoundRecord {
            attacked_at: Some(at("2026-12-07T15:00:00Z")),
            ..won.clone()
        };

        assert_eq!(won.recovery_ms(), Some(9 * 60 * 1000));
        assert_eq!(lost.recovery_ms(), None);
        assert_eq!(unknown_attack_time.recovery_ms(), None);
        assert_eq!(attack_after_the_end.recovery_ms(), None);
    }

    #[test]
    fn the_summary_of_a_finished_round_carries_everything() {
        let record = RoundRecord {
            scoring: ScoringFacts {
                detection_ms: Some(37_000),
                attack_effective: Some(true),
                useless_actions: 2,
            },
            ..attacked(Side::Blue, vec![graded(1, DiagnosisOutcome::Correct)])
        };

        let summary = record.summary();

        assert_eq!(summary.round, record.round);
        assert_eq!(summary.outcome, Some(RoundOutcome::Recovered));
        assert_eq!(summary.attack, Some(attack()));
        assert_eq!(summary.attack_effective, Some(true));
        assert_eq!(summary.detection_ms, Some(37_000));
        assert_eq!(summary.recovery_ms, Some(540_000));
        assert_eq!(summary.diagnoses, record.diagnoses);
        assert_eq!(summary.useless_actions, 2);
        assert!(summary.keeps_the_secret());
    }

    #[test]
    fn the_summary_of_a_round_being_played_keeps_the_answer_sheet_secret() {
        // A record that holds an attack by mistake: the summary still keeps
        // the secret.
        let record = RoundRecord {
            round: round(1, Phase::InProgress, None),
            scoring: ScoringFacts {
                detection_ms: Some(12_000),
                attack_effective: Some(true),
                useless_actions: 1,
            },
            ..attacked(Side::Red, vec![graded(1, DiagnosisOutcome::Partial)])
        };

        let summary = record.summary();

        assert!(summary.keeps_the_secret());
        assert_eq!(summary.attack, None);
        assert_eq!(summary.outcome, None);
        assert_eq!(summary.attack_effective, None);
        assert_eq!(summary.recovery_ms, None);
        // What Blue did is not a secret.
        assert_eq!(summary.diagnoses, record.diagnoses);
        assert_eq!(summary.detection_ms, Some(12_000));
        assert_eq!(summary.useless_actions, 1);
        let json = serde_json::to_string(&summary).unwrap();
        assert!(!json.contains("Blue often blames"), "{json}");
    }

    #[test]
    fn without_rules_a_round_is_not_scored_and_has_no_live_fact() {
        let rules = crate::scoring::ScoringRules::standard();

        assert_eq!(super::score(&[], None), None);
        assert!(super::score(&[], Some(&rules)).is_some());
        assert_eq!(super::live_facts(None), ScoringFacts::default());
    }

    #[test]
    fn the_live_facts_are_the_detection_and_the_useless_actions_so_far() {
        let useless = common::ToolCallId(Uuid::from_u128(5));
        let scored = crate::scoring::RoundScore {
            score: Score { red: 3, blue: 20 },
            lines: Vec::new(),
            steps: Vec::new(),
            outcome: None,
            attack_applied_at: Some(at("2026-12-07T14:46:00Z")),
            detected_at: Some(at("2026-12-07T14:46:30Z")),
            detection_ms: Some(30_000),
            recovery_ms: None,
            breached_ms: 12_000,
            attack_effective: Some(true),
            useless_calls: vec![useless, useless],
            ignored: Vec::new(),
        };

        assert_eq!(
            super::live_facts(Some(&scored)),
            ScoringFacts {
                detection_ms: Some(30_000),
                // Known before the end once it is true, but secret until
                // then.
                attack_effective: None,
                useless_actions: 2,
            }
        );
    }
}
