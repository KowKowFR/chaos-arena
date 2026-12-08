//! The scoring engine: how many points each side earns in a round.
//!
//! [`score_round`] is a pure function. It takes the events of one round, as
//! the referee persists and streams them, the outcome of the round when the
//! caller knows it, and the [`ScoringRules`]; it returns a [`RoundScore`]:
//! the points of both sides, every line that earned or cost points, the
//! score after each event, and the facts the read API serves (detection
//! time, time to recovery, useless actions, whether the attack had an
//! effect). It reads no clock and does no I/O, so the same events always give
//! the same score, live and in a replay.
//!
//! **Every number of the game is provisional.** The roadmap names what a
//! round is scored on (detection time, diagnosis, recovery, penalties) and
//! gives no value. The numbers live in one typed table, [`ScoringTable`],
//! with documented defaults that a configuration can override; the
//! thresholds that say when the SLOs are green live in [`SloThresholds`].
//! `docs/scoring.md` gives the table, the reasoning behind it and the points
//! left for the owner to confirm.
//!
//! # Definitions
//!
//! Neither the roadmap nor the other contracts define the words below. This
//! module does, and every one of them is computed here and nowhere else.
//!
//! - **The attack is applied** at the first of the `round.phase` event that
//!   enters `in_progress` and the `red.attack` event. Every duration of the
//!   round starts there, as the read API requires.
//! - **The fault is active** from then until the first correct diagnosis
//!   (its `tool.result`, or the `round.phase` event that enters
//!   `recovering`), until an action repairs it, or until the end of the
//!   round, whichever comes first.
//! - **Breached.** A reading of the SLO series is red, green or no reading
//!   ([`SloThresholds::health`]). It stands for the time until the next
//!   reading, at most [`Readings::hold_ms`]. The **breach time** is the time
//!   red readings stand for after the attack is applied. Green readings, no
//!   readings and gaps in the readings are never breached and never green:
//!   missing data counts for nobody.
//! - **Detection** is the first time Blue names the attacked service: a
//!   declaration graded `correct`, a declaration graded `partial` whose
//!   service is the attacked one, or an action that repairs the fault. Blue
//!   is told a fault is active when its turn starts, so what it has to
//!   detect is where the fault is. Observations, wrong declarations and
//!   useless actions never count: detection cannot be bought with a guess.
//! - **A useless action** is an allowed action of Blue that does not repair
//!   the fault of the round: an action on another service than the attacked
//!   one, a tool that the fault catalogue does not list as a repair of the
//!   attacked kind ([`FaultSpec::repairs`]), or any action while the fault
//!   is not active (before the attack, after a correct diagnosis, after an
//!   earlier action repaired it). It is judged when the referee allows the
//!   call, from the answer sheet. An action counts as repairing the fault
//!   once its result comes back without error. Observations, declarations
//!   and refused calls are never useless.
//! - **An effective attack** breached the SLOs for at least
//!   [`Readings::effective_breach_ms`] between the attack being applied and
//!   the end of the round. Readings taken after a correct diagnosis count:
//!   the series average the last 30 seconds, so the effect of a fault lifted
//!   early still shows then.
//! - **Time to recovery** runs from the attack being applied to the end of a
//!   round whose outcome is `recovered`, which is when the referee saw the
//!   SLOs back to green.
//!
//! # What earns and costs points
//!
//! | Side | When | Default points |
//! | --- | --- | --- |
//! | Blue | detection | 30, one less every 10 s after the attack, at least 10 |
//! | Blue | a declaration graded `correct` / `partial` / `wrong` | +50 / -5 / -15 |
//! | Blue | recovered, if the attack was effective | 40, one less every 10 s of time to recovery, at least 10 |
//! | Blue | each useless action | -10 |
//! | Blue | no correct diagnosis in time (`in_progress` timed out) | -20 |
//! | Red | breach time while the fault is active | +1 every 6 s |
//! | Red | a declaration of Blue graded `partial` / `wrong` | +5 / +10 |
//! | Red | Red wins the round with an effective attack | +40 |
//! | Red | the attack was not effective | -20 |
//! | Red | no attack in time (`attack` timed out) | -40 |
//! | Both | each refused call, for the first 4 of the side in the round | -5 |
//!
//! A round that times out in `open` scores nothing. [`ScoringTable`] says
//! why each number has its value.
//!
//! # Robustness
//!
//! - Events are taken in `seq` order whatever the order they are given in.
//!   An event whose `seq` was already seen is the same event and is skipped;
//!   events of another round are skipped. The round is the one of the
//!   earliest `round.opened`, or of the earliest event.
//! - A second attack, a call or a result seen twice, a result without its
//!   call (unless it carries a grade), a result of a refused call, a grade
//!   for an attempt already graded, and a grade after the correct one are
//!   skipped. Everything skipped is listed in [`RoundScore::ignored`].
//! - The end of the round is the first `round.phase` event that enters
//!   `finished`, or the `round.finished` event. Nothing is scored after it,
//!   but the winner of `round.finished` is read.
//! - The outcome follows from the furthest phase the round reached: a
//!   `red.attack` means it reached `in_progress` and a correct grade that it
//!   reached `recovering`. Only a round that ends from `recovering` needs
//!   more: the winner of `round.finished` (Blue for `recovered`, Red for
//!   `recovering_timed_out`), or the outcome given by the caller.
//! - Points use integers only. When the instant of the attack is missing,
//!   the detection gets the least points of its [`SpeedPoints`], and the
//!   attack cannot be judged effective: no penalty for Red, no win bonus,
//!   no points for a recovery.
//!
//! # How the round engine is expected to use it
//!
//! Not built yet: the round engine and the SLO polling come next, in the
//! integration of M3-11.
//!
//! - Every 2 s, the engine reads the three SLO series with one instant
//!   query, converts them to an [`SloSample`](common::SloSample) and
//!   publishes a `slo.sample`, even when the query failed (its error rate is
//!   then `null`, a no reading). [`SloThresholds::health`] is the one
//!   definition of green: the engine uses it for the calm before the attack
//!   (`CalmConfirmed`) and for the end of `recovering` (`SlosGreen`), so the
//!   state machine, the score and Blue's prompt agree.
//! - After each event it publishes for the round, the engine scores the
//!   events of the round so far with `outcome: None` and publishes
//!   `score.updated` when the score changed: the round score and the
//!   tournament total (the final scores of the earlier rounds plus this one).
//! - When the state machine finishes the round, the engine publishes the
//!   `round.phase` event that enters `finished`, scores the events with the
//!   outcome of the transition, stores the result, then publishes
//!   `score.updated` and `round.finished` with the final score.
//! - The replay scores the stored events again; [`RoundScore::score_after`]
//!   gives the points of each step and [`RoundScore::is_useless`] its
//!   `useless` flag. Scoring the stored events gives the points the live
//!   scoring gave, as long as the rules are the same; for a round that ended
//!   from `recovering`, the outcome is then read from `round.finished`, one
//!   event later than the caller gave it live.
//!
//! The integration needs to store the [`ScoringRules`] a tournament was
//! scored with (the table and the thresholds), so that a round can be scored
//! again identically; and, for the SQL views of the results (M6-03), the
//! facts of each round: the detection instant, whether the attack was
//! effective, and which tool calls were useless.
//!
//! [`FaultSpec::repairs`]: crate::faults::FaultSpec::repairs

use thiserror::Error;

use crate::faults::Catalogue;

mod round_score;
mod slo;
mod table;
#[cfg(test)]
mod tests;

pub use self::round_score::{
    score_round, Ignored, IgnoredBecause, Reason, RoundScore, ScoreLine, ScoreStep,
};
pub use self::slo::{SloHealth, SloThresholds};
pub use self::table::{BluePoints, RatePoints, Readings, RedPoints, ScoringTable, SpeedPoints};

/// Everything a round is scored with, besides its events.
///
/// Built once per tournament and kept with it: scoring the same events with
/// the same rules always gives the same result.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoringRules {
    /// Every number of the game.
    pub table: ScoringTable,
    /// When the SLO series are green.
    pub thresholds: SloThresholds,
    /// The fault catalogue: which of Blue's actions repairs which kind of
    /// fault.
    pub catalogue: Catalogue,
}

impl ScoringRules {
    /// The default table, the default thresholds and the standard catalogue.
    #[must_use]
    pub fn standard() -> Self {
        Self {
            table: ScoringTable::default(),
            thresholds: SloThresholds::default(),
            catalogue: Catalogue::standard(),
        }
    }

    /// What is wrong with the table and the thresholds; empty when they can
    /// be used. A configuration that overrides them should be refused at
    /// startup when this is not empty.
    #[must_use]
    pub fn problems(&self) -> Vec<RuleError> {
        let mut problems = self.table.problems();
        problems.extend(self.thresholds.problems());
        problems
    }
}

impl Default for ScoringRules {
    fn default() -> Self {
        Self::standard()
    }
}

/// Why a scoring table or SLO thresholds cannot be used.
///
/// Each rule protects something the game relies on: a penalty that rewards,
/// or a partial diagnosis worth more than a correct one, would make a worse
/// play score better.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum RuleError {
    /// A bonus is negative, or a penalty is positive.
    #[error("`{field}` must be {expected}, got {value}")]
    Sign {
        /// The field, as in the configuration (`blue.useless_action`).
        field: &'static str,
        /// `"at least 0"` or `"at most 0"`.
        expected: &'static str,
        /// The value that was given.
        value: i32,
    },
    /// A duration that measures a step of points is zero.
    #[error("`{field}` must be greater than zero")]
    Zero {
        /// The field, as in the configuration.
        field: &'static str,
    },
    /// The least points of a [`SpeedPoints`] are more than its most.
    #[error("`{field}.min` ({min}) must not be greater than `{field}.max` ({max})")]
    MinAboveMax {
        /// The field, as in the configuration (`blue.detection`).
        field: &'static str,
        /// Its `min`.
        min: i32,
        /// Its `max`.
        max: i32,
    },
    /// A `partial` declaration is not worth between a `wrong` and a
    /// `correct` one.
    #[error(
        "`blue.partial_diagnosis` ({partial}) must lie between `blue.wrong_diagnosis` \
         ({wrong}) and `blue.correct_diagnosis` ({correct})"
    )]
    PartialOutOfOrder {
        /// Points of a `partial` declaration.
        partial: i32,
        /// Points of a `wrong` declaration.
        wrong: i32,
        /// Points of a `correct` declaration.
        correct: i32,
    },
    /// An SLO threshold is outside the values the game can use.
    #[error("`{field}` must be {expected}, got {value}")]
    Threshold {
        /// The field, as in the configuration (`error_rate`).
        field: &'static str,
        /// The accepted range, in words.
        expected: &'static str,
        /// The value that was given.
        value: f64,
    },
}
