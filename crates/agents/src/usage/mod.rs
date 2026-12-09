//! Usage accounting: what each model call cost, reported to the referee
//! exactly once.
//!
//! One call to [`Llm::turn`](crate::llm::Llm::turn) is one model call. Its
//! [`CallUsage`](crate::llm::CallUsage), in [`Turn::usage`] when the turn
//! returns and in [`LlmError::usage`] when it fails after a request was
//! made, becomes one [`LlmUsage`](common::LlmUsage) record with an estimated
//! cost. The record goes to the referee (`POST /agents/usage`), which stores
//! it once per idempotency key and adds it to the totals of its round.
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`PriceTable`] | The price of each model: built in, corrected by [`LLM_PRICES`], and the rule for the models it does not list |
//! | [`Price`], [`Rates`], [`ModelPrice`], [`LongPrompt`] | A price per token, the rates of one call, the one or two rate cards of a model |
//! | [`PricedCall`] | The record of one call, with how its cost was obtained ([`CostBasis`]) |
//! | [`UsageReporter`] | Draws the key of each call, queues its record and delivers it in the background |
//! | [`UsageStats`] | What a reporter recorded, delivered or refused, and which costs are not backed by a price and counts |
//!
//! # In a loop
//!
//! ```
//! use std::time::Duration;
//!
//! use agents::llm::fake::{FakeLlm, ScriptedTurn};
//! use agents::llm::{Conversation, NoLiveText, Step};
//! use agents::referee_client::fake::FakeReferee;
//! use agents::usage::{PriceTable, ReporterOptions, UsageReporter};
//! use common::{Attack, FaultKind, Service, Side};
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let referee = FakeReferee::new();
//! # let round = referee.start_round_with_fault(Attack {
//! #     kind: FaultKind::PacketLoss,
//! #     target: Service::Notifier,
//! #     intensity: Some(30),
//! #     justification: "Scripted.".to_owned(),
//! #     second: None,
//! # });
//! # let model = FakeLlm::new("claude-opus-5-5");
//! # model.script([ScriptedTurn::answer("The notifier drops packets.")]);
//! // Once, when the process starts: the prices, then the reporter of the side.
//! let prices = PriceTable::from_env()?;
//! let usage = UsageReporter::start(referee.client(Side::Blue), prices, ReporterOptions::default())?;
//!
//! // In the loop, after every turn, whatever its outcome.
//! let mut conversation = Conversation::new("You are on call.", [], "The error rate is rising.");
//! let outcome = conversation.turn(&model, &mut NoLiveText).await;
//! usage.record_turn(round, Side::Blue, &outcome);
//! let turn = outcome?;
//! assert!(matches!(turn.step, Step::Finished { .. }));
//!
//! // Once, when the process stops.
//! let summary = usage.shutdown(Duration::from_secs(10)).await;
//! assert!(summary.undelivered.is_empty());
//! // 1,000 input tokens at $4 and 100 output tokens at $20 per million.
//! assert_eq!(referee.usages()[0].cost_micro_usd, 6_000);
//! # Ok(())
//! # }
//! ```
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
//! | Case | Tokens | Cost | Flag |
//! | --- | --- | --- | --- |
//! | A model the table lists | as reported | at its rates | none |
//! | A local model: not in the table, not `claude-*` | as reported | zero: it spends no credits | [`UsageStats::local`] |
//! | A Claude model the table does not list | as reported | at the highest rate of each kind in the table: an upper bound, never zero | a WARN line, and [`UsageStats::fallback_priced`] |
//! | No token counts | zero | zero | a WARN line for a Claude model, and [`UsageStats::uncounted`] |
//!
//! A call without counts is one the provider said nothing about: a request
//! answered with an error status, a stream cut before its first event, a
//! local model that sends no counters. Its record keeps the call, its model
//! and its duration; what it consumed, if anything, is not known.
//!
//! # Exactly once
//!
//! - **One key per call.** [`UsageReporter::record`] draws the key of the
//!   call and prices the record once; every attempt to deliver it sends that
//!   key and that body. The referee stores a key once and answers a repeat
//!   from its store, so a lost response never makes a second record, and
//!   the attempts go on until an answer comes, so a lost request never
//!   leaves none.
//! - **Failed turns count.** [`UsageReporter::record_turn`] records a turn
//!   that failed after a request was made like any other: it was a call. It
//!   records nothing for a turn that sent nothing.
//! - **The game never waits.** Recording only queues. A background task
//!   sends the queue; the referee client retries a failed request a few
//!   times itself, then the task tries again with the same key after 1 s,
//!   2 s, 4 s and so on up to 30 s, for as long as the process runs.
//! - **Nothing is dropped silently.** A record the referee refuses for good
//!   (an error status other than 408, 429 and 5xx: an unknown round, the
//!   other side, a malformed body) cannot be delivered by trying again: it is
//!   dropped, logged at ERROR with its key and body, and counted in
//!   [`UsageStats::rejected`]. A record that comes while the queue is full
//!   (10,000 records by default) or after the shutdown is logged the same
//!   way and counted in [`UsageStats::dropped`]. [`UsageReporter::shutdown`]
//!   flushes the queue within a deadline and returns what it could not
//!   deliver, logged the same way.
//!
//! # What a crash loses
//!
//! The queue is in memory. If the process dies without a shutdown:
//!
//! - the records still queued are lost to the process: in normal operation
//!   at most the calls of the last milliseconds, while the referee is
//!   unreachable every call since it became so. Each was logged at INFO with
//!   its key and every field when it was recorded, and at WARN with its body
//!   when an attempt failed: replayed with its key, it is stored at most
//!   once;
//! - the model call in progress is lost entirely: its tokens are spent, but
//!   the process never learned its counts.
//!
//! A new process starts with an empty queue and draws new keys for its own
//! calls.
//!
//! [`Turn::usage`]: crate::llm::Turn::usage
//! [`LlmError::usage`]: crate::llm::LlmError::usage

mod price;
mod record;
mod reporter;
mod table;

pub use price::{
    micro_usd_rounded_up, prompt_tokens, LongPrompt, ModelPrice, Price, PriceError, Rates,
};
pub use record::PricedCall;
pub use reporter::{
    PendingReport, Receipt, ReporterOptions, ShutdownSummary, StartError, UsageReporter, UsageStats,
};
pub use table::{
    is_claude_model, Cost, CostBasis, PriceTable, PriceTableError, BUILT_IN_PRICES_AS_OF,
    BUILT_IN_PRICES_SOURCE, LLM_PRICES,
};
