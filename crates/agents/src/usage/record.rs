//! From what one model call cost to the record the referee stores.

use std::time::Duration;

use common::{LlmUsage, RoundId, Side};

use super::table::{CostBasis, PriceTable};
use crate::llm::CallUsage;

/// The usage record of one model call, priced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PricedCall {
    /// The record, as `POST /agents/usage` receives it.
    pub usage: LlmUsage,
    /// How `usage.cost_micro_usd` was obtained.
    pub basis: CostBasis,
    /// Whether the provider reported token counts. Without them the four
    /// counts and the cost of the record are zero.
    pub counted: bool,
}

impl PriceTable {
    /// The record of `call`, made for `round` by `side`.
    ///
    /// The token counts are those of the call; a call without counts is
    /// recorded with zero tokens of each kind and therefore a zero cost,
    /// whatever its [`CostBasis`]. The duration is in whole milliseconds,
    /// rounded down.
    #[must_use]
    pub fn price_call(&self, round: RoundId, side: Side, call: &CallUsage) -> PricedCall {
        let tokens = call.tokens.unwrap_or_default();
        let cost = self.cost(&call.model, &tokens);
        PricedCall {
            usage: LlmUsage {
                round_id: round,
                side,
                model: call.model.clone(),
                input_tokens: tokens.input_tokens,
                output_tokens: tokens.output_tokens,
                cache_creation_input_tokens: tokens.cache_creation_input_tokens,
                cache_read_input_tokens: tokens.cache_read_input_tokens,
                duration_ms: whole_millis(call.duration),
                cost_micro_usd: cost.micro_usd,
            },
            basis: cost.basis,
            counted: call.tokens.is_some(),
        }
    }
}

/// A duration in whole milliseconds, rounded down; `u64::MAX` beyond.
fn whole_millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use crate::llm::TokenUsage;

    use super::*;

    fn round() -> RoundId {
        "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01".parse().unwrap()
    }

    fn call(model: &str, tokens: Option<TokenUsage>) -> CallUsage {
        CallUsage {
            model: model.to_owned(),
            tokens,
            duration: Duration::from_micros(2_150_900),
        }
    }

    const TOKENS: TokenUsage = TokenUsage {
        input_tokens: 3120,
        output_tokens: 240,
        cache_creation_input_tokens: 500,
        cache_read_input_tokens: 1800,
    };

    #[test]
    fn a_call_becomes_the_record_of_its_round_and_side() {
        let priced = PriceTable::built_in().price_call(
            round(),
            Side::Blue,
            &call("claude-opus-5-5", Some(TOKENS)),
        );

        assert_eq!(
            priced,
            PricedCall {
                usage: LlmUsage {
                    round_id: round(),
                    side: Side::Blue,
                    model: "claude-opus-5-5".to_owned(),
                    input_tokens: 3120,
                    output_tokens: 240,
                    cache_creation_input_tokens: 500,
                    cache_read_input_tokens: 1800,
                    duration_ms: 2150,
                    // 12,480 + 4,800 + 2,500 (cache writes at $5) + 360.
                    cost_micro_usd: 20_140,
                },
                basis: CostBasis::Table,
                counted: true,
            }
        );
    }

    #[test]
    fn each_model_and_side_is_kept_as_given() {
        let table = PriceTable::built_in();

        for side in [Side::Red, Side::Blue] {
            for model in [
                "claude-sonnet-5-5",
                "claude-haiku-5-5",
                "claude-fable-5-2",
                "llama3.3",
            ] {
                let priced = table.price_call(round(), side, &call(model, Some(TOKENS)));
                assert_eq!(priced.usage.side, side);
                assert_eq!(priced.usage.model, model);
                assert_eq!(priced.usage.total_tokens(), TOKENS.total());
                assert_eq!(
                    priced.usage.cost_micro_usd,
                    table.cost(model, &TOKENS).micro_usd
                );
            }
        }
    }

    #[test]
    fn a_call_without_counts_is_recorded_with_zero_tokens_and_zero_cost() {
        let table = PriceTable::built_in();

        let cases = [
            ("claude-opus-5-5", CostBasis::Table),
            ("claude-opus-9", CostBasis::Fallback),
            ("llama3.3", CostBasis::Local),
        ];
        for (model, basis) in cases {
            let priced = table.price_call(round(), Side::Red, &call(model, None));

            assert!(!priced.counted, "{model}");
            assert_eq!(priced.basis, basis, "{model}");
            assert_eq!(priced.usage.total_tokens(), 0, "{model}");
            assert_eq!(priced.usage.cost_micro_usd, 0, "{model}");
            assert_eq!(priced.usage.duration_ms, 2150, "{model}");
        }
    }

    #[test]
    fn unknown_models_are_priced_by_their_kind() {
        let table = PriceTable::built_in();

        let local = table.price_call(round(), Side::Blue, &call("llama3.3", Some(TOKENS)));
        assert_eq!(
            (local.basis, local.usage.cost_micro_usd),
            (CostBasis::Local, 0)
        );

        let renamed = table.price_call(round(), Side::Blue, &call("claude-opus-9", Some(TOKENS)));
        assert_eq!(renamed.basis, CostBasis::Fallback);
        // At Fable 5.2's rates: 24,960 + 9,600 + 5,000 + 360.
        assert_eq!(renamed.usage.cost_micro_usd, 39_920);
    }

    #[test]
    fn durations_are_whole_milliseconds() {
        assert_eq!(whole_millis(Duration::from_micros(999)), 0);
        assert_eq!(whole_millis(Duration::from_millis(2150)), 2150);
        assert_eq!(whole_millis(Duration::MAX), u64::MAX);
    }
}
