//! The model behind an agent.
//!
//! An agent loop does not know which model it talks to. It depends on
//! [`Llm`], one method that plays one turn of a conversation, and a side is
//! played by whatever implements it:
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`Llm`] | The trait: one turn of a model |
//! | [`Conversation`] | The history of a conversation, which can only be continued correctly |
//! | [`ClaudeLlm`] | The Claude Messages API, for the four models of the roadmap |
//! | [`OllamaLlm`] | A model served by a local Ollama |
//! | [`fake::FakeLlm`] | A scripted model for tests, that enforces the rules of a conversation |
//! | [`select`] | What plays a side, from the tournament configuration and the configuration of the process |
//! | [`Models`] | The model of each round: the one the referee names, or the configured one |
//!
//! # A loop
//!
//! ```
//! use agents::llm::{Conversation, LiveSink, Llm, LlmError, Step, ToolDefinition, ToolUseBlock};
//!
//! # async fn run(call: &ToolUseBlock) -> Result<String, String> { Ok(String::new()) }
//! # fn record(usage: &agents::llm::CallUsage) {}
//! async fn investigate(
//!     llm: &dyn Llm,
//!     tools: Vec<ToolDefinition>,
//!     live: &mut dyn LiveSink,
//! ) -> Result<Option<String>, LlmError> {
//!     let mut conversation = Conversation::new("You are on call.", tools, "The error rate is rising.");
//!     loop {
//!         let turn = conversation.turn(llm, live).await?;
//!         record(&turn.usage); // one model call, one usage record
//!         match turn.step {
//!             Step::RunTools(calls) => {
//!                 let mut results = Vec::new();
//!                 for call in &calls {
//!                     results.push(match run(call).await {
//!                         Ok(output) => call.result(output),
//!                         Err(refusal) => call.error(refusal),
//!                     });
//!                 }
//!                 conversation.answer_tools(results)?;
//!             }
//!             Step::Finished { text } => return Ok(Some(text)),
//!             Step::Truncated { .. } | Step::Refused(_) => return Ok(None),
//!         }
//!     }
//! }
//! ```
//!
//! # The vocabulary is the `claude` crate's
//!
//! Messages, content blocks, tool definitions, tool calls and tool results
//! are the types of the `claude` crate, re-exported here. A third, neutral
//! vocabulary was not invented, for three reasons:
//!
//! - **The history must be replayed as it was received.** An assistant turn
//!   of a Claude model holds reasoning blocks signed by the API and blocks
//!   this code does not know; the API rejects a conversation where one of
//!   them was dropped or rebuilt. [`ContentBlock`] already keeps them
//!   verbatim. A neutral type would need the same escape hatch, or lose
//!   them.
//! - **The loop does not look inside.** It reads a [`Step`], runs
//!   [`ToolUseBlock`]s and answers with [`ToolResultBlock`]s: a name, a JSON
//!   input, an id, a text. Nothing in that is specific to one provider.
//! - **Another provider can honour it without the loop knowing.** The
//!   Ollama adapter translates these types to its chat API and back, and
//!   stores what only it understands (the reasoning text of a local model)
//!   in the same opaque blocks.
//!
//! What is neutral is everything a provider answers with: [`Step`],
//! [`Turn`], [`CallUsage`] and [`LlmError`] say the same thing whoever
//! answered, so that a loop, a usage record and a comparison between models
//! are written once.
//!
//! # What the trait leaves out on purpose
//!
//! - **No sampling parameter** (temperature and the like): the Claude API no
//!   longer accepts them.
//! - **No tool choice.** Three of the four Claude models reject a forced
//!   tool call, so every model decides by itself whether to call a tool. A
//!   loop names the tool it expects in its prompt and checks the [`Step`].
//! - **No per-request setting.** The output limit, the effort and what is
//!   shown of the thinking belong to the implementation ([`ClaudeOptions`],
//!   [`OllamaOptions`]) and are fixed when the side is set up: a request
//!   that changes them in the middle of a conversation defeats the prompt
//!   cache.
//!
//! # Usage and cost
//!
//! One call to [`Llm::turn`] is one model call and gives exactly one
//! [`CallUsage`]: in [`Turn::usage`] when it returns, in
//! [`LlmError::usage`] when it fails after a request was made. Nothing
//! here reports it or prices it.
//!
//! # Prompt caching
//!
//! The system prompt and the tools of a [`Conversation`] never change and
//! its history only grows, which is what the prompt cache of the Claude API
//! needs: a request reads from it the prefix an earlier request wrote, if
//! the bytes are the same. [`ClaudeLlm`] puts a cache breakpoint at the end
//! of the system prompt, which the tools precede, and asks for the automatic
//! one at the end of the request ([`ClaudeOptions::prompt_cache`]). Each
//! request of a conversation then reads the history the previous one wrote,
//! and the first request of a conversation reads the tools and the system
//! prompt of the previous one, when they are the same bytes and the side's
//! previous request started less than five minutes earlier. [`TokenUsage`]
//! counts what a call wrote to and read from the cache apart from its input
//! tokens.

use std::fmt;

use async_trait::async_trait;

mod claude_llm;
mod conversation;
mod error;
pub mod fake;
mod models;
mod ollama;
mod select;
mod turn;

pub use ::claude::{
    ContentBlock, Effort, Message, Role, ThinkingDisplay, ToolDefinition, ToolResultBlock,
    ToolUseBlock, Truncation,
};

pub use claude_llm::{ClaudeLlm, ClaudeModel, ClaudeOptions};
pub use conversation::{Conversation, ConversationError};
pub use error::{LlmError, LlmErrorKind};
pub use models::{Models, RoundModel, Source};
pub use ollama::{OllamaLlm, OllamaOptions, DEFAULT_OLLAMA_BASE_URL};
pub use select::{
    model_for, select, select_blue, select_red, Baseline, LlmConfig, SelectError, Selected,
    ANTHROPIC_API_KEY, ANTHROPIC_BASE_URL, OLLAMA_BASE_URL,
};
pub use turn::{
    CallUsage, LiveSink, LiveText, NoLiveText, Refusal, Step, TextKind, TokenUsage, Turn,
    TurnRequest,
};

/// A language model that plays one turn of a conversation at a time.
///
/// An implementation is one model reached one way, with its settings: a
/// loop that holds a `Box<dyn Llm>` cannot tell which.
#[async_trait]
pub trait Llm: Send + Sync + fmt::Debug {
    /// Identifier of the model, as usage records and results name it: a
    /// Claude model id, or the name of a local model.
    fn model(&self) -> &str;

    /// Asks the model for its next turn.
    ///
    /// The text the model writes is given to `live` while it arrives:
    /// reasoning and progress notes as [`TextKind::Reasoning`], the answer
    /// as [`TextKind::Answer`]. The outcome comes once the turn is complete:
    /// what to do next, the assistant turn to append to the history, and
    /// what the call cost.
    ///
    /// Call it through [`Conversation::turn`], which builds the request and
    /// records the answer. Called directly, the caller owns the rules listed
    /// on [`TurnRequest`].
    ///
    /// One call is one model call: an implementation does not ask the model
    /// twice, apart from sending the same request again while nothing of an
    /// answer exists.
    async fn turn(
        &self,
        request: TurnRequest<'_>,
        live: &mut dyn LiveSink,
    ) -> Result<Turn, LlmError>;
}

#[async_trait]
impl<T: Llm + ?Sized> Llm for Box<T> {
    fn model(&self) -> &str {
        (**self).model()
    }

    async fn turn(
        &self,
        request: TurnRequest<'_>,
        live: &mut dyn LiveSink,
    ) -> Result<Turn, LlmError> {
        (**self).turn(request, live).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::fake::{FakeLlm, ScriptedTurn};
    use super::*;

    #[tokio::test]
    async fn a_boxed_model_is_a_model() {
        let fake = FakeLlm::new("scripted-model");
        fake.script([
            ScriptedTurn::tool_call("logs", json!({})),
            ScriptedTurn::answer("Done."),
        ]);
        let boxed: Box<dyn Llm> = Box::new(fake.clone());
        assert_eq!(boxed.model(), "scripted-model");

        let mut conversation = Conversation::new("", [], "Go.");
        let turn = conversation.turn(&boxed, &mut NoLiveText).await.unwrap();
        let Step::RunTools(calls) = turn.step else {
            panic!("expected tool calls");
        };
        conversation.answer_tools([calls[0].result("ok")]).unwrap();
        let done = conversation
            .turn(boxed.as_ref(), &mut NoLiveText)
            .await
            .unwrap();

        assert_eq!(
            done.step,
            Step::Finished {
                text: "Done.".to_owned()
            }
        );
        fake.assert_no_violations();
        fake.assert_script_finished();
    }
}
