//! What Red's agent did in one round, for the logs and the tournament
//! analysis.

use std::time::Duration;

use common::agent_api::AttackRefusalReason;
use common::{Attack, RoundId};
use thiserror::Error;

use super::answer::InvalidAnswer;
use super::prompt::RedPromptVersion;
use crate::llm::{LlmErrorKind, TokenUsage};

/// Why a turn of Red did not end with an attack of the model accepted by
/// the referee: the clean error of the turn.
///
/// None of these stops the agent: the turn ends, a log line says why, and
/// the next round is played. A misconfigured agent (a key the referee
/// rejects) is a [`RedError`](super::RedError) instead.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RedFailure {
    /// The catalogue allows no attack in this round, or the referee refused
    /// everything it allowed. Nothing more can be submitted.
    #[error("the catalogue allows no attack in this round")]
    NothingAllowed,
    /// Too little time was left before the deadline of the phase to ask the
    /// model (again).
    #[error("too little time was left before the deadline of the phase to ask the model")]
    OutOfTime,
    /// The model, or its provider, declined to answer. Asking the same model
    /// again would be declined again.
    #[error("the model declined to answer (category: {})", .category.as_deref().unwrap_or("none"))]
    ModelRefused {
        /// The policy category the provider gave, if any.
        category: Option<String>,
        /// The explanation the provider gave, if any.
        explanation: Option<String>,
    },
    /// No model could play the round: the model the referee named cannot be
    /// used by the agents (a connection they do not serve, a model the
    /// connection does not offer, no key), or a baseline plays the side.
    /// The model was never asked.
    #[error("no model plays the round (`{model}`): {reason}")]
    NoModel {
        /// What was to play: the model asked for, or the baseline.
        model: String,
        /// Why it cannot.
        reason: String,
    },
    /// The model call failed, and another attempt was either not worth it
    /// or not allowed any more.
    #[error("the model call failed: {message}")]
    ModelFailed {
        /// What kind of failure it was.
        kind: LlmErrorKind,
        /// What the provider or the client said. Never holds a credential.
        message: String,
    },
    /// The last answer of the model was cut by its output limit.
    #[error("the answer of the model was cut by its output limit")]
    Truncated,
    /// The answers of the model gave no attack to submit.
    #[error("no valid attack in {answers} answer(s) of the model; the last one: {last}")]
    InvalidAnswers {
        /// How many answers of the round gave no attack.
        answers: u32,
        /// Why the last one did not.
        last: InvalidAnswer,
    },
    /// The referee refused the last attack submitted.
    #[error("the referee refused the attack ({reason}): {message}")]
    RefusedByReferee {
        /// The rule the referee applied.
        reason: AttackRefusalReason,
        /// What the referee said.
        message: String,
    },
    /// The round finished, or no longer waits for Red: the normal end of a
    /// turn that was overtaken.
    #[error("the round no longer waits for Red: {reason}")]
    OutOfTurn {
        /// What the referee said.
        reason: String,
    },
    /// The referee could not be reached, or answered with an error. Whether
    /// an attack was applied is not known here.
    #[error("the referee did not answer: {error}")]
    RefereeFailed {
        /// The error of the last attempt.
        error: String,
    },
}

impl RedFailure {
    /// Whether the fallback may take over after this failure: the round
    /// still waits for an attack, something may still be submitted, and the
    /// referee answers.
    #[must_use]
    pub const fn allows_fallback(&self) -> bool {
        !matches!(
            self,
            Self::NothingAllowed | Self::OutOfTurn { .. } | Self::RefereeFailed { .. }
        )
    }
}

/// How Red's turn ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedOutcome {
    /// The referee accepted the attack the model chose: the fault is
    /// applied.
    Attacked(Attack),
    /// The model gave no attack the referee accepted, for `model_failure`,
    /// and the referee accepted the fallback's attack instead. Its
    /// justification says so to the spectators.
    FallbackAttacked {
        /// The attack the fallback drew.
        attack: Attack,
        /// Why the model's answers were not enough.
        model_failure: RedFailure,
    },
    /// No attack was accepted: unless the round had already moved on, the
    /// attack phase times out and the round goes to Blue.
    NoAttack {
        /// Why the model's answers gave no accepted attack, or why the model
        /// was not asked.
        failure: RedFailure,
        /// Why the fallback, when it took over, did not get an attack
        /// accepted either. `None` when it is off or did not take over.
        fallback_failure: Option<RedFailure>,
    },
}

/// What Red's agent did in one round: the summary a tournament analysis
/// reads, and the last log line of the turn.
///
/// Every model call of the turn is counted here once, and was recorded once
/// with the usage reporter: [`model_calls`](Self::model_calls) is the number
/// of usage records of the turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedTurn {
    /// The round.
    pub round: RoundId,
    /// Its number in the tournament.
    pub round_number: u32,
    /// The model that played, as usage records name it.
    pub model: String,
    /// The version of the system prompt it played with.
    pub prompt: RedPromptVersion,
    /// How the turn ended.
    pub outcome: RedOutcome,
    /// Model calls made, failed ones included.
    pub model_calls: u32,
    /// Answers of the model that gave no attack to submit: no call of the
    /// tool, or an attack outside the briefing.
    pub invalid_answers: u32,
    /// The reasons of the referee's refusals, in order, the fallback's
    /// included.
    pub referee_refusals: Vec<AttackRefusalReason>,
    /// Different attacks submitted to the referee, the fallback's included.
    /// A request sent again after a lost answer counts once.
    pub submissions: u32,
    /// The observation calls sent to the referee, refused ones included.
    pub observations: u32,
    /// The tokens of the calls whose counts the provider reported.
    pub tokens: TokenUsage,
    /// Calls the provider reported no token counts for.
    pub uncounted_calls: u32,
    /// The time spent waiting for the model, every call added up.
    pub model_time: Duration,
    /// The time from Red's turn starting to its end, on the agent's clock.
    pub duration: Duration,
}

impl RedTurn {
    /// The attack the referee accepted, whoever chose it.
    #[must_use]
    pub const fn attack(&self) -> Option<&Attack> {
        match &self.outcome {
            RedOutcome::Attacked(attack) | RedOutcome::FallbackAttacked { attack, .. } => {
                Some(attack)
            }
            RedOutcome::NoAttack { .. } => None,
        }
    }

    /// Whether the fallback took over after the model failed, whether or not
    /// its attack was accepted. The results of such a round do not measure
    /// the model's choice.
    #[must_use]
    pub const fn fallback_used(&self) -> bool {
        matches!(
            self.outcome,
            RedOutcome::FallbackAttacked { .. }
                | RedOutcome::NoAttack {
                    fallback_failure: Some(_),
                    ..
                }
        )
    }

    /// Why the model did not get an attack accepted; `None` when it did.
    #[must_use]
    pub const fn model_failure(&self) -> Option<&RedFailure> {
        match &self.outcome {
            RedOutcome::Attacked(_) => None,
            RedOutcome::FallbackAttacked { model_failure, .. } => Some(model_failure),
            RedOutcome::NoAttack { failure, .. } => Some(failure),
        }
    }
}

#[cfg(test)]
mod tests {
    use common::{FaultKind, Service};
    use uuid::Uuid;

    use super::*;

    fn attack() -> Attack {
        Attack {
            kind: FaultKind::PacketLoss,
            target: Service::Notifier,
            intensity: Some(30),
            justification: "Blue confuses loss with latency.".to_owned(),
            second: None,
        }
    }

    fn turn(outcome: RedOutcome) -> RedTurn {
        RedTurn {
            round: RoundId(Uuid::nil()),
            round_number: 1,
            model: "claude-sonnet-5-5".to_owned(),
            prompt: RedPromptVersion::V1,
            observations: 0,
            outcome,
            model_calls: 1,
            invalid_answers: 0,
            referee_refusals: Vec::new(),
            submissions: 1,
            tokens: TokenUsage::default(),
            uncounted_calls: 0,
            model_time: Duration::ZERO,
            duration: Duration::ZERO,
        }
    }

    #[test]
    fn the_accessors_tell_who_chose_the_attack_and_why_the_model_did_not() {
        let refused = RedFailure::ModelRefused {
            category: Some("cyber".to_owned()),
            explanation: None,
        };

        let model = turn(RedOutcome::Attacked(attack()));
        assert_eq!(model.attack(), Some(&attack()));
        assert!(!model.fallback_used());
        assert_eq!(model.model_failure(), None);

        let fallback = turn(RedOutcome::FallbackAttacked {
            attack: attack(),
            model_failure: refused.clone(),
        });
        assert_eq!(fallback.attack(), Some(&attack()));
        assert!(fallback.fallback_used());
        assert_eq!(fallback.model_failure(), Some(&refused));

        let both_failed = turn(RedOutcome::NoAttack {
            failure: refused.clone(),
            fallback_failure: Some(RedFailure::NothingAllowed),
        });
        assert_eq!(both_failed.attack(), None);
        assert!(both_failed.fallback_used());
        assert_eq!(both_failed.model_failure(), Some(&refused));

        let alone = turn(RedOutcome::NoAttack {
            failure: RedFailure::OutOfTime,
            fallback_failure: None,
        });
        assert!(!alone.fallback_used());
        assert_eq!(alone.model_failure(), Some(&RedFailure::OutOfTime));
    }

    #[test]
    fn the_fallback_only_takes_over_while_something_can_still_be_submitted() {
        let takes_over = [
            RedFailure::OutOfTime,
            RedFailure::ModelRefused {
                category: None,
                explanation: None,
            },
            RedFailure::ModelFailed {
                kind: LlmErrorKind::QuotaExhausted,
                message: "no credits".to_owned(),
            },
            RedFailure::Truncated,
            RedFailure::NoModel {
                model: "claude-opus-5-5".to_owned(),
                reason: "the `claude_code_session` connection is not supported by the agents"
                    .to_owned(),
            },
            RedFailure::InvalidAnswers {
                answers: 4,
                last: InvalidAnswer::NoToolCall,
            },
            RedFailure::RefusedByReferee {
                reason: AttackRefusalReason::OutOfBounds,
                message: "too strong".to_owned(),
            },
        ];
        for failure in takes_over {
            assert!(failure.allows_fallback(), "{failure}");
        }

        let does_not = [
            RedFailure::NothingAllowed,
            RedFailure::OutOfTurn {
                reason: "round finished".to_owned(),
            },
            RedFailure::RefereeFailed {
                error: "connection refused".to_owned(),
            },
        ];
        for failure in does_not {
            assert!(!failure.allows_fallback(), "{failure}");
        }
    }

    #[test]
    fn failures_read_as_one_line() {
        assert_eq!(
            RedFailure::ModelRefused {
                category: Some("cyber".to_owned()),
                explanation: Some("Declined.".to_owned()),
            }
            .to_string(),
            "the model declined to answer (category: cyber)"
        );
        assert_eq!(
            RedFailure::InvalidAnswers {
                answers: 3,
                last: InvalidAnswer::NoToolCall,
            }
            .to_string(),
            "no valid attack in 3 answer(s) of the model; the last one: the model answered \
             without calling `submit_attack`"
        );
        assert_eq!(
            RedFailure::RefusedByReferee {
                reason: AttackRefusalReason::KindUnavailable,
                message: "`pod_kill` cannot be chosen in this round".to_owned(),
            }
            .to_string(),
            "the referee refused the attack (kind_unavailable): `pod_kill` cannot be chosen in \
             this round"
        );
    }
}
