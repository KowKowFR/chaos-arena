//! One turn of a model: what goes in, what comes out, and what it cost.

use std::time::Duration;

use ::claude::{ContentBlock, Message, Role, ToolDefinition, ToolUseBlock, Truncation};

/// What a model is asked for one turn: the system prompt, the tools it may
/// call and the conversation so far.
///
/// A [`Conversation`](super::Conversation) builds it and keeps the three
/// parts consistent from one turn to the next. Built by hand, the rules are
/// the caller's to respect: the same `system` and `tools` on every request of
/// a conversation, and `messages` that only ever grow, by the assistant turn
/// a [`Turn`] returned followed by its answer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnRequest<'a> {
    /// The system prompt. Empty for none.
    pub system: &'a str,
    /// The tools the model may call, in a stable order. Empty for none.
    pub tools: &'a [ToolDefinition],
    /// The conversation, oldest turn first. It ends with a user turn.
    pub messages: &'a [Message],
}

/// What a piece of live text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextKind {
    /// What the model writes while it works: its reasoning, or the progress
    /// notes it writes between two tool calls.
    Reasoning,
    /// The text of its answer.
    Answer,
}

/// A piece of text a model produced, as it was received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveText {
    /// What the text is.
    pub kind: TextKind,
    /// The new text, to append to what was received so far for this kind.
    pub text: String,
}

/// Receives the text of a turn while the model writes it.
///
/// The calls are synchronous and must return quickly: an implementation
/// buffers or forwards to a channel, it does not wait for the network. Text
/// received here is not yet an answer: the turn can still fail, or end
/// truncated or refused.
///
/// Implemented by closures, by `Vec<LiveText>` (keeps everything, for tests),
/// by an unbounded `tokio` channel sender and by [`NoLiveText`].
pub trait LiveSink: Send {
    /// A new piece of text. Never empty.
    fn text(&mut self, kind: TextKind, text: &str);
}

impl<F> LiveSink for F
where
    F: FnMut(TextKind, &str) + Send,
{
    fn text(&mut self, kind: TextKind, text: &str) {
        self(kind, text);
    }
}

impl LiveSink for Vec<LiveText> {
    fn text(&mut self, kind: TextKind, text: &str) {
        self.push(LiveText {
            kind,
            text: text.to_owned(),
        });
    }
}

impl LiveSink for tokio::sync::mpsc::UnboundedSender<LiveText> {
    /// A closed channel is not an error: nobody watches any more.
    fn text(&mut self, kind: TextKind, text: &str) {
        let _ = self.send(LiveText {
            kind,
            text: text.to_owned(),
        });
    }
}

/// A [`LiveSink`] that drops the text, for callers nobody watches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoLiveText;

impl LiveSink for NoLiveText {
    fn text(&mut self, _kind: TextKind, _text: &str) {}
}

/// The token counts of one model call.
///
/// The four counts do not overlap, like those of [`common::LlmUsage`]:
/// `input_tokens` leaves out what was written to or read from a prompt
/// cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TokenUsage {
    /// Input tokens that were neither written to nor read from a cache.
    pub input_tokens: u64,
    /// Output tokens, reasoning included.
    pub output_tokens: u64,
    /// Input tokens written to the prompt cache.
    pub cache_creation_input_tokens: u64,
    /// Input tokens read from the prompt cache.
    pub cache_read_input_tokens: u64,
}

impl TokenUsage {
    /// All the tokens of the call.
    #[must_use]
    pub const fn total(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cache_creation_input_tokens)
            .saturating_add(self.cache_read_input_tokens)
    }
}

/// What one call to a model cost, whatever the provider: the material of
/// exactly one usage record.
///
/// One call to [`Llm::turn`](super::Llm::turn) that made a request gives one
/// `CallUsage`, on success in [`Turn::usage`] and on failure in
/// [`LlmError::usage`](super::LlmError::usage). The HTTP attempts a client
/// retried before the model started to answer are inside that one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallUsage {
    /// Identifier of the model that was asked: the one the side was
    /// configured with, which is the key of a price table.
    pub model: String,
    /// The token counts. `None` when the provider reported none: a local
    /// model that sent no counters, or a call that failed before any count
    /// was received.
    pub tokens: Option<TokenUsage>,
    /// Wall-clock time of the call, from the request to the end of the
    /// answer or to the failure, retries and their waits included.
    pub duration: Duration,
}

/// What a provider says about a refusal, when it says anything.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Refusal {
    /// Policy category behind the refusal. The set is open.
    pub category: Option<String>,
    /// Explanation for people. Its wording is not stable.
    pub explanation: Option<String>,
}

/// What the caller has to do after a turn.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The model waits for tools. Run every call, failures included, and
    /// answer all of them at once with
    /// [`Conversation::answer_tools`](super::Conversation::answer_tools).
    ///
    /// The calls are model output: the name may be one of no tool, and the
    /// input may not match the schema of the tool, or not be an object.
    RunTools(Vec<ToolUseBlock>),
    /// The model is done.
    Finished {
        /// The text of the answer. Can be empty.
        text: String,
    },
    /// The answer was cut. Nothing of it is usable and none of its tool
    /// calls may be run. The conversation is unchanged.
    Truncated {
        /// Which limit was hit. Asked again, a model may answer within the
        /// output limit, since answers vary; the same conversation fills the
        /// context window again.
        limit: Truncation,
        /// Whether the cut fell inside a tool call.
        in_tool_call: bool,
    },
    /// The provider declined to answer. The conversation is unchanged, and
    /// asking the same model again is refused again.
    Refused(Refusal),
}

/// The outcome of one turn.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// What to do next.
    pub step: Step,
    /// The assistant turn to append to the conversation before going on,
    /// exactly as it is: it can hold blocks only the provider understands.
    /// `None` when there is nothing to replay: the turn was truncated or
    /// refused, or the model finished without producing anything.
    ///
    /// [`Conversation::turn`](super::Conversation::turn) appends it itself.
    pub assistant: Option<Message>,
    /// What the call cost.
    pub usage: CallUsage,
}

impl Turn {
    /// Builds the outcome of a turn from the content the model produced.
    ///
    /// Decides what goes back into the conversation, once for every
    /// provider: the whole content, unchanged and in order, when the model
    /// waits for tools or is done; nothing when it was cut or refused.
    #[must_use]
    pub fn new(step: Step, content: Vec<ContentBlock>, usage: CallUsage) -> Self {
        let replayed = match &step {
            Step::RunTools(_) => true,
            Step::Finished { .. } => !content.is_empty(),
            Step::Truncated { .. } | Step::Refused(_) => false,
        };
        Self {
            step,
            assistant: replayed.then(|| Message::new(Role::Assistant, content)),
            usage,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn usage() -> CallUsage {
        CallUsage {
            model: "test-model".to_owned(),
            tokens: None,
            duration: Duration::ZERO,
        }
    }

    #[test]
    fn total_adds_the_four_counts_without_overflow() {
        let tokens = TokenUsage {
            input_tokens: 10,
            output_tokens: 20,
            cache_creation_input_tokens: 30,
            cache_read_input_tokens: 40,
        };
        assert_eq!(tokens.total(), 100);

        let huge = TokenUsage {
            input_tokens: u64::MAX,
            output_tokens: 1,
            ..TokenUsage::default()
        };
        assert_eq!(huge.total(), u64::MAX);
    }

    #[test]
    fn a_turn_that_goes_on_replays_its_whole_content() {
        let call = ToolUseBlock::new("call_1", "logs", json!({"service": "tasks"}));
        let content = vec![
            ContentBlock::Other(json!({"type": "thinking", "thinking": "", "signature": "s"})),
            ContentBlock::from(call.clone()),
        ];

        let turn = Turn::new(Step::RunTools(vec![call]), content.clone(), usage());
        assert_eq!(
            turn.assistant,
            Some(Message::new(Role::Assistant, content.clone()))
        );

        let done = Turn::new(
            Step::Finished {
                text: String::new(),
            },
            content.clone(),
            usage(),
        );
        assert_eq!(done.assistant, Some(Message::new(Role::Assistant, content)));
    }

    #[test]
    fn a_cut_refused_or_empty_turn_replays_nothing() {
        let content = || vec![ContentBlock::text("The po")];

        let cut = Turn::new(
            Step::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: false,
            },
            content(),
            usage(),
        );
        assert_eq!(cut.assistant, None);

        let refused = Turn::new(Step::Refused(Refusal::default()), content(), usage());
        assert_eq!(refused.assistant, None);

        let empty = Turn::new(
            Step::Finished {
                text: String::new(),
            },
            Vec::new(),
            usage(),
        );
        assert_eq!(empty.assistant, None);
    }

    #[test]
    fn sinks_receive_the_text_in_order() {
        let mut kept: Vec<LiveText> = Vec::new();
        kept.text(TextKind::Reasoning, "Checking");
        kept.text(TextKind::Answer, "Done.");
        assert_eq!(
            kept,
            [
                LiveText {
                    kind: TextKind::Reasoning,
                    text: "Checking".to_owned()
                },
                LiveText {
                    kind: TextKind::Answer,
                    text: "Done.".to_owned()
                },
            ]
        );

        let mut seen = String::new();
        let mut closure = |_kind: TextKind, text: &str| seen.push_str(text);
        closure.text(TextKind::Answer, "a");
        closure.text(TextKind::Answer, "b");
        assert_eq!(seen, "ab");

        NoLiveText.text(TextKind::Answer, "dropped");
    }

    #[test]
    fn a_channel_sender_forwards_the_text_and_ignores_a_closed_channel() {
        let (mut sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        sender.text(TextKind::Reasoning, "Looking at the pods");
        assert_eq!(
            receiver.try_recv().ok(),
            Some(LiveText {
                kind: TextKind::Reasoning,
                text: "Looking at the pods".to_owned()
            })
        );

        drop(receiver);
        sender.text(TextKind::Answer, "nobody reads this");
    }
}
