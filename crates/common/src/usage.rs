//! Token usage of the agents' model calls.

use serde::{Deserialize, Serialize};

use crate::{RoundId, Side};

/// The usage of one model call made by an agent.
///
/// An agent reports exactly one record per call to `POST /agents/usage`; the
/// referee stores it and re-emits it as the `llm.usage` event.
///
/// The four token counts mirror the `usage` object of the Claude Messages API
/// and do not overlap: `input_tokens` excludes the tokens written to or read
/// from the prompt cache. Models without a prompt cache report `0` for both
/// cache counts.
///
/// ```json
/// {
///   "round_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
///   "side": "blue",
///   "model": "claude-opus-5-5",
///   "input_tokens": 3120,
///   "output_tokens": 240,
///   "cache_creation_input_tokens": 0,
///   "cache_read_input_tokens": 1800,
///   "duration_ms": 2150,
///   "cost_micro_usd": 17640
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LlmUsage {
    /// The round the call was made for.
    pub round_id: RoundId,
    /// The side whose agent made the call.
    pub side: Side,
    /// Identifier of the model that answered, e.g. `"claude-opus-5-5"`,
    /// `"claude-sonnet-5-5"`, `"claude-haiku-5-5"`, `"claude-fable-5-2"`, or
    /// the name of a local Ollama model.
    pub model: String,
    /// Input tokens that were neither written to nor read from the cache.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Input tokens written to the prompt cache by this call.
    pub cache_creation_input_tokens: u64,
    /// Input tokens read from the prompt cache by this call.
    pub cache_read_input_tokens: u64,
    /// Wall-clock duration of the call, in milliseconds.
    pub duration_ms: u64,
    /// Estimated cost of the call in millionths of a US dollar (`17640` is
    /// $0.01764). An integer, so that the total of a round is exactly the sum
    /// of its calls.
    pub cost_micro_usd: u64,
}

impl LlmUsage {
    /// All the tokens of the call: input, output, cache writes and cache
    /// reads.
    #[must_use]
    pub const fn total_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cache_creation_input_tokens)
            .saturating_add(self.cache_read_input_tokens)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::LlmUsage;
    use crate::testing::{assert_json, round_id, ROUND_ID};
    use crate::Side;

    fn usage() -> LlmUsage {
        LlmUsage {
            round_id: round_id(),
            side: Side::Blue,
            model: "claude-opus-5-5".to_owned(),
            input_tokens: 3120,
            output_tokens: 240,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 1800,
            duration_ms: 2150,
            cost_micro_usd: 17640,
        }
    }

    #[test]
    fn llm_usage_json() {
        assert_json(
            &usage(),
            json!({
                "round_id": ROUND_ID,
                "side": "blue",
                "model": "claude-opus-5-5",
                "input_tokens": 3120,
                "output_tokens": 240,
                "cache_creation_input_tokens": 0,
                "cache_read_input_tokens": 1800,
                "duration_ms": 2150,
                "cost_micro_usd": 17640
            }),
        );
    }

    #[test]
    fn token_counts_cannot_be_negative_or_fractional() {
        let mut negative = serde_json::to_value(usage()).unwrap();
        negative["input_tokens"] = json!(-1);
        let mut fractional = serde_json::to_value(usage()).unwrap();
        fractional["cost_micro_usd"] = json!(0.5);

        assert!(serde_json::from_value::<LlmUsage>(negative).is_err());
        assert!(serde_json::from_value::<LlmUsage>(fractional).is_err());
    }

    #[test]
    fn total_tokens_adds_the_four_counts() {
        assert_eq!(usage().total_tokens(), 3120 + 240 + 1800);

        let with_cache_write = LlmUsage {
            cache_creation_input_tokens: 500,
            ..usage()
        };
        assert_eq!(with_cache_write.total_tokens(), 3120 + 240 + 500 + 1800);
    }

    #[test]
    fn total_tokens_saturates_instead_of_overflowing() {
        let huge = LlmUsage {
            input_tokens: u64::MAX,
            ..usage()
        };

        assert_eq!(huge.total_tokens(), u64::MAX);
    }
}
