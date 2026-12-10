//! The round state machine.
//!
//! A round moves through the five phases of [`Phase`] in order, and every
//! phase but the last has a timeout that ends the round, as does a stop of
//! its tournament by the operator:
//!
//! ```text
//! open ───► attack ───► in_progress ───► recovering ───► finished
//!   │          │             │               │               ▲
//!   └──────────┴─────────────┴───────────────┴─ timeout, stop ┘
//! ```
//!
//! This module is the pure core of that machine. [`RoundState::apply`] takes
//! the current state, an [`Input`], the time of the input and the
//! [`RoundConfig`], and returns the next state with the [`Transition`] that
//! happened, or a [`TransitionError`]. It never reads a clock and does no
//! I/O: time is an argument. Timers, persistence and events belong to the
//! caller.
//!
//! # Transitions
//!
//! | From          | Input                            | To            | Outcome                                |
//! | ------------- | -------------------------------- | ------------- | -------------------------------------- |
//! | `open`        | [`Input::CalmConfirmed`]         | `attack`      |                                        |
//! | `attack`      | [`Input::AttackApplied`]         | `in_progress` |                                        |
//! | `in_progress` | [`Input::DiagnosisCorrect`]      | `recovering`  |                                        |
//! | `recovering`  | [`Input::SlosGreen`]             | `finished`    | [`Outcome::Recovered`], Blue wins      |
//! | `in_progress` | [`Input::Parried`]               | `finished`    | [`Outcome::Parried`], Blue wins        |
//! | `open`        | [`Input::Tick`] at the deadline  | `finished`    | [`Outcome::OpenTimedOut`], no winner   |
//! | `attack`      | [`Input::Tick`] at the deadline  | `finished`    | [`Outcome::AttackTimedOut`], Blue wins |
//! | `in_progress` | [`Input::Tick`] at the deadline  | `finished`    | [`Outcome::InProgressTimedOut`], Red wins |
//! | `recovering`  | [`Input::Tick`] at the deadline  | `finished`    | [`Outcome::RecoveringTimedOut`], Red wins |
//! | any but `finished` | [`Input::Stop`]             | `finished`    | [`Outcome::Stopped`], no winner        |
//!
//! Every other pair of a phase and a command is a
//! [`TransitionError::InvalidTransition`]. [`Input::Tick`] is accepted in
//! every phase and changes nothing before the deadline. `finished` is
//! terminal: it has no deadline and accepts no command.
//!
//! # Timeouts
//!
//! A phase entered at `since` with a timeout `T` has its deadline at
//! `since + T`, and the deadline is the first instant at which the phase has
//! expired:
//!
//! - a command dated before the deadline is applied;
//! - a command dated at or after the deadline is refused with
//!   [`TransitionError::PhaseExpired`], and the state does not change;
//! - only [`Input::Tick`] moves an expired phase to `finished`, and the
//!   transition is dated at the deadline, not at the time of the tick. A
//!   round therefore lasts the same whether the caller noticed the timeout
//!   at once or seconds later.
//!
//! # What this module decides
//!
//! The roadmap fixes the five phases, their order, the existence of one
//! timeout per phase and the rule that invalid transitions are errors. The
//! design gives one duration: a round lasts ten minutes at most. Everything
//! else here is a choice of this module, documented on the item it concerns:
//! the inputs that end each phase ([`Input`]), the duration of each timeout
//! ([`RoundConfig`]), and what a timeout means in each phase ([`Outcome`]).

use std::fmt;
use std::time::Duration;

use chrono::TimeDelta;
use common::{Phase, Side, Timestamp};
use thiserror::Error;

/// The timeout of each phase of a round.
///
/// The design caps a round at ten minutes, and the round clock starts when
/// the round enters `open`. This configuration has no separate cap: a round
/// cannot outlast the sum of its four timeouts
/// ([`RoundConfig::max_round_duration`]), and the defaults add up to exactly
/// ten minutes.
///
/// How the ten minutes are split is a choice of this module; neither the
/// roadmap nor the design gives per-phase durations.
///
/// | Phase         | Default | Why                                                              |
/// | ------------- | ------- | ---------------------------------------------------------------- |
/// | `open`        | 1 min   | Time to confirm that the target is calm                          |
/// | `attack`      | 1 min   | Red's turn: one model call, then the fault is applied            |
/// | `in_progress` | 5 min   | Blue's turn: the largest share of the round                      |
/// | `recovering`  | 3 min   | Same patience as the round cleanup has for the SLOs to turn green |
///
/// Each phase gets its full timeout whatever the earlier phases used: time
/// that Red does not use is not handed to Blue.
///
/// A timeout of zero makes its phase expire the instant it is entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RoundConfig {
    /// How long the round may stay in `open`.
    pub open_timeout: Duration,
    /// How long the round may stay in `attack`.
    pub attack_timeout: Duration,
    /// How long the round may stay in `in_progress`.
    pub in_progress_timeout: Duration,
    /// How long the round may stay in `recovering`.
    pub recovering_timeout: Duration,
}

impl RoundConfig {
    /// Default of [`RoundConfig::open_timeout`]: one minute.
    pub const DEFAULT_OPEN_TIMEOUT: Duration = Duration::from_secs(60);
    /// Default of [`RoundConfig::attack_timeout`]: two minutes, for Red to
    /// observe the cluster and attack.
    pub const DEFAULT_ATTACK_TIMEOUT: Duration = Duration::from_secs(2 * 60);
    /// Default of [`RoundConfig::in_progress_timeout`]: five minutes.
    pub const DEFAULT_IN_PROGRESS_TIMEOUT: Duration = Duration::from_secs(5 * 60);
    /// Default of [`RoundConfig::recovering_timeout`]: two minutes.
    pub const DEFAULT_RECOVERING_TIMEOUT: Duration = Duration::from_secs(2 * 60);

    /// The timeout of `phase`, or `None` for `finished`, which never expires.
    #[must_use]
    pub const fn timeout(&self, phase: Phase) -> Option<Duration> {
        match phase {
            Phase::Open => Some(self.open_timeout),
            Phase::Attack => Some(self.attack_timeout),
            Phase::InProgress => Some(self.in_progress_timeout),
            Phase::Recovering => Some(self.recovering_timeout),
            Phase::Finished => None,
        }
    }

    /// The longest a round can last from the moment it is opened: the sum of
    /// the four timeouts. Ten minutes with the defaults.
    #[must_use]
    pub const fn max_round_duration(&self) -> Duration {
        self.open_timeout
            .saturating_add(self.attack_timeout)
            .saturating_add(self.in_progress_timeout)
            .saturating_add(self.recovering_timeout)
    }
}

impl Default for RoundConfig {
    fn default() -> Self {
        Self {
            open_timeout: Self::DEFAULT_OPEN_TIMEOUT,
            attack_timeout: Self::DEFAULT_ATTACK_TIMEOUT,
            in_progress_timeout: Self::DEFAULT_IN_PROGRESS_TIMEOUT,
            recovering_timeout: Self::DEFAULT_RECOVERING_TIMEOUT,
        }
    }
}

/// What can happen to a round: four commands, one per forward transition,
/// the operator's stop, and the passing of time.
///
/// A command reports something the referee has already done or observed. The
/// machine does not check the fact itself (it has no access to the cluster,
/// the answer sheet or the SLOs); it only says whether the round is in a phase
/// where that fact moves it forward.
///
/// The roadmap names the phases, not the conditions that end them. The four
/// commands are this module's reading of the other referee issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Input {
    /// The target application is calm and Red may attack: `open → attack`.
    ///
    /// What "calm" requires (one green reading of the SLOs, or a longer
    /// stretch) is the caller's rule.
    CalmConfirmed,
    /// Red's attack was validated and its fault applied:
    /// `attack → in_progress`.
    ///
    /// The command is legal only in `attack`, which is what limits a round to
    /// one attack: a second one finds the round in `in_progress` and is an
    /// invalid transition.
    AttackApplied,
    /// Blue's diagnosis was graded correct and the fault lifted:
    /// `in_progress → recovering`.
    ///
    /// Partial and wrong diagnoses are not inputs: they leave the round in
    /// `in_progress`. So does running out of attempts or of tool budget; the
    /// round then lasts until its timeout, because Blue's actions can still
    /// change what the SLOs show.
    DiagnosisCorrect,
    /// The SLOs are back to green: `recovering → finished`, Blue wins.
    ///
    /// How long they must stay green before this is reported is the caller's
    /// rule; the machine only bounds the wait with the timeout of
    /// `recovering`.
    SlosGreen,
    /// The preventive defences absorbed the fault: the SLOs stayed green
    /// after the attack. `in_progress → finished`, Blue wins.
    Parried,
    /// The operator stopped the tournament: the round ends at once, in
    /// whatever phase it is, `→ finished` with [`Outcome::Stopped`] and no
    /// winner. Like the other commands it is refused from the deadline of
    /// the phase on: the round has then timed out, which a tick records.
    Stop,
    /// Time has passed. Accepted in every phase; moves the round to
    /// `finished` when the deadline of its phase is reached and changes
    /// nothing otherwise.
    Tick,
}

impl Input {
    /// Every input, in declaration order.
    pub const ALL: [Self; 7] = [
        Self::CalmConfirmed,
        Self::AttackApplied,
        Self::DiagnosisCorrect,
        Self::SlosGreen,
        Self::Parried,
        Self::Stop,
        Self::Tick,
    ];

    /// The name of the input in error messages and logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CalmConfirmed => "calm_confirmed",
            Self::AttackApplied => "attack_applied",
            Self::DiagnosisCorrect => "diagnosis_correct",
            Self::SlosGreen => "slos_green",
            Self::Parried => "parried",
            Self::Stop => "stop",
            Self::Tick => "tick",
        }
    }
}

impl fmt::Display for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How a round ended. Set on the transition that enters `finished`.
///
/// The roadmap does not say what a timeout means. The reading chosen here:
///
/// - A timeout always ends the round at once: the round goes straight to
///   `finished`, whatever phase it was in. `recovering` is thus entered only
///   after a correct diagnosis. The fault of a round that times out in
///   `in_progress` is still active when the round finishes: removing it is
///   left to the round cleanup.
/// - A round is never abandoned by the referee: it ends through its
///   transitions or through a timeout, [`RoundConfig::max_round_duration`]
///   after it was opened at the latest, unless the operator stops its
///   tournament first ([`Outcome::Stopped`]).
/// - A timeout is charged to the side the round was waiting for: Red in
///   `attack`, Blue in `in_progress` and in `recovering`. In `open` neither
///   side has played yet, so the round has no winner.
/// - The winner follows from the outcome alone, not from the points of the
///   round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// The SLOs came back to green after a correct diagnosis: the only way to
    /// finish a round without a timeout. Blue wins.
    Recovered,
    /// The target was not confirmed calm in time. No fault was applied and
    /// neither side played: the round has no winner.
    OpenTimedOut,
    /// No attack was applied in time. Red forfeits: Blue wins.
    AttackTimedOut,
    /// Blue did not give a correct diagnosis in time; the fault is still
    /// active. Red wins.
    InProgressTimedOut,
    /// The diagnosis was correct and the fault lifted, but the SLOs did not
    /// come back to green in time. Red wins.
    RecoveringTimedOut,
    /// The operator stopped the tournament while the round was played. The
    /// round was cut short: nobody won it, and the fault it may have is
    /// removed by the cleanup, as after any other end.
    Stopped,
    /// The preventive defences absorbed the fault: the SLOs stayed green
    /// after the attack, with no help from Blue. Blue wins.
    Parried,
}

impl Outcome {
    /// Every outcome, in declaration order.
    pub const ALL: [Self; 7] = [
        Self::Recovered,
        Self::OpenTimedOut,
        Self::AttackTimedOut,
        Self::InProgressTimedOut,
        Self::RecoveringTimedOut,
        Self::Stopped,
        Self::Parried,
    ];

    /// The side that wins a round ending this way, or `None` when the round
    /// has no winner.
    #[must_use]
    pub const fn winner(self) -> Option<Side> {
        match self {
            Self::Recovered | Self::AttackTimedOut | Self::Parried => Some(Side::Blue),
            Self::InProgressTimedOut | Self::RecoveringTimedOut => Some(Side::Red),
            Self::OpenTimedOut | Self::Stopped => None,
        }
    }

    /// The phase whose timeout ended the round, or `None` when the round ran
    /// to its end or was stopped.
    #[must_use]
    pub const fn timed_out_phase(self) -> Option<Phase> {
        match self {
            Self::Recovered | Self::Stopped | Self::Parried => None,
            Self::OpenTimedOut => Some(Phase::Open),
            Self::AttackTimedOut => Some(Phase::Attack),
            Self::InProgressTimedOut => Some(Phase::InProgress),
            Self::RecoveringTimedOut => Some(Phase::Recovering),
        }
    }

    /// The outcome of a round that times out in `phase`, or `None` for
    /// `finished`, which never times out.
    const fn of_timeout_in(phase: Phase) -> Option<Self> {
        match phase {
            Phase::Open => Some(Self::OpenTimedOut),
            Phase::Attack => Some(Self::AttackTimedOut),
            Phase::InProgress => Some(Self::InProgressTimedOut),
            Phase::Recovering => Some(Self::RecoveringTimedOut),
            Phase::Finished => None,
        }
    }
}

/// A change of phase, with everything the caller needs to report it.
///
/// Every transition is one `round.phase` event carrying [`Transition::to`].
/// A transition whose [`Transition::outcome`] is set also ends the round:
/// [`Transition::at`] is the end time of the round and
/// [`Outcome::winner`] its winner, for the `round.finished` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Transition {
    /// The phase the round left.
    pub from: Phase,
    /// The phase the round entered.
    pub to: Phase,
    /// When the round changed phase: the time of the command, or the deadline
    /// of `from` for a timeout.
    pub at: Timestamp,
    /// How long the round stayed in `from`. For `in_progress` this is the
    /// time Blue took to reach a correct diagnosis, for `recovering` the time
    /// the SLOs took to come back to green.
    pub elapsed: Duration,
    /// How the round ended. `Some` exactly when `to` is `finished`.
    pub outcome: Option<Outcome>,
}

/// The result of applying an input: the state to keep and what happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Step {
    /// The state of the round after the input.
    pub state: RoundState,
    /// The transition the input caused, or `None` when the round stayed in
    /// its phase (a [`Input::Tick`] before the deadline, or in `finished`).
    pub transition: Option<Transition>,
}

/// Why an input was refused. The state of the round is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Error)]
pub enum TransitionError {
    /// The command is never legal in the current phase, whatever the time.
    /// Checked before the other two errors.
    #[error("`{input}` is not a valid transition for a round in phase `{phase}`")]
    InvalidTransition {
        /// The phase of the round.
        phase: Phase,
        /// The refused command.
        input: Input,
    },
    /// The command is legal in the current phase but dated at or after its
    /// deadline. The round is about to time out: send [`Input::Tick`] to
    /// finish it.
    #[error("`{input}` at {at} is too late: phase `{phase}` expired at {deadline}")]
    PhaseExpired {
        /// The phase of the round.
        phase: Phase,
        /// The refused command.
        input: Input,
        /// When the phase expired.
        deadline: Timestamp,
        /// The time of the command.
        at: Timestamp,
    },
    /// The input is dated before the round entered its current phase.
    #[error("input `{input}` at {at} is older than the current phase, entered at {since}")]
    TimeWentBackwards {
        /// The refused input.
        input: Input,
        /// When the round entered its current phase.
        since: Timestamp,
        /// The time of the input.
        at: Timestamp,
    },
}

/// The state of a round in the state machine: its phase and when it entered
/// it.
///
/// Both fields are public so a round can be restored from storage. A new
/// round starts with [`RoundState::open`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RoundState {
    /// The current phase.
    pub phase: Phase,
    /// When the round entered `phase`. The timeout of the phase runs from
    /// here.
    pub since: Timestamp,
}

impl RoundState {
    /// The state of a round opened at `at`: phase `open`.
    #[must_use]
    pub const fn open(at: Timestamp) -> Self {
        Self {
            phase: Phase::Open,
            since: at,
        }
    }

    /// When the current phase expires: `since` plus the timeout of the phase.
    /// `None` for `finished`.
    ///
    /// The deadline is the first instant at which the phase has expired. A
    /// timeout too long to be added to `since` gives the latest instant that
    /// can be represented.
    #[must_use]
    pub fn deadline(&self, config: &RoundConfig) -> Option<Timestamp> {
        let timeout = config.timeout(self.phase)?;

        let deadline = TimeDelta::from_std(timeout)
            .ok()
            .and_then(|timeout| self.since.checked_add_signed(timeout))
            .unwrap_or(Timestamp::MAX_UTC);

        Some(deadline)
    }

    /// Applies `input`, dated `at`, to the round.
    ///
    /// Returns the next state and the transition that happened, if any. See
    /// the [module documentation](self) for the table of transitions and the
    /// rules of the timeouts.
    ///
    /// # Errors
    ///
    /// Checked in this order:
    ///
    /// - [`TransitionError::InvalidTransition`] when `input` is a command that
    ///   is never legal in the current phase; every command is invalid in
    ///   `finished`.
    /// - [`TransitionError::TimeWentBackwards`] when `at` is before
    ///   [`RoundState::since`].
    /// - [`TransitionError::PhaseExpired`] when `input` is a legal command
    ///   dated at or after the deadline of the phase.
    pub fn apply(
        self,
        input: Input,
        at: Timestamp,
        config: &RoundConfig,
    ) -> Result<Step, TransitionError> {
        let phase = self.phase;
        let invalid = TransitionError::InvalidTransition { phase, input };

        // `None` is a tick; a command names the phase it leads to.
        let target = match (phase, input) {
            (_, Input::Tick) => None,
            (Phase::Open, Input::CalmConfirmed) => Some(Phase::Attack),
            (Phase::Attack, Input::AttackApplied) => Some(Phase::InProgress),
            (Phase::InProgress, Input::DiagnosisCorrect) => Some(Phase::Recovering),
            (Phase::Recovering, Input::SlosGreen) => Some(Phase::Finished),
            (Phase::InProgress, Input::Parried) => Some(Phase::Finished),
            (phase, Input::Stop) if phase != Phase::Finished => Some(Phase::Finished),
            _ => return Err(invalid),
        };

        // Only `finished` has neither a deadline nor a timeout outcome, and
        // the only input that reaches this point in `finished` is a tick.
        let (Some(deadline), Some(timeout_outcome)) =
            (self.deadline(config), Outcome::of_timeout_in(phase))
        else {
            return Ok(Step {
                state: self,
                transition: None,
            });
        };

        if at < self.since {
            return Err(TransitionError::TimeWentBackwards {
                input,
                since: self.since,
                at,
            });
        }

        let expired = at >= deadline;

        match target {
            Some(_) if expired => Err(TransitionError::PhaseExpired {
                phase,
                input,
                deadline,
                at,
            }),
            Some(to) => {
                let outcome = match input {
                    Input::Stop => Some(Outcome::Stopped),
                    Input::Parried => Some(Outcome::Parried),
                    _ => (to == Phase::Finished).then_some(Outcome::Recovered),
                };
                Ok(self.moved(to, at, outcome))
            }
            None if expired => Ok(self.moved(Phase::Finished, deadline, Some(timeout_outcome))),
            None => Ok(Step {
                state: self,
                transition: None,
            }),
        }
    }

    /// The step that takes the round to `to` at `at`.
    fn moved(self, to: Phase, at: Timestamp, outcome: Option<Outcome>) -> Step {
        Step {
            state: Self {
                phase: to,
                since: at,
            },
            transition: Some(Transition {
                from: self.phase,
                to,
                at,
                elapsed: (at - self.since).to_std().unwrap_or_default(),
                outcome,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use chrono::TimeDelta;
    use common::{Phase, Side, Timestamp};

    use super::{Input, Outcome, RoundConfig, RoundState, Step, Transition, TransitionError};

    const MS: Duration = Duration::from_millis(1);

    /// The instant every test round enters its phase.
    fn start() -> Timestamp {
        "2026-12-07T14:45:00Z".parse().unwrap()
    }

    fn state(phase: Phase) -> RoundState {
        RoundState {
            phase,
            since: start(),
        }
    }

    /// A configuration whose four timeouts all differ from each other and
    /// from the defaults.
    fn custom_config() -> RoundConfig {
        RoundConfig {
            open_timeout: Duration::from_secs(7),
            attack_timeout: Duration::from_secs(11),
            in_progress_timeout: Duration::from_millis(13_500),
            recovering_timeout: Duration::from_secs(17),
        }
    }

    fn configs() -> [RoundConfig; 2] {
        [RoundConfig::default(), custom_config()]
    }

    fn unchanged(state: RoundState) -> Result<Step, TransitionError> {
        Ok(Step {
            state,
            transition: None,
        })
    }

    fn moved(
        from: Phase,
        to: Phase,
        at: Timestamp,
        elapsed: Duration,
        outcome: Option<Outcome>,
    ) -> Result<Step, TransitionError> {
        Ok(Step {
            state: RoundState {
                phase: to,
                since: at,
            },
            transition: Some(Transition {
                from,
                to,
                at,
                elapsed,
                outcome,
            }),
        })
    }

    /// What an input does to a round that is well inside its phase.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Expected {
        Moves(Phase, Option<Outcome>),
        Stays,
        Invalid,
    }

    use Expected::{Invalid, Moves, Stays};

    /// The operator's stop, in a phase that is not `finished`.
    const STOPPED: Expected = Moves(Phase::Finished, Some(Outcome::Stopped));

    /// Every pair of a phase and an input, before the deadline of the phase.
    const TABLE: [(Phase, Input, Expected); 35] = [
        (
            Phase::Open,
            Input::CalmConfirmed,
            Moves(Phase::Attack, None),
        ),
        (Phase::Open, Input::AttackApplied, Invalid),
        (Phase::Open, Input::DiagnosisCorrect, Invalid),
        (Phase::Open, Input::SlosGreen, Invalid),
        (Phase::Open, Input::Parried, Invalid),
        (Phase::Open, Input::Stop, STOPPED),
        (Phase::Open, Input::Tick, Stays),
        (Phase::Attack, Input::CalmConfirmed, Invalid),
        (
            Phase::Attack,
            Input::AttackApplied,
            Moves(Phase::InProgress, None),
        ),
        (Phase::Attack, Input::DiagnosisCorrect, Invalid),
        (Phase::Attack, Input::SlosGreen, Invalid),
        (Phase::Attack, Input::Parried, Invalid),
        (Phase::Attack, Input::Stop, STOPPED),
        (Phase::Attack, Input::Tick, Stays),
        (Phase::InProgress, Input::CalmConfirmed, Invalid),
        (Phase::InProgress, Input::AttackApplied, Invalid),
        (
            Phase::InProgress,
            Input::DiagnosisCorrect,
            Moves(Phase::Recovering, None),
        ),
        (Phase::InProgress, Input::SlosGreen, Invalid),
        (
            Phase::InProgress,
            Input::Parried,
            Moves(Phase::Finished, Some(Outcome::Parried)),
        ),
        (Phase::InProgress, Input::Stop, STOPPED),
        (Phase::InProgress, Input::Tick, Stays),
        (Phase::Recovering, Input::CalmConfirmed, Invalid),
        (Phase::Recovering, Input::AttackApplied, Invalid),
        (Phase::Recovering, Input::DiagnosisCorrect, Invalid),
        (
            Phase::Recovering,
            Input::SlosGreen,
            Moves(Phase::Finished, Some(Outcome::Recovered)),
        ),
        (Phase::Recovering, Input::Parried, Invalid),
        (Phase::Recovering, Input::Stop, STOPPED),
        (Phase::Recovering, Input::Tick, Stays),
        (Phase::Finished, Input::CalmConfirmed, Invalid),
        (Phase::Finished, Input::AttackApplied, Invalid),
        (Phase::Finished, Input::DiagnosisCorrect, Invalid),
        (Phase::Finished, Input::SlosGreen, Invalid),
        (Phase::Finished, Input::Parried, Invalid),
        (Phase::Finished, Input::Stop, Invalid),
        (Phase::Finished, Input::Tick, Stays),
    ];

    /// The phases that can time out, with the command that leaves each of
    /// them and the outcome of its timeout. A stop is refused from the
    /// deadline on like these commands (see
    /// `a_stop_after_the_deadline_is_too_late`).
    const TIMEOUTS: [(Phase, Input, Outcome); 4] = [
        (Phase::Open, Input::CalmConfirmed, Outcome::OpenTimedOut),
        (Phase::Attack, Input::AttackApplied, Outcome::AttackTimedOut),
        (
            Phase::InProgress,
            Input::DiagnosisCorrect,
            Outcome::InProgressTimedOut,
        ),
        (
            Phase::Recovering,
            Input::SlosGreen,
            Outcome::RecoveringTimedOut,
        ),
    ];

    #[test]
    fn the_table_lists_every_pair_once() {
        for phase in Phase::ALL {
            for input in Input::ALL {
                let rows = TABLE
                    .iter()
                    .filter(|(p, i, _)| *p == phase && *i == input)
                    .count();

                assert_eq!(rows, 1, "rows for ({phase}, {input})");
            }
        }

        assert_eq!(TABLE.len(), Phase::ALL.len() * Input::ALL.len());
    }

    #[test]
    fn every_pair_behaves_as_the_table_says() {
        let elapsed = Duration::from_secs(5);
        let at = start() + elapsed;

        for config in configs() {
            for (phase, input, expected) in TABLE {
                let actual = state(phase).apply(input, at, &config);

                let expected = match expected {
                    Moves(to, outcome) => moved(phase, to, at, elapsed, outcome),
                    Stays => unchanged(state(phase)),
                    Invalid => Err(TransitionError::InvalidTransition { phase, input }),
                };

                assert_eq!(actual, expected, "({phase}, {input})");
            }
        }
    }

    #[test]
    fn exactly_five_commands_move_a_round_forward() {
        let legal: Vec<(Phase, Input, Phase)> = TABLE
            .iter()
            .filter(|(_, input, _)| *input != Input::Stop)
            .filter_map(|(phase, input, expected)| match expected {
                Moves(to, _) => Some((*phase, *input, *to)),
                _ => None,
            })
            .collect();

        assert_eq!(
            legal,
            [
                (Phase::Open, Input::CalmConfirmed, Phase::Attack),
                (Phase::Attack, Input::AttackApplied, Phase::InProgress),
                (
                    Phase::InProgress,
                    Input::DiagnosisCorrect,
                    Phase::Recovering
                ),
                (Phase::InProgress, Input::Parried, Phase::Finished),
                (Phase::Recovering, Input::SlosGreen, Phase::Finished),
            ]
        );
    }

    #[test]
    fn a_stop_ends_the_round_at_once_in_every_phase_but_finished() {
        let elapsed = Duration::from_secs(5);
        let at = start() + elapsed;

        for config in configs() {
            for (phase, _, _) in TIMEOUTS {
                let step = state(phase).apply(Input::Stop, at, &config).unwrap();

                // Dated when it is given, not at a deadline: the round ends
                // when the operator stopped it.
                assert_eq!(
                    Ok(step),
                    moved(phase, Phase::Finished, at, elapsed, Some(Outcome::Stopped)),
                    "{phase}"
                );
                assert_eq!(Outcome::Stopped.winner(), None);
            }
        }
    }

    #[test]
    fn the_timeout_table_lists_every_phase_but_finished() {
        let phases: Vec<Phase> = TIMEOUTS.iter().map(|(phase, _, _)| *phase).collect();

        assert_eq!(phases, Phase::ALL[..4]);
        assert_eq!(Phase::ALL[4], Phase::Finished);
    }

    #[test]
    fn a_tick_changes_nothing_before_the_deadline() {
        for config in configs() {
            for (phase, _, _) in TIMEOUTS {
                let timeout = config.timeout(phase).unwrap();

                for elapsed in [Duration::ZERO, MS, timeout / 2, timeout - MS] {
                    let actual = state(phase).apply(Input::Tick, start() + elapsed, &config);

                    assert_eq!(actual, unchanged(state(phase)), "{phase} after {elapsed:?}");
                }
            }
        }
    }

    #[test]
    fn a_tick_finishes_the_round_from_the_deadline_on() {
        for config in configs() {
            for (phase, _, outcome) in TIMEOUTS {
                let timeout = config.timeout(phase).unwrap();
                let deadline = start() + timeout;

                // Exactly at the deadline, just after it, and long after it:
                // the round always finishes at the deadline.
                for late_by in [Duration::ZERO, MS, Duration::from_secs(3600)] {
                    let actual = state(phase).apply(Input::Tick, deadline + late_by, &config);

                    assert_eq!(
                        actual,
                        moved(phase, Phase::Finished, deadline, timeout, Some(outcome)),
                        "{phase}, tick {late_by:?} after the deadline"
                    );
                }
            }
        }
    }

    #[test]
    fn a_command_is_applied_until_just_before_the_deadline() {
        for config in configs() {
            for (phase, command, _) in TIMEOUTS {
                let timeout = config.timeout(phase).unwrap();
                let elapsed = timeout - MS;
                let at = start() + elapsed;

                let step = state(phase).apply(command, at, &config).unwrap();
                let transition = step.transition.unwrap();

                assert_eq!(transition.from, phase);
                assert_eq!(transition.at, at);
                assert_eq!(transition.elapsed, elapsed);
                assert_eq!(step.state.since, at);
                assert_ne!(step.state.phase, phase);
            }
        }
    }

    #[test]
    fn a_command_is_refused_from_the_deadline_on() {
        for config in configs() {
            for (phase, command, outcome) in TIMEOUTS {
                let timeout = config.timeout(phase).unwrap();
                let deadline = start() + timeout;

                for late_by in [Duration::ZERO, MS, Duration::from_secs(3600)] {
                    let at = deadline + late_by;

                    assert_eq!(
                        state(phase).apply(command, at, &config),
                        Err(TransitionError::PhaseExpired {
                            phase,
                            input: command,
                            deadline,
                            at,
                        }),
                        "{phase}, {command} {late_by:?} after the deadline"
                    );

                    // The refusal leaves the round where it was: the tick
                    // that follows times it out.
                    assert_eq!(
                        state(phase).apply(Input::Tick, at, &config),
                        moved(phase, Phase::Finished, deadline, timeout, Some(outcome))
                    );
                }
            }
        }
    }

    #[test]
    fn a_stop_after_the_deadline_is_too_late() {
        for config in configs() {
            for (phase, _, outcome) in TIMEOUTS {
                let timeout = config.timeout(phase).unwrap();
                let deadline = start() + timeout;

                assert_eq!(
                    state(phase).apply(Input::Stop, deadline, &config),
                    Err(TransitionError::PhaseExpired {
                        phase,
                        input: Input::Stop,
                        deadline,
                        at: deadline,
                    }),
                    "{phase}"
                );
                // The round timed out first: a tick records it.
                assert_eq!(
                    state(phase).apply(Input::Tick, deadline, &config),
                    moved(phase, Phase::Finished, deadline, timeout, Some(outcome))
                );
            }
        }
    }

    #[test]
    fn an_invalid_command_is_invalid_whatever_the_time() {
        let config = RoundConfig::default();

        for (phase, input, expected) in TABLE {
            if expected != Invalid {
                continue;
            }

            // Before the phase started, inside it, at its deadline and after.
            for at in [
                start() - TimeDelta::seconds(1),
                start(),
                start() + config.max_round_duration(),
                start() + Duration::from_secs(86_400),
            ] {
                assert_eq!(
                    state(phase).apply(input, at, &config),
                    Err(TransitionError::InvalidTransition { phase, input }),
                    "({phase}, {input}) at {at}"
                );
            }
        }
    }

    #[test]
    fn an_input_older_than_the_phase_is_refused() {
        for config in configs() {
            for (phase, command, _) in TIMEOUTS {
                for input in [command, Input::Tick] {
                    for early_by in [TimeDelta::milliseconds(1), TimeDelta::hours(1)] {
                        let at = start() - early_by;

                        assert_eq!(
                            state(phase).apply(input, at, &config),
                            Err(TransitionError::TimeWentBackwards {
                                input,
                                since: start(),
                                at,
                            }),
                            "({phase}, {input}) {early_by} early"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn an_input_at_the_instant_the_phase_started_is_accepted() {
        let config = RoundConfig::default();

        for (phase, command, _) in TIMEOUTS {
            let step = state(phase).apply(command, start(), &config).unwrap();

            assert_eq!(step.transition.unwrap().elapsed, Duration::ZERO);
            assert_eq!(
                state(phase).apply(Input::Tick, start(), &config),
                unchanged(state(phase))
            );
        }
    }

    #[test]
    fn a_zero_timeout_expires_the_phase_as_soon_as_it_is_entered() {
        let config = RoundConfig {
            open_timeout: Duration::ZERO,
            attack_timeout: Duration::ZERO,
            in_progress_timeout: Duration::ZERO,
            recovering_timeout: Duration::ZERO,
        };

        for (phase, command, outcome) in TIMEOUTS {
            assert_eq!(
                state(phase).apply(command, start(), &config),
                Err(TransitionError::PhaseExpired {
                    phase,
                    input: command,
                    deadline: start(),
                    at: start(),
                })
            );
            assert_eq!(
                state(phase).apply(Input::Tick, start(), &config),
                moved(
                    phase,
                    Phase::Finished,
                    start(),
                    Duration::ZERO,
                    Some(outcome)
                )
            );
        }
    }

    #[test]
    fn finished_is_terminal() {
        let finished = state(Phase::Finished);

        for config in configs() {
            assert_eq!(finished.deadline(&config), None);

            // Time never moves a finished round, not even a time before it
            // finished.
            for at in [
                start() - TimeDelta::hours(1),
                start(),
                start() + config.max_round_duration(),
                start() + Duration::from_secs(365 * 86_400),
            ] {
                assert_eq!(
                    finished.apply(Input::Tick, at, &config),
                    unchanged(finished)
                );

                for input in Input::ALL {
                    if input == Input::Tick {
                        continue;
                    }

                    assert_eq!(
                        finished.apply(input, at, &config),
                        Err(TransitionError::InvalidTransition {
                            phase: Phase::Finished,
                            input,
                        })
                    );
                }
            }
        }
    }

    #[test]
    fn a_new_round_is_open() {
        assert_eq!(RoundState::open(start()), state(Phase::Open));
    }

    #[test]
    fn the_deadline_is_the_start_of_the_phase_plus_its_timeout() {
        for config in configs() {
            assert_eq!(
                state(Phase::Open).deadline(&config),
                Some(start() + config.open_timeout)
            );
            assert_eq!(
                state(Phase::Attack).deadline(&config),
                Some(start() + config.attack_timeout)
            );
            assert_eq!(
                state(Phase::InProgress).deadline(&config),
                Some(start() + config.in_progress_timeout)
            );
            assert_eq!(
                state(Phase::Recovering).deadline(&config),
                Some(start() + config.recovering_timeout)
            );
            assert_eq!(state(Phase::Finished).deadline(&config), None);
        }
    }

    #[test]
    fn a_timeout_too_long_to_represent_never_expires() {
        let config = RoundConfig {
            in_progress_timeout: Duration::MAX,
            ..RoundConfig::default()
        };
        let round = state(Phase::InProgress);

        assert_eq!(round.deadline(&config), Some(Timestamp::MAX_UTC));
        assert_eq!(
            round.apply(
                Input::Tick,
                start() + Duration::from_secs(100 * 365 * 86_400),
                &config
            ),
            unchanged(round)
        );
    }

    #[test]
    fn a_full_round_walks_the_five_phases_in_order() {
        let config = RoundConfig::default();
        let opened_at = start();

        let moves = [
            (Input::CalmConfirmed, Duration::from_secs(20)),
            (Input::AttackApplied, Duration::from_secs(35)),
            (Input::DiagnosisCorrect, Duration::from_secs(190)),
            (Input::SlosGreen, Duration::from_secs(75)),
        ];

        let mut round = RoundState::open(opened_at);
        let mut now = opened_at;
        let mut transitions = Vec::new();

        for (command, after) in moves {
            // A tick halfway through never disturbs the round.
            assert_eq!(
                round.apply(Input::Tick, now + after / 2, &config),
                unchanged(round)
            );

            now += after;
            let step = round.apply(command, now, &config).unwrap();
            let transition = step.transition.unwrap();

            assert_eq!(transition.from, round.phase);
            assert_eq!(transition.to, step.state.phase);
            assert_eq!(transition.at, now);
            assert_eq!(transition.elapsed, after);

            transitions.push(transition);
            round = step.state;
        }

        let phases: Vec<Phase> = transitions.iter().map(|t| t.to).collect();
        assert_eq!(phases, Phase::ALL[1..]);

        let outcomes: Vec<Option<Outcome>> = transitions.iter().map(|t| t.outcome).collect();
        assert_eq!(outcomes, [None, None, None, Some(Outcome::Recovered)]);

        assert_eq!(
            round,
            RoundState {
                phase: Phase::Finished,
                since: opened_at + Duration::from_secs(320),
            }
        );
    }

    #[test]
    fn a_round_never_outlasts_the_sum_of_its_timeouts() {
        for config in configs() {
            let opened_at = start();
            let mut round = RoundState::open(opened_at);

            // Leave every phase at the last possible instant, then let the
            // last one time out.
            for (phase, command, _) in &TIMEOUTS[..3] {
                let last_instant = round.deadline(&config).unwrap() - TimeDelta::milliseconds(1);

                assert_eq!(round.phase, *phase);
                round = round.apply(*command, last_instant, &config).unwrap().state;
            }

            let step = round
                .apply(
                    Input::Tick,
                    opened_at + Duration::from_secs(86_400),
                    &config,
                )
                .unwrap();
            let transition = step.transition.unwrap();

            assert_eq!(transition.outcome, Some(Outcome::RecoveringTimedOut));
            assert_eq!(
                (transition.at - opened_at).to_std().unwrap(),
                config.max_round_duration() - 3 * MS
            );
        }
    }

    #[test]
    fn an_outcome_is_set_exactly_when_the_round_finishes() {
        let config = RoundConfig::default();

        for phase in Phase::ALL {
            for input in Input::ALL {
                for elapsed in [Duration::from_secs(1), config.max_round_duration()] {
                    let Ok(Step {
                        state,
                        transition: Some(transition),
                    }) = state(phase).apply(input, start() + elapsed, &config)
                    else {
                        continue;
                    };

                    assert_eq!(transition.to, state.phase);
                    assert_eq!(
                        transition.outcome.is_some(),
                        transition.to == Phase::Finished,
                        "({phase}, {input}) after {elapsed:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn default_timeouts() {
        let config = RoundConfig::default();

        assert_eq!(config.open_timeout, Duration::from_secs(60));
        assert_eq!(config.attack_timeout, Duration::from_secs(120));
        assert_eq!(config.in_progress_timeout, Duration::from_secs(300));
        assert_eq!(config.recovering_timeout, Duration::from_secs(120));
    }

    #[test]
    fn the_default_round_lasts_ten_minutes_at_most() {
        assert_eq!(
            RoundConfig::default().max_round_duration(),
            Duration::from_secs(600)
        );
    }

    #[test]
    fn the_longest_round_is_the_sum_of_the_four_timeouts() {
        assert_eq!(
            custom_config().max_round_duration(),
            Duration::from_millis(48_500)
        );

        let unbounded = RoundConfig {
            attack_timeout: Duration::MAX,
            ..RoundConfig::default()
        };
        assert_eq!(unbounded.max_round_duration(), Duration::MAX);
    }

    #[test]
    fn every_phase_but_finished_has_a_timeout() {
        let config = custom_config();

        let timeouts = Phase::ALL.map(|phase| config.timeout(phase));

        assert_eq!(
            timeouts,
            [
                Some(Duration::from_secs(7)),
                Some(Duration::from_secs(11)),
                Some(Duration::from_millis(13_500)),
                Some(Duration::from_secs(17)),
                None,
            ]
        );
    }

    #[test]
    fn outcomes_name_their_winner_and_the_phase_that_timed_out() {
        let table = [
            (Outcome::Recovered, Some(Side::Blue), None),
            (Outcome::OpenTimedOut, None, Some(Phase::Open)),
            (
                Outcome::AttackTimedOut,
                Some(Side::Blue),
                Some(Phase::Attack),
            ),
            (
                Outcome::InProgressTimedOut,
                Some(Side::Red),
                Some(Phase::InProgress),
            ),
            (
                Outcome::RecoveringTimedOut,
                Some(Side::Red),
                Some(Phase::Recovering),
            ),
            (Outcome::Stopped, None, None),
            (Outcome::Parried, Some(Side::Blue), None),
        ];

        assert_eq!(table.map(|(outcome, _, _)| outcome), Outcome::ALL);

        for (outcome, winner, timed_out_phase) in table {
            assert_eq!(outcome.winner(), winner, "{outcome:?}");
            assert_eq!(outcome.timed_out_phase(), timed_out_phase, "{outcome:?}");
        }
    }

    #[test]
    fn every_timeout_has_its_own_outcome() {
        for (phase, _, outcome) in TIMEOUTS {
            assert_eq!(Outcome::of_timeout_in(phase), Some(outcome));
            assert_eq!(outcome.timed_out_phase(), Some(phase));
        }

        assert_eq!(Outcome::of_timeout_in(Phase::Finished), None);
    }

    #[test]
    fn input_names() {
        let names = Input::ALL.map(Input::as_str);

        assert_eq!(
            names,
            [
                "calm_confirmed",
                "attack_applied",
                "diagnosis_correct",
                "slos_green",
                "parried",
                "stop",
                "tick",
            ]
        );

        for input in Input::ALL {
            assert_eq!(input.to_string(), input.as_str());
        }
    }

    #[test]
    fn error_messages() {
        let since = start();
        let deadline = since + Duration::from_secs(300);

        assert_eq!(
            TransitionError::InvalidTransition {
                phase: Phase::InProgress,
                input: Input::AttackApplied,
            }
            .to_string(),
            "`attack_applied` is not a valid transition for a round in phase `in_progress`"
        );
        assert_eq!(
            TransitionError::PhaseExpired {
                phase: Phase::InProgress,
                input: Input::DiagnosisCorrect,
                deadline,
                at: deadline + Duration::from_secs(2),
            }
            .to_string(),
            "`diagnosis_correct` at 2026-12-07 14:50:02 UTC is too late: \
             phase `in_progress` expired at 2026-12-07 14:50:00 UTC"
        );
        assert_eq!(
            TransitionError::TimeWentBackwards {
                input: Input::Tick,
                since,
                at: since - TimeDelta::seconds(1),
            }
            .to_string(),
            "input `tick` at 2026-12-07 14:44:59 UTC is older than the current phase, \
             entered at 2026-12-07 14:45:00 UTC"
        );
    }
}
