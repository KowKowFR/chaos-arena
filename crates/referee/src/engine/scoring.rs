//! Scoring: a seam for M3-11, which keeps every score at zero until then.
//!
//! The scoring table is not decided. The engine asks [`Scoring`] for the
//! final score of a round when the round finishes, and stores it in the
//! round (`rounds.red_score`, `rounds.blue_score`, and the `round.finished`
//! event). It publishes nothing score-related on its own: no
//! `score.updated`.
//!
//! What a scoring engine needs is the round's timeline, and the engine hands
//! it over: every event of the round in stream order, read back from the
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
//! The same moments are in the tables: `attacks.created_at`,
//! `tool_calls.called_at` and `completed_at`, `diagnoses.created_at`, and
//! `rounds.phase_since` for the phase being played. Live scoring
//! (`score.updated` during the round) is M3-11's to add: the engine reads
//! each SLO sample in one place, where it would be scored.

use common::{Event, Round, Score};

use crate::round::Outcome;

/// How the points of a round are counted.
pub trait Scoring: Send + Sync {
    /// The final score of `round`, which just finished with `outcome`.
    /// `timeline` holds every event of the round, oldest first. `round`
    /// carries its end and its winner; its score is the one to replace.
    fn final_score(&self, round: &Round, outcome: Outcome, timeline: &[Event]) -> Score;
}

/// Scoring as long as there is no scoring table: both sides get zero.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoScoring;

impl Scoring for NoScoring {
    fn final_score(&self, _round: &Round, _outcome: Outcome, _timeline: &[Event]) -> Score {
        Score::default()
    }
}

#[cfg(test)]
mod tests {
    use common::{Phase, Round, RoundId, Score, Side, TournamentId};
    use sqlx::types::Uuid;

    use super::{NoScoring, Scoring};
    use crate::round::Outcome;

    #[test]
    fn without_a_scoring_table_every_round_scores_zero() {
        let round = Round {
            id: RoundId(Uuid::from_u128(1)),
            tournament_id: TournamentId(Uuid::from_u128(2)),
            number: 1,
            phase: Phase::Finished,
            score: Score { red: 5, blue: 7 },
            winner: Some(Side::Blue),
            opened_at: "2026-12-07T14:45:00Z".parse().unwrap(),
            finished_at: Some("2026-12-07T14:50:00Z".parse().unwrap()),
        };

        for outcome in Outcome::ALL {
            assert_eq!(
                NoScoring.final_score(&round, outcome, &[]),
                Score::default()
            );
        }
    }
}
