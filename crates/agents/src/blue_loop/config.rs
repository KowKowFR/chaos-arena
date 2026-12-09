//! What the Blue agent is set up with: its prompt and the limits of a round.

use std::time::Duration;

use crate::blue_prompt::{BluePromptInput, BluePromptVersion};
use crate::referee_client::DEFAULT_POLL;
use crate::runbook::RunbookConfig;

/// Default of [`BlueConfig::max_turns`].
pub const DEFAULT_MAX_TURNS: u32 = 40;

/// Default of [`BlueConfig::max_calls_per_turn`].
pub const DEFAULT_MAX_CALLS_PER_TURN: u32 = 6;

/// Default of [`BlueConfig::max_chunk_chars`].
pub const DEFAULT_MAX_CHUNK_CHARS: usize = 2_000;

/// Default of [`BlueConfig::model_retries`].
pub const DEFAULT_MODEL_RETRIES: u32 = 2;

/// Default of [`BlueConfig::resend_limit`].
pub const DEFAULT_RESEND_LIMIT: u32 = 3;

/// The configuration of the Blue agent.
///
/// [`BlueConfig::new`] takes the values of the prompt's placeholders, the
/// only thing without a default, and sets every limit to its default:
///
/// | Limit | Default | What it bounds |
/// | --- | --- | --- |
/// | time | the phase deadline | Everything Blue does in a round, model calls included |
/// | [`max_turns`](Self::max_turns) | 40 | Model calls in one round |
/// | [`max_calls_per_turn`](Self::max_calls_per_turn) | 6 | Tool calls run for one model turn |
/// | [`max_chunk_chars`](Self::max_chunk_chars) | 2,000 | Characters of one chunk of live text |
/// | [`model_retries`](Self::model_retries) | 2 | Model calls asked again after a transient failure, per round |
/// | [`resend_limit`](Self::resend_limit) | 3 | Times one tool call is sent again after the referee client gave up on it |
///
/// The time of a round is not a setting: it is the deadline the referee
/// gives the phase, read against the referee's clock. A round that comes
/// without one gets [`BluePromptInput::round_time_limit`], the time the
/// model is told it has.
#[derive(Debug, Clone, PartialEq)]
pub struct BlueConfig {
    /// The version of Blue's system prompt. Record it with the results.
    pub prompt: BluePromptVersion,
    /// The values of the prompt's placeholders: constants of a tournament,
    /// so that the system prompt is the same from one round to the next.
    pub prompt_input: BluePromptInput,
    /// Most model calls in one round, those that failed, the answer to the
    /// reminder and the closing words included. When it is reached the
    /// round ends for Blue.
    pub max_turns: u32,
    /// Most tool calls run for one model turn; `0` is taken as `1`. A model
    /// may ask for several calls at once, and each one spends a call of the
    /// referee's budget: the calls beyond this limit are answered "not run"
    /// without being sent, and cost nothing.
    pub max_calls_per_turn: u32,
    /// Most characters in one chunk of live text; `0` is taken as `1`.
    /// Longer text goes out in several chunks.
    pub max_chunk_chars: usize,
    /// How many model calls of a round are asked again after a failure
    /// another attempt can clear (an overloaded provider, a stream cut in
    /// the middle, an answer that could not be read).
    pub model_retries: u32,
    /// How many times one tool call is sent again, with the same idempotency
    /// key, when the referee client could not get an answer to it. The
    /// client has its own retries before that.
    pub resend_limit: u32,
    /// Whether the model gets one last turn, in which no tool runs, to
    /// conclude once the round is over for it: its declaration was graded
    /// `correct`, or its calls or its declarations are spent. Its prompt
    /// asks it to say what it found, for the spectators.
    pub closing_words: bool,
    /// How long one request that waits for Blue's turn may be held by the
    /// referee.
    pub poll: Duration,
    /// How the runbook plays the rounds whose player is the runbook
    /// (`RoundStatus::player`): see [`crate::runbook`].
    pub runbook: RunbookConfig,
}

impl BlueConfig {
    /// A configuration with these placeholder values, the default prompt
    /// version and the default limits.
    #[must_use]
    pub fn new(prompt_input: BluePromptInput) -> Self {
        Self {
            prompt: BluePromptVersion::DEFAULT,
            prompt_input,
            max_turns: DEFAULT_MAX_TURNS,
            max_calls_per_turn: DEFAULT_MAX_CALLS_PER_TURN,
            max_chunk_chars: DEFAULT_MAX_CHUNK_CHARS,
            model_retries: DEFAULT_MODEL_RETRIES,
            resend_limit: DEFAULT_RESEND_LIMIT,
            closing_words: true,
            poll: DEFAULT_POLL,
            runbook: RunbookConfig::default(),
        }
    }

    /// [`max_calls_per_turn`](Self::max_calls_per_turn), at least 1.
    pub(super) fn calls_per_turn(&self) -> usize {
        usize::try_from(self.max_calls_per_turn.max(1)).unwrap_or(usize::MAX)
    }

    /// [`max_chunk_chars`](Self::max_chunk_chars), at least 1.
    pub(super) fn chunk_chars(&self) -> usize {
        self.max_chunk_chars.max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> BluePromptInput {
        BluePromptInput {
            round_time_limit: Duration::from_secs(300),
            error_rate_threshold: 0.01,
            latency_p95_threshold: Duration::from_millis(150),
            service_latency_series: "slo:service_latency_p95:30s".to_owned(),
            scoring_table: "Scored by the referee.".to_owned(),
        }
    }

    #[test]
    fn a_new_configuration_has_the_documented_defaults() {
        let config = BlueConfig::new(input());

        assert_eq!(config.prompt, BluePromptVersion::DEFAULT);
        assert_eq!(config.prompt_input, input());
        assert_eq!(config.max_turns, 40);
        assert_eq!(config.max_calls_per_turn, 6);
        assert_eq!(config.max_chunk_chars, 2_000);
        assert_eq!(config.model_retries, 2);
        assert_eq!(config.resend_limit, 3);
        assert!(config.closing_words);
        assert_eq!(config.poll, DEFAULT_POLL);
    }

    #[test]
    fn limits_of_zero_are_taken_as_one() {
        let config = BlueConfig {
            max_calls_per_turn: 0,
            max_chunk_chars: 0,
            ..BlueConfig::new(input())
        };

        assert_eq!(config.calls_per_turn(), 1);
        assert_eq!(config.chunk_chars(), 1);
        assert_eq!(BlueConfig::new(input()).calls_per_turn(), 6);
        assert_eq!(BlueConfig::new(input()).chunk_chars(), 2_000);
    }
}
