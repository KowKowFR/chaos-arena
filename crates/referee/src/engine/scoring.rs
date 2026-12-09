//! Scoring: how the engine counts the points of the round it plays.
//!
//! The scoring itself is [`crate::scoring`]: a pure function of the round's
//! timeline, every event of the round in stream order, read back from the
//! `events` table, which survives a restart. In it:
//!
//! | Moment | Event |
//! | --- | --- |
//! | The fault is applied, and Blue's clock starts | `red.attack`, then `round.phase` to `in_progress`, both at the instant of the attack |
//! | Each tool call and each diagnosis, with its time | `tool.call`, then `tool.result` when it was allowed (a graded diagnosis is a `declare` call whose result carries the grade) |
//! | Recovery starts: the correct diagnosis, the fault lifted | `round.phase` to `recovering` |
//! | Recovery ends | `round.phase` to `finished`, then `round.finished`; the outcome is passed as well |
//! | The SLOs, every 2 s from the opening of the round to its end | `slo.sample` |
//!
//! The engine asks [`Scoring`] at two moments:
//!
//! - **While the round is played**, after each SLO sample it publishes and
//!   after each diagnosis: the score so far ([`Scoring::live_score`]). When
//!   it changed, the engine records it in the round (`rounds.red_score`,
//!   `rounds.blue_score`) and publishes `score.updated` with the round score
//!   and the total of the tournament, this round included. A tool call
//!   recorded by another path counts from the next sample, 2 s later at most.
//! - **When the round finishes**, before the end is published: the final
//!   score ([`Scoring::final_score`]). The timeline does not hold the end
//!   yet; the round (its end and its winner) and the outcome of the state
//!   machine say it. The engine records the final score with the facts the
//!   results are built on ([`RoundFacts`]), then publishes `round.phase` to
//!   `finished`, `score.updated` and `round.finished`, in that order.
//!
//! A tournament is scored with the rules it was created with, which are
//! recorded with it ([`Scoring::rules`]): a referee that restarts scores the
//! rest of the tournament with them, whatever its configuration says now.
//!
//! The agents never see a score before the end of its round: see
//! [`Snapshot::current`](super::Snapshot::current).

use common::{Event, EventPayload, PhaseChange, Round, Score};

use super::store::RoundFacts;
use crate::round::Outcome;
use crate::scoring::{score_round, ScoringRules};

/// How the points of a round are counted.
pub trait Scoring: Send + Sync {
    /// The rules this scoring counts with, recorded with every tournament it
    /// scores; `None` when nothing is counted.
    fn rules(&self) -> Option<&ScoringRules>;

    /// The points of `round` so far, while it is played. `timeline` holds
    /// every event of the round, oldest first.
    fn live_score(&self, round: &Round, timeline: &[Event]) -> Score;

    /// The final score of `round`, which just finished with `outcome`, and
    /// the facts recorded with it. `round` carries its end and its winner;
    /// `timeline` holds every event of the round but its end, which is
    /// published once the score is recorded.
    fn final_score(&self, round: &Round, outcome: Outcome, timeline: &[Event]) -> FinalScore;
}

/// The final score of a round, and what the scoring decided on the way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FinalScore {
    /// The points of both sides.
    pub score: Score,
    /// The facts the results are built on.
    pub facts: RoundFacts,
}

/// The scoring of the game: [`score_round`] with these rules.
impl Scoring for ScoringRules {
    fn rules(&self) -> Option<&ScoringRules> {
        Some(self)
    }

    fn live_score(&self, _round: &Round, timeline: &[Event]) -> Score {
        score_round(timeline, None, self).score
    }

    fn final_score(&self, round: &Round, outcome: Outcome, timeline: &[Event]) -> FinalScore {
        // The end the engine is about to publish, at the end of the round.
        // A timeline that already ends the round keeps its own end: this
        // one comes after it and is skipped.
        let mut events = timeline.to_vec();
        events.push(end_of(round, timeline));
        let scored = score_round(&events, Some(outcome), self);

        FinalScore {
            score: scored.score,
            facts: RoundFacts {
                detected_at: scored.detected_at,
                attack_effective: scored.attack_effective,
                useless_calls: scored.useless_calls,
            },
        }
    }
}

/// The `round.phase` event that ends `round`, after every event of
/// `timeline`: dated at the end of the round, or at the last event when the
/// round has no end yet.
fn end_of(round: &Round, timeline: &[Event]) -> Event {
    let seq = timeline
        .iter()
        .map(|event| event.seq)
        .max()
        .unwrap_or_default()
        .saturating_add(1);
    let at = round
        .finished_at
        .or_else(|| timeline.iter().map(|event| event.at).max())
        .unwrap_or(round.opened_at);

    Event {
        seq,
        at,
        round_id: round.id,
        payload: EventPayload::RoundPhase(PhaseChange {
            phase: common::Phase::Finished,
        }),
    }
}

/// Scoring as long as there is no scoring table: both sides get zero, and
/// no rules are recorded.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoScoring;

impl Scoring for NoScoring {
    fn rules(&self) -> Option<&ScoringRules> {
        None
    }

    fn live_score(&self, _round: &Round, _timeline: &[Event]) -> Score {
        Score::default()
    }

    fn final_score(&self, _round: &Round, _outcome: Outcome, _timeline: &[Event]) -> FinalScore {
        FinalScore::default()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use chrono::TimeDelta;
    use common::{
        Attack, Diagnosis, DiagnosisOutcome, Event, EventPayload, FaultKind, GradedDiagnosis,
        Phase, PhaseChange, Round, RoundId, Score, Service, Side, SloSample, Timestamp, ToolCall,
        ToolCallId, ToolName, ToolResult, ToolVerdict, TournamentId,
    };
    use serde_json::json;
    use sqlx::types::Uuid;

    use super::{end_of, FinalScore, NoScoring, Scoring};
    use crate::engine::store::RoundFacts;
    use crate::round::Outcome;
    use crate::scoring::{score_round, ScoringRules};

    fn start() -> Timestamp {
        "2026-12-07T14:45:00Z".parse().unwrap()
    }

    fn at(seconds: i64) -> Timestamp {
        start() + TimeDelta::seconds(seconds)
    }

    fn round(phase: Phase) -> Round {
        let finished = phase == Phase::Finished;
        Round {
            id: RoundId(Uuid::from_u128(1)),
            tournament_id: TournamentId(Uuid::from_u128(2)),
            number: 1,
            phase,
            score: Score::default(),
            winner: finished.then_some(Side::Blue),
            opened_at: start(),
            finished_at: finished.then(|| at(101)),
        }
    }

    fn sample(red: bool) -> EventPayload {
        EventPayload::SloSample(SloSample {
            gateway_error_rate: Some(if red { 0.2 } else { 0.0 }),
            gateway_latency_p95_ms: Some(69.0),
            service_latency_p95_ms: BTreeMap::new(),
        })
    }

    /// A round in `recovering`: `network_latency` on `notifier` applied at
    /// 10 s, red from 20 s, a useless restart of `tasks` at 31 s, the
    /// correct diagnosis at 61 s, green again from 80 s.
    fn timeline() -> Vec<Event> {
        let restart = ToolCallId(Uuid::from_u128(3));
        let declare = ToolCallId(Uuid::from_u128(4));
        let mut payloads: Vec<(i64, EventPayload)> = vec![
            (0, EventPayload::RoundOpened(round(Phase::Open))),
            (
                5,
                EventPayload::RoundPhase(PhaseChange {
                    phase: Phase::Attack,
                }),
            ),
            (
                10,
                EventPayload::RedAttack(Attack {
                    kind: FaultKind::NetworkLatency,
                    target: Service::Notifier,
                    intensity: Some(600),
                    justification: "test".to_owned(),
                    second: None,
                }),
            ),
            (
                10,
                EventPayload::RoundPhase(PhaseChange {
                    phase: Phase::InProgress,
                }),
            ),
            (
                31,
                EventPayload::ToolCall(ToolCall {
                    id: restart,
                    side: Side::Blue,
                    tool: ToolName::Restart,
                    args: json!({ "service": "tasks" }).as_object().cloned().unwrap(),
                    verdict: ToolVerdict::Allowed,
                }),
            ),
            (
                61,
                EventPayload::ToolCall(ToolCall {
                    id: declare,
                    side: Side::Blue,
                    tool: ToolName::Declare,
                    args: json!({ "service": "notifier", "kind": "network_latency" })
                        .as_object()
                        .cloned()
                        .unwrap(),
                    verdict: ToolVerdict::Allowed,
                }),
            ),
            (
                61,
                EventPayload::ToolResult(ToolResult {
                    call_id: declare,
                    output: "correct".to_owned(),
                    is_error: false,
                    diagnosis: Some(GradedDiagnosis {
                        diagnosis: Diagnosis {
                            service: Service::Notifier,
                            kind: FaultKind::NetworkLatency,
                        },
                        outcome: DiagnosisOutcome::Correct,
                        attempt: 1,
                        attempts_left: 2,
                    }),
                }),
            ),
            (
                61,
                EventPayload::RoundPhase(PhaseChange {
                    phase: Phase::Recovering,
                }),
            ),
        ];
        for second in (0..=100).step_by(2) {
            payloads.push((second, sample((20..80).contains(&second))));
        }
        payloads.sort_by_key(|(second, _)| *second);

        (1..)
            .zip(payloads)
            .map(|(seq, (second, payload))| Event {
                seq,
                at: at(second),
                round_id: round(Phase::Open).id,
                payload,
            })
            .collect()
    }

    #[test]
    fn the_live_score_is_the_score_of_the_events_so_far() {
        let rules = ScoringRules::standard();
        let events = timeline();

        for end in [1, 10, events.len()] {
            let so_far = &events[..end];
            assert_eq!(
                rules.live_score(&round(Phase::InProgress), so_far),
                score_round(so_far, None, &rules).score
            );
        }
        // The useless restart has cost Blue, the breach earned Red points.
        let live = rules.live_score(&round(Phase::Recovering), &events);
        assert_eq!(live, Score { red: 6, blue: 65 });
    }

    #[test]
    fn the_final_score_is_the_score_of_the_round_with_its_end() {
        let rules = ScoringRules::standard();
        let events = timeline();
        let finished = round(Phase::Finished);

        let FinalScore { score, facts } = rules.final_score(&finished, Outcome::Recovered, &events);

        // What a replay finds once the end is published.
        let mut published = events.clone();
        published.push(end_of(&finished, &events));
        let replayed = score_round(&published, None, &rules);
        assert_eq!(replayed.outcome, None);
        let replayed = score_round(&published, Some(Outcome::Recovered), &rules);
        assert_eq!(score, replayed.score);

        // Blue: useless -10, detection after 51 s (25), correct 50, back to
        // green after 91 s (31) = 96. Red: 41 s of breach = 6.
        assert_eq!(score, Score { red: 6, blue: 96 });
        assert_eq!(
            facts,
            RoundFacts {
                detected_at: Some(at(61)),
                attack_effective: Some(true),
                useless_calls: vec![ToolCallId(Uuid::from_u128(3))],
            }
        );
    }

    #[test]
    fn the_outcome_decides_the_end_of_the_score() {
        let rules = ScoringRules::standard();
        let events = timeline();
        let mut timed_out = round(Phase::Finished);
        timed_out.winner = Some(Side::Red);

        let final_score = rules.final_score(&timed_out, Outcome::RecoveringTimedOut, &events);

        // No recovery for Blue, the win for Red.
        assert_eq!(final_score.score, Score { red: 46, blue: 65 });
    }

    #[test]
    fn a_timeline_that_already_ends_the_round_keeps_its_end() {
        let rules = ScoringRules::standard();
        let finished = round(Phase::Finished);
        let mut events = timeline();
        events.push(Event {
            seq: 1_000,
            at: at(101),
            round_id: finished.id,
            payload: EventPayload::RoundPhase(PhaseChange {
                phase: Phase::Finished,
            }),
        });

        assert_eq!(
            rules.final_score(&finished, Outcome::Recovered, &events),
            rules.final_score(&finished, Outcome::Recovered, &timeline())
        );
    }

    #[test]
    fn the_end_comes_after_every_event_at_the_end_of_the_round() {
        let events = timeline();
        let last = events.iter().map(|event| event.seq).max().unwrap();

        let end = end_of(&round(Phase::Finished), &events);
        assert_eq!((end.seq, end.at), (last + 1, at(101)));

        // A round without its end time ends at its last event.
        let end = end_of(&round(Phase::Recovering), &events);
        assert_eq!(end.at, at(100));
        let end = end_of(&round(Phase::Open), &[]);
        assert_eq!((end.seq, end.at), (1, start()));
        assert_eq!(
            end.payload,
            EventPayload::RoundPhase(PhaseChange {
                phase: Phase::Finished
            })
        );
    }

    #[test]
    fn the_rules_of_a_scoring_are_recorded_with_its_tournaments() {
        let rules = ScoringRules::standard();

        assert_eq!(Scoring::rules(&rules), Some(&rules));
        assert_eq!(NoScoring.rules(), None);
    }

    #[test]
    fn without_a_scoring_table_every_round_scores_zero() {
        let events = timeline();

        assert_eq!(
            NoScoring.live_score(&round(Phase::InProgress), &events),
            Score::default()
        );
        for outcome in Outcome::ALL {
            assert_eq!(
                NoScoring.final_score(&round(Phase::Finished), outcome, &events),
                FinalScore::default()
            );
        }
    }
}
