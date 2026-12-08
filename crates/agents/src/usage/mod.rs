//! Usage accounting: what each model call cost.
//!
//! One call to [`Llm::turn`](crate::llm::Llm::turn) is one model call. Its
//! [`CallUsage`](crate::llm::CallUsage), in [`Turn::usage`] when the turn
//! returns and in [`LlmError::usage`] when it fails after a request was
//! made, becomes one [`LlmUsage`](common::LlmUsage) record with an estimated
//! cost ([`PriceTable::price_call`]).
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`PriceTable`] | The price of each model: built in, corrected by [`LLM_PRICES`], and the rule for the models it does not list |
//! | [`Price`], [`Rates`], [`ModelPrice`], [`LongPrompt`] | A price per token, the rates of one call, the one or two rate cards of a model |
//! | [`PricedCall`] | The record of one call, with how its cost was obtained ([`CostBasis`]) |
//!
//! # The estimate
//!
//! - **Prices.** [`PriceTable::built_in`] holds the published prices of the
//!   four Claude models of the roadmap ([`BUILT_IN_PRICES_SOURCE`], read on
//!   [`BUILT_IN_PRICES_AS_OF`]), with cache writes at the five-minute rate.
//!   [`LLM_PRICES`] corrects a price or adds a model without a release: see
//!   [`PriceTable::from_env`] for its format.
//! - **Integers.** A price is a whole number of micro-dollars per million
//!   tokens, which is also its price per token in pico-dollars, so the exact
//!   cost of a call is a whole number of pico-dollars. No floating-point
//!   value is involved, from the prices to the record.
//! - **Rounding.** That exact cost is converted once per call to
//!   micro-dollars, the unit of the record, rounded up
//!   ([`micro_usd_rounded_up`]). A record is never below the published
//!   price, and above it by less than one micro-dollar: over a tournament of
//!   10,000 calls the records add up to less than one cent more than the
//!   exact cost. The referee adds integers, so the total of a round is
//!   exactly the sum of its records.
//! - **Long prompts.** Haiku 5.5 has a second rate card for prompts over
//!   100,000 tokens. The length counts every input token, cache writes and
//!   reads included, and the second card then prices every kind of token of
//!   the call, its output included ([`ModelPrice::rates_for`]).
//!
//! # When there is no price or no count
//!
//! Every call gets its one record, whatever is missing:
//!
//! | Case | Tokens | Cost | Basis |
//! | --- | --- | --- | --- |
//! | A model the table lists | as reported | at its rates | [`CostBasis::Table`] |
//! | A local model: not in the table, not `claude-*` | as reported | zero: it spends no credits | [`CostBasis::Local`] |
//! | A Claude model the table does not list | as reported | at the highest rate of each kind in the table: an upper bound, never zero | [`CostBasis::Fallback`] |
//! | No token counts | zero | zero | that of the model, with [`PricedCall::counted`] false |
//!
//! A call without counts is one the provider said nothing about: a request
//! answered with an error status, a stream cut before its first event, a
//! local model that sends no counters. Its record keeps the call, its model
//! and its duration; what it consumed, if anything, is not known.
//!
//! [`Turn::usage`]: crate::llm::Turn::usage
//! [`LlmError::usage`]: crate::llm::LlmError::usage

mod price;
mod record;
mod table;

pub use price::{
    micro_usd_rounded_up, prompt_tokens, LongPrompt, ModelPrice, Price, PriceError, Rates,
};
pub use record::PricedCall;
pub use table::{
    is_claude_model, Cost, CostBasis, PriceTable, PriceTableError, BUILT_IN_PRICES_AS_OF,
    BUILT_IN_PRICES_SOURCE, LLM_PRICES,
};
