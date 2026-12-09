//! What Blue's work on a round came to: the outcome, the calls, the cost.

use std::fmt;
use std::time::Duration;

use common::agent_api::{Budget, RoundStatus};
use common::{DiagnosisOutcome, GradedDiagnosis, RefusalReason, RoundId, ToolName};

use super::live::TextStats;
use crate::blue_prompt::BluePromptVersion;
use crate::llm::{LlmErrorKind, TokenUsage, Truncation};
use crate::runbook;

/// Why Blue's work on a round ended.
///
/// After any of them the agent sends nothing more for the round and waits
/// for its next turn, with a new conversation. The first three let the
/// model say a last word, when the configuration allows it
/// ([`BlueConfig::closing_words`](super::BlueConfig::closing_words)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoundEnd {
    /// A declaration was graded `correct`: the referee lifted the fault and
    /// moved the round on to recovery.
    Solved,
    /// The call budget of the round is spent, without a `correct`
    /// declaration.
    CallsExhausted,
    /// The declarations of the round are spent, none of them `correct`.
    AttemptsExhausted,
    /// The deadline of the phase passed, on the referee's clock as the
    /// agent read it. A model call still running then was cancelled.
    TimedOut,
    /// The referee answered `round_finished`: the round ended without
    /// Blue, by a timeout or because the tournament was stopped.
    RoundFinished,
    /// The referee answered `wrong_phase`: the round is no longer waiting
    /// for Blue.
    PhaseChanged,
    /// The model ended its turn without a `correct` declaration, was
    /// reminded that the round was still on, and ended its turn again.
    GaveUp,
    /// The model's answer was cut by a limit. Nothing of it was used.
    Truncated {
        /// Which limit cut it.
        limit: Truncation,
        /// Whether the cut fell inside a tool call.
        in_tool_call: bool,
    },
    /// The provider declined to answer.
    Refused {
        /// The policy category the provider gave, if any.
        category: Option<String>,
    },
    /// A model call failed, and asking again could not help or did not.
    ModelFailed {
        /// What kind of failure the last one was.
        kind: LlmErrorKind,
        /// What the provider or the client said.
        message: String,
    },
    /// The referee did not answer a tool call, even after the request was
    /// sent again, or answered it with an error.
    RefereeFailed {
        /// The last error.
        message: String,
    },
    /// The model made as many calls as
    /// [`BlueConfig::max_turns`](super::BlueConfig::max_turns) allows.
    TurnLimit,
    /// No model could play the round: the model the referee named cannot be
    /// used by the agents, or a baseline other than the runbook is named
    /// (the runbook plays its own rounds). Nothing was asked and nothing was
    /// sent.
    NoModel {
        /// Why.
        reason: String,
    },
    /// The runbook played the round ([`crate::runbook`]) and its rules ran
    /// out without a `correct` declaration: one was graded `wrong`, or the
    /// kinds of its plan or the declarations were spent.
    RunbookUnsolved,
}

impl RoundEnd {
    /// A short name for logs and tables, e.g. `solved`, `timed_out`.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Solved => "solved",
            Self::CallsExhausted => "calls_exhausted",
            Self::AttemptsExhausted => "attempts_exhausted",
            Self::TimedOut => "timed_out",
            Self::RoundFinished => "round_finished",
            Self::PhaseChanged => "phase_changed",
            Self::GaveUp => "gave_up",
            Self::Truncated { .. } => "truncated",
            Self::Refused { .. } => "refused",
            Self::ModelFailed { .. } => "model_failed",
            Self::RefereeFailed { .. } => "referee_failed",
            Self::TurnLimit => "turn_limit",
            Self::NoModel { .. } => "no_model",
            Self::RunbookUnsolved => "runbook_unsolved",
        }
    }

    /// Whether the round is over for the model in a way its prompt tells
    /// it about, so that it can be asked for its closing words.
    pub(super) const fn invites_closing_words(&self) -> bool {
        matches!(
            self,
            Self::Solved | Self::CallsExhausted | Self::AttemptsExhausted
        )
    }
}

impl fmt::Display for RoundEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What became of the tool calls the model asked for in a round.
///
/// Every call is in exactly one of `allowed`, `refused`, `not_sent` and
/// `lost` ([`CallStats::is_balanced`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CallStats {
    /// Tool calls the model asked for.
    pub requested: u32,
    /// Calls the referee allowed: the tool ran, or the declaration was
    /// graded.
    pub allowed: u32,
    /// Among the allowed calls, those whose tool failed to run.
    pub failed: u32,
    /// Calls the referee refused, each listed in
    /// [`RoundSummary::refusals`].
    pub refused: u32,
    /// Calls the loop answered itself without sending them: beyond the
    /// calls run for one turn, after the end of the round in the same
    /// turn, with a quota the referee had said was spent, or with arguments
    /// that are not an object. They cost nothing.
    pub not_sent: u32,
    /// Calls sent that got no ruling: the round ended, or the referee
    /// failed.
    pub lost: u32,
}

impl CallStats {
    /// Whether every call asked for is accounted for once.
    #[must_use]
    pub const fn is_balanced(&self) -> bool {
        self.requested
            == self
                .allowed
                .saturating_add(self.refused)
                .saturating_add(self.not_sent)
                .saturating_add(self.lost)
    }
}

/// A call the referee refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedCall {
    /// The tool, as the model named it.
    pub tool: ToolName,
    /// Why the referee refused it.
    pub reason: RefusalReason,
}

/// Blue's work on one round, as the agent saw it: what the reliability
/// check (M4-14) aggregates over runs.
///
/// The referee keeps the authoritative record (every tool call, every
/// grade, every usage record); this is the agent's side of it, with the
/// times the referee cannot measure.
#[derive(Debug, Clone, PartialEq)]
pub struct RoundSummary {
    /// The round.
    pub round: RoundId,
    /// Its number in its tournament.
    pub round_number: u32,
    /// The model that played, as usage records name it.
    pub model: String,
    /// The version of the system prompt it was given.
    pub prompt: BluePromptVersion,
    /// Why the work ended.
    pub end: RoundEnd,
    /// Every graded declaration, in order.
    pub diagnoses: Vec<GradedDiagnosis>,
    /// What became of the tool calls.
    pub calls: CallStats,
    /// The refused calls, in order.
    pub refusals: Vec<RefusedCall>,
    /// The budget the referee reported last.
    pub budget: Budget,
    /// Model calls made, those that failed or were cancelled included. Each
    /// one that reached the provider has its usage record.
    pub turns: u32,
    /// The reminders sent: 0 or 1.
    pub reminders: u32,
    /// The tokens of the calls that reported their counts, added up.
    pub tokens: TokenUsage,
    /// Model calls recorded without token counts: their provider said
    /// nothing, or they were cancelled at the deadline.
    pub uncounted_turns: u32,
    /// The estimated cost of the calls, in millionths of a US dollar, as
    /// their usage records say.
    pub cost_micro_usd: u64,
    /// Time spent waiting for the model, added up over its calls.
    pub model_time: Duration,
    /// From the moment the agent learned it was its turn to the end of its
    /// work on the round, the closing words included.
    pub duration: Duration,
    /// From the same moment to the `correct` grade, when there was one.
    pub time_to_solve: Option<Duration>,
    /// What became of the live text.
    pub text: TextStats,
}

impl RoundSummary {
    /// The summary of a round Blue did not play: no call, no token, no
    /// text, the budget the status gave.
    #[must_use]
    pub(super) fn without_model(
        status: &RoundStatus,
        model: String,
        prompt: BluePromptVersion,
        end: RoundEnd,
    ) -> Self {
        Self {
            round: status.round.id,
            round_number: status.round.number,
            model,
            prompt,
            end,
            diagnoses: Vec::new(),
            calls: CallStats::default(),
            refusals: Vec::new(),
            budget: status.budget,
            turns: 0,
            reminders: 0,
            tokens: TokenUsage::default(),
            uncounted_turns: 0,
            cost_micro_usd: 0,
            model_time: Duration::ZERO,
            duration: Duration::ZERO,
            time_to_solve: None,
            text: TextStats::default(),
        }
    }

    /// The summary of a round the runbook played: `turn`, which took
    /// `duration`. No model, no token, no cost.
    #[must_use]
    pub(super) fn of_runbook(
        status: &RoundStatus,
        prompt: BluePromptVersion,
        turn: &runbook::Turn,
        duration: Duration,
    ) -> Self {
        let end = match turn.end {
            runbook::TurnEnd::Solved => RoundEnd::Solved,
            runbook::TurnEnd::Unsolved => RoundEnd::RunbookUnsolved,
            runbook::TurnEnd::OutOfTurn => RoundEnd::RoundFinished,
            runbook::TurnEnd::RefereeFailed => RoundEnd::RefereeFailed {
                message: "the referee did not answer a call of the runbook".to_owned(),
            },
        };
        let refused = u32::try_from(turn.refusals.len()).unwrap_or(u32::MAX);
        let calls = CallStats {
            requested: turn.calls,
            allowed: turn.calls.saturating_sub(refused),
            refused,
            ..CallStats::default()
        };
        Self {
            diagnoses: turn.declarations.clone(),
            calls,
            refusals: turn
                .refusals
                .iter()
                .map(|(tool, reason)| RefusedCall {
                    tool: tool.clone(),
                    reason: *reason,
                })
                .collect(),
            duration,
            ..Self::without_model(status, "runbook".to_owned(), prompt, end)
        }
    }

    /// Whether a declaration was graded `correct`.
    #[must_use]
    pub fn solved(&self) -> bool {
        self.end == RoundEnd::Solved
    }

    /// The grade of the last declaration, `None` when there was none.
    #[must_use]
    pub fn outcome(&self) -> Option<DiagnosisOutcome> {
        self.diagnoses.last().map(|graded| graded.outcome)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use common::{Diagnosis, FaultKind, Service};

    use super::*;

    #[test]
    fn every_end_has_its_own_name() {
        let ends = [
            RoundEnd::Solved,
            RoundEnd::CallsExhausted,
            RoundEnd::AttemptsExhausted,
            RoundEnd::TimedOut,
            RoundEnd::RoundFinished,
            RoundEnd::PhaseChanged,
            RoundEnd::GaveUp,
            RoundEnd::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: false,
            },
            RoundEnd::Refused { category: None },
            RoundEnd::ModelFailed {
                kind: LlmErrorKind::Rejected,
                message: String::new(),
            },
            RoundEnd::RefereeFailed {
                message: String::new(),
            },
            RoundEnd::TurnLimit,
        ];

        let names: BTreeSet<&str> = ends.iter().map(RoundEnd::as_str).collect();
        assert_eq!(names.len(), ends.len());
        assert_eq!(RoundEnd::TimedOut.to_string(), "timed_out");
        let invited: Vec<&str> = ends
            .iter()
            .filter(|end| end.invites_closing_words())
            .map(RoundEnd::as_str)
            .collect();
        assert_eq!(invited, ["solved", "calls_exhausted", "attempts_exhausted"]);
    }

    #[test]
    fn calls_balance_when_each_is_counted_once() {
        let calls = CallStats {
            requested: 7,
            allowed: 3,
            failed: 1,
            refused: 2,
            not_sent: 1,
            lost: 1,
        };
        assert!(calls.is_balanced());
        assert!(!CallStats {
            requested: 8,
            ..calls
        }
        .is_balanced());
    }

    #[test]
    fn the_outcome_is_the_grade_of_the_last_declaration() {
        let graded = |outcome, attempt| GradedDiagnosis {
            diagnosis: Diagnosis {
                service: Service::Tasks,
                kind: FaultKind::PacketLoss,
            },
            outcome,
            attempt,
            attempts_left: 3 - attempt,
        };
        let mut summary = RoundSummary {
            round: RoundId(uuid::Uuid::nil()),
            round_number: 1,
            model: "claude-opus-5-5".to_owned(),
            prompt: BluePromptVersion::V1,
            end: RoundEnd::GaveUp,
            diagnoses: Vec::new(),
            calls: CallStats::default(),
            refusals: Vec::new(),
            budget: Budget::default(),
            turns: 0,
            reminders: 0,
            tokens: TokenUsage::default(),
            uncounted_turns: 0,
            cost_micro_usd: 0,
            model_time: Duration::ZERO,
            duration: Duration::ZERO,
            time_to_solve: None,
            text: TextStats::default(),
        };
        assert_eq!(summary.outcome(), None);
        assert!(!summary.solved());

        summary.diagnoses = vec![
            graded(DiagnosisOutcome::Wrong, 1),
            graded(DiagnosisOutcome::Correct, 2),
        ];
        summary.end = RoundEnd::Solved;
        assert_eq!(summary.outcome(), Some(DiagnosisOutcome::Correct));
        assert!(summary.solved());
    }
}
