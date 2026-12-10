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
//! A round that times out in `open` scores nothing. A round the operator
//! stopped keeps the points earned until the stop, and its end adds none:
//! no win, no recovery, no forfeit, no penalty for Blue or for an attack
//! without effect, which is not judged. [`ScoringTable`] says why each
//! number has its value.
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
//!   reached `recovering`. A round that ends in `open` timed out there. One
//!   that ends later needs the winner of `round.finished`, or the outcome
//!   given by the caller: the winner of the timeout of its phase (Blue in
//!   `attack`, Red in `in_progress`; from `recovering`, Blue for `recovered`
//!   and Red for `recovering_timed_out`), or no winner for a round the
//!   operator stopped (`stopped`).
//! - Points use integers only. When the instant of the attack is missing,
//!   the detection gets the least points of its [`SpeedPoints`], and the
//!   attack cannot be judged effective: no penalty for Red, no win bonus,
//!   no points for a recovery.
//!
//! # How the round engine uses it
//!
//! The round engine ([`crate::engine`]) scores the round it plays through
//! its [`Scoring`](crate::engine::Scoring) seam, which [`ScoringRules`]
//! implements; `engine::scoring` describes the sequence. In short:
//!
//! - Every 2 s the engine reads the SLO series and publishes a `slo.sample`
//!   (none when there is no reading). [`SloThresholds::health`] is the one
//!   definition of green: the engine's own [`SloThresholds`], configured by
//!   `SLO_MAX_ERROR_RATE` and `SLO_MAX_LATENCY_P95_MS`, which also decides the
//!   calm before the attack and the end of `recovering`.
//! - After each sample and each diagnosis, it scores the events of the round
//!   so far with `outcome: None`, records the score in the round when it
//!   changed and publishes `score.updated`: the round score and the
//!   tournament total.
//! - When the state machine finishes the round, it scores the events with
//!   the end of the round and its outcome, records the final score with the
//!   facts of the round (detection instant, effective attack, useless
//!   calls), then publishes `round.phase` to `finished`, `score.updated` and
//!   `round.finished`.
//! - The replay scores the stored events again; [`RoundScore::score_after`]
//!   gives the points of each step and [`RoundScore::is_useless`] its
//!   `useless` flag. Scoring the stored events gives the points the live
//!   scoring gave, as long as the rules are the same; for a round that ended
//!   after `open`, the outcome is then read from `round.finished`.
//!
//! A tournament keeps the [`ScoringRules`] it was created with
//! (`tournaments.scoring`): it is scored with them to its end, a restart of
//! the referee included, and its rounds can be scored again identically.
//!
//! [`FaultSpec::repairs`]: crate::faults::FaultSpec::repairs

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::faults::Catalogue;

mod round_score;
mod table;
#[cfg(test)]
mod tests;

pub use self::round_score::{
    score_round, Ignored, IgnoredBecause, Reason, RoundScore, ScoreLine, ScoreStep,
};
pub use self::table::{BluePoints, RatePoints, Readings, RedPoints, ScoringTable, SpeedPoints};
pub use crate::engine::slo::{SloHealth, SloThresholds};

/// Everything a round is scored with, besides its events.
///
/// Built once per tournament and kept with it: scoring the same events with
/// the same rules always gives the same result. It is stored with the
/// tournament as JSON, the table and the thresholds:
///
/// ```json
/// { "table": { "blue": { "...": "..." }, "red": { "...": "..." }, "readings": { "...": "..." } },
///   "thresholds": { "max_error_rate": 0.01, "max_latency_p95_ms": 150.0 } }
/// ```
///
/// The fault catalogue is code, not data: it is not stored, and a stored
/// rule set reads back with the standard catalogue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoringRules {
    /// Every number of the game.
    #[serde(default)]
    pub table: ScoringTable,
    /// When the SLO series are green.
    #[serde(default)]
    pub thresholds: SloThresholds,
    /// The fault catalogue: which of Blue's actions repairs which kind of
    /// fault.
    #[serde(skip, default = "Catalogue::standard")]
    pub catalogue: Catalogue,
    /// Whether a correct diagnosis lifts the fault it names
    /// ([`Rules::referee_repairs`](common::read_api::Rules::referee_repairs)).
    /// When `false`, a named fault still breaches the SLOs and an action
    /// that repairs it is useful until Blue repairs it. `true` when left out,
    /// as in the rules recorded before the option existed.
    #[serde(default = "referee_repairs_by_default")]
    pub referee_repairs: bool,
}

const fn referee_repairs_by_default() -> bool {
    true
}

impl ScoringRules {
    /// The default table, the default thresholds and the standard catalogue.
    #[must_use]
    pub fn standard() -> Self {
        Self {
            table: ScoringTable::default(),
            thresholds: SloThresholds::default(),
            catalogue: Catalogue::standard(),
            referee_repairs: true,
        }
    }

    /// The default table and the standard catalogue, with `thresholds`: the
    /// rules of the referee, whose thresholds come from its configuration.
    #[must_use]
    pub fn with_thresholds(thresholds: SloThresholds) -> Self {
        Self {
            thresholds,
            ..Self::standard()
        }
    }

    /// What is wrong with the table; empty when it can be used. A
    /// configuration that overrides it should be refused at startup when
    /// this is not empty. The thresholds are checked where they are read,
    /// with the rest of the configuration.
    #[must_use]
    pub fn problems(&self) -> Vec<RuleError> {
        self.table.problems()
    }
}

impl Default for ScoringRules {
    fn default() -> Self {
        Self::standard()
    }
}

/// Why a scoring table cannot be used.
///
/// Each rule protects something the game relies on: a penalty that rewards,
/// or a partial diagnosis worth more than a correct one, would make a worse
/// play score better.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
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
}
