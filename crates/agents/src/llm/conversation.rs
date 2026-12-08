//! A conversation with a model that can only be continued correctly.

use ::claude::{ContentBlock, Message, Role, ToolDefinition, ToolResultBlock, ToolUseBlock};

use super::error::{LlmError, LlmErrorKind};
use super::turn::{LiveSink, Step, Turn, TurnRequest};
use super::Llm;

/// Whose move it is in a [`Conversation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitingFor {
    /// The last turn is the caller's: the model can be asked.
    Model,
    /// The model made tool calls that have no result yet.
    ToolResults,
    /// The model finished its turn: the caller speaks next.
    User,
}

/// A use of a [`Conversation`] that would build a request the providers
/// reject. Nothing was changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConversationError {
    /// The model was asked again, or a user message was added, while tool
    /// calls of its last turn have no result.
    #[error("the tool call(s) {} have no result yet", .tool_use_ids.join(", "))]
    ToolResultsPending {
        /// Ids of the calls that wait for a result, in call order.
        tool_use_ids: Vec<String>,
    },
    /// The model was asked again although it finished its turn and nothing
    /// was said since.
    #[error("the model finished its turn: add a user message before asking it again")]
    NothingToAnswer,
    /// A user message was added while the model has not answered the last
    /// one.
    #[error("the model has not answered yet: ask it before adding a user message")]
    ModelTurnExpected,
    /// Tool results were given although the last turn made no tool call.
    #[error("the model does not wait for tool results")]
    NotWaitingForTools,
    /// Some tool calls were left without a result. Every call needs one,
    /// marked as an error when it failed or was not run.
    #[error("no tool result for the tool call(s) {}", .tool_use_ids.join(", "))]
    MissingResults {
        /// Ids of the calls left without a result, in call order.
        tool_use_ids: Vec<String>,
    },
    /// A result answers a call the model did not make in its last turn.
    #[error("tool result for `{tool_use_id}`, which is not a tool call of the last turn")]
    UnexpectedResult {
        /// The `tool_use_id` of the result.
        tool_use_id: String,
    },
    /// Two results answer the same call.
    #[error("more than one tool result for the tool call `{tool_use_id}`")]
    DuplicateResult {
        /// The `tool_use_id` of the results.
        tool_use_id: String,
    },
}

impl From<ConversationError> for LlmError {
    fn from(error: ConversationError) -> Self {
        Self::new(LlmErrorKind::Misuse, error.to_string()).with_source(error)
    }
}

/// A conversation with one model: its system prompt, its tools and its
/// history.
///
/// The providers accept a conversation only if it is replayed as it
/// happened: the same system prompt and the same tools on every request, a
/// history that only grows, every assistant turn sent back exactly as it was
/// received (it can hold reasoning blocks signed by the provider), and one
/// result for each tool call, all in the turn that follows the calls. This
/// type is the only writer of the history, so a loop that goes through it
/// cannot break any of these rules:
///
/// - the system prompt and the tools are set once, by [`Conversation::new`];
/// - [`Conversation::turn`] asks the model and appends what it answered;
/// - [`Conversation::answer_tools`] appends the results of the calls, once
///   there is one for each;
/// - [`Conversation::add_user_message`] speaks again after the model
///   finished.
///
/// A truncated or refused turn, and a turn that failed, leave the
/// conversation as it was: asking again sends the same request.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversation {
    system: String,
    tools: Vec<ToolDefinition>,
    messages: Vec<Message>,
    pending: Vec<ToolUseBlock>,
    waiting: WaitingFor,
}

impl Conversation {
    /// Starts a conversation: the system prompt, the tools the model may
    /// call (none for a model that only answers) and the first user message.
    pub fn new<T>(system: impl Into<String>, tools: T, opening: impl Into<String>) -> Self
    where
        T: IntoIterator<Item = ToolDefinition>,
    {
        Self {
            system: system.into(),
            tools: tools.into_iter().collect(),
            messages: vec![Message::user(opening)],
            pending: Vec::new(),
            waiting: WaitingFor::Model,
        }
    }

    /// The system prompt.
    #[must_use]
    pub fn system(&self) -> &str {
        &self.system
    }

    /// The tools the model may call.
    #[must_use]
    pub fn tools(&self) -> &[ToolDefinition] {
        &self.tools
    }

    /// The history so far, oldest turn first.
    #[must_use]
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// The tool calls of the last turn that wait for a result, in call
    /// order. Empty when the model waits for none.
    #[must_use]
    pub fn pending_tool_calls(&self) -> &[ToolUseBlock] {
        &self.pending
    }

    /// The request the next turn sends.
    #[must_use]
    pub fn request(&self) -> TurnRequest<'_> {
        TurnRequest {
            system: &self.system,
            tools: &self.tools,
            messages: &self.messages,
        }
    }

    /// Asks the model for its next turn and records what it answered.
    ///
    /// On [`Step::RunTools`] and [`Step::Finished`] the assistant turn is
    /// appended to the history as it was received. On [`Step::Truncated`],
    /// [`Step::Refused`] and on an error, the conversation does not change.
    ///
    /// Fails with [`LlmErrorKind::Misuse`], without calling the model, when
    /// tool calls wait for their results or when the model already had the
    /// last word.
    pub async fn turn(&mut self, llm: &dyn Llm, live: &mut dyn LiveSink) -> Result<Turn, LlmError> {
        match self.waiting {
            WaitingFor::Model => {}
            WaitingFor::ToolResults => return Err(self.results_pending().into()),
            WaitingFor::User => return Err(ConversationError::NothingToAnswer.into()),
        }

        let turn = llm.turn(self.request(), live).await?;

        match &turn.step {
            Step::RunTools(calls) => {
                self.pending.clone_from(calls);
                self.waiting = WaitingFor::ToolResults;
            }
            Step::Finished { .. } => self.waiting = WaitingFor::User,
            Step::Truncated { .. } | Step::Refused(_) => return Ok(turn),
        }
        if let Some(assistant) = &turn.assistant {
            self.messages.push(assistant.clone());
        }
        Ok(turn)
    }

    /// Answers the tool calls of the last turn.
    ///
    /// `results` holds exactly one result for each call, in any order; the
    /// turn that is appended holds them in call order and nothing else. What
    /// the caller wants the model to know after a call (what is left of a
    /// budget, for instance) belongs in the text of a result.
    ///
    /// Fails without changing anything when the model does not wait for
    /// tools, or when a result is missing, unexpected or given twice.
    pub fn answer_tools<I>(&mut self, results: I) -> Result<(), ConversationError>
    where
        I: IntoIterator<Item = ToolResultBlock>,
    {
        if self.waiting != WaitingFor::ToolResults {
            return Err(ConversationError::NotWaitingForTools);
        }

        let mut answers: Vec<Option<ToolResultBlock>> = self.pending.iter().map(|_| None).collect();
        for result in results {
            let mut known = false;
            let mut free = None;
            for (call, answer) in self.pending.iter().zip(answers.iter_mut()) {
                if call.id == result.tool_use_id {
                    known = true;
                    if answer.is_none() {
                        free = Some(answer);
                        break;
                    }
                }
            }
            match free {
                Some(answer) => *answer = Some(result),
                None if known => {
                    return Err(ConversationError::DuplicateResult {
                        tool_use_id: result.tool_use_id,
                    })
                }
                None => {
                    return Err(ConversationError::UnexpectedResult {
                        tool_use_id: result.tool_use_id,
                    })
                }
            }
        }

        let missing: Vec<String> = self
            .pending
            .iter()
            .zip(&answers)
            .filter(|(_, answer)| answer.is_none())
            .map(|(call, _)| call.id.clone())
            .collect();
        if !missing.is_empty() {
            return Err(ConversationError::MissingResults {
                tool_use_ids: missing,
            });
        }

        let content = answers
            .into_iter()
            .flatten()
            .map(ContentBlock::ToolResult)
            .collect();
        self.messages.push(Message::new(Role::User, content));
        self.pending.clear();
        self.waiting = WaitingFor::Model;
        Ok(())
    }

    /// Speaks again after the model finished its turn: a referee's refusal
    /// to hand back, a reminder that an answer is still expected.
    ///
    /// Fails without changing anything while the model has not answered the
    /// last user turn, or while tool calls wait for their results.
    pub fn add_user_message(&mut self, text: impl Into<String>) -> Result<(), ConversationError> {
        match self.waiting {
            WaitingFor::User => {}
            WaitingFor::Model => return Err(ConversationError::ModelTurnExpected),
            WaitingFor::ToolResults => return Err(self.results_pending()),
        }
        self.messages.push(Message::user(text));
        self.waiting = WaitingFor::Model;
        Ok(())
    }

    fn results_pending(&self) -> ConversationError {
        ConversationError::ToolResultsPending {
            tool_use_ids: self.pending.iter().map(|call| call.id.clone()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::llm::fake::{FakeLlm, ScriptedTurn};
    use crate::llm::{NoLiveText, Truncation};

    fn tools() -> Vec<ToolDefinition> {
        vec![ToolDefinition::new(
            "logs",
            "Returns the last log lines of a service.",
            json!({"type": "object", "properties": {"service": {"type": "string"}}}),
        )]
    }

    fn conversation() -> Conversation {
        Conversation::new("You are on call.", tools(), "The error rate is rising.")
    }

    fn ids(message: &Message) -> Vec<&str> {
        message
            .content
            .iter()
            .map(|block| match block {
                ContentBlock::ToolResult(result) => result.tool_use_id.as_str(),
                other => panic!("expected only tool results, got {other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_new_conversation_holds_its_three_parts_and_waits_for_the_model() {
        let conversation = conversation();

        assert_eq!(conversation.system(), "You are on call.");
        assert_eq!(conversation.tools(), tools());
        assert_eq!(
            conversation.messages(),
            [Message::user("The error rate is rising.")]
        );
        assert!(conversation.pending_tool_calls().is_empty());
        assert_eq!(
            conversation.request(),
            TurnRequest {
                system: "You are on call.",
                tools: &tools(),
                messages: &[Message::user("The error rate is rising.")],
            }
        );
    }

    #[tokio::test]
    async fn a_tool_turn_is_appended_as_received_and_waits_for_every_result() {
        let fake = FakeLlm::new("test-model");
        fake.script([
            ScriptedTurn::tool_call("logs", json!({"service": "tasks"}))
                .and_tool_call("logs", json!({"service": "notifier"}))
                .reasoning("Two services look suspect."),
            ScriptedTurn::answer("The notifier drops packets."),
        ]);
        let mut conversation = conversation();

        let turn = conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        let Step::RunTools(calls) = &turn.step else {
            panic!("expected tool calls, got {:?}", turn.step);
        };
        assert_eq!(conversation.pending_tool_calls(), calls.as_slice());
        // The assistant turn is in the history exactly as the model sent it.
        assert_eq!(conversation.messages().len(), 2);
        assert_eq!(Some(&conversation.messages()[1]), turn.assistant.as_ref());

        // Results given last call first are stored in call order.
        conversation
            .answer_tools([
                calls[1].error("no such pod"),
                calls[0].result("timeout x14"),
            ])
            .unwrap();
        assert_eq!(
            ids(&conversation.messages()[2]),
            [calls[0].id.as_str(), calls[1].id.as_str()]
        );
        assert!(conversation.pending_tool_calls().is_empty());

        let done = conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        assert_eq!(
            done.step,
            Step::Finished {
                text: "The notifier drops packets.".to_owned()
            }
        );
        assert_eq!(conversation.messages().len(), 4);
        fake.assert_no_violations();
        fake.assert_script_finished();
    }

    #[tokio::test]
    async fn the_model_is_not_asked_while_tool_calls_wait_or_after_it_finished() {
        let fake = FakeLlm::new("test-model");
        fake.script([
            ScriptedTurn::tool_call("logs", json!({})),
            ScriptedTurn::answer("Done."),
        ]);
        let mut conversation = conversation();

        let turn = conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        let Step::RunTools(calls) = turn.step else {
            panic!("expected tool calls");
        };
        let before = conversation.clone();

        let error = conversation.turn(&fake, &mut NoLiveText).await.unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::Misuse);
        assert_eq!(error.usage(), None);
        assert!(error.to_string().contains(&calls[0].id), "{error}");
        assert_eq!(
            conversation.add_user_message("Hurry."),
            Err(ConversationError::ToolResultsPending {
                tool_use_ids: vec![calls[0].id.clone()]
            })
        );
        assert_eq!(conversation, before);

        conversation.answer_tools([calls[0].result("ok")]).unwrap();
        assert_eq!(
            conversation.add_user_message("Hurry."),
            Err(ConversationError::ModelTurnExpected)
        );
        conversation.turn(&fake, &mut NoLiveText).await.unwrap();

        let error = conversation.turn(&fake, &mut NoLiveText).await.unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::Misuse);
        // The fake was asked twice only: misuse never reaches the model.
        assert_eq!(fake.requests().len(), 2);
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn tool_results_must_be_one_per_call() {
        let fake = FakeLlm::new("test-model");
        fake.script(
            [ScriptedTurn::tool_call("logs", json!({"service": "tasks"}))
                .and_tool_call("logs", json!({"service": "notifier"}))],
        );
        let mut conversation = conversation();
        assert_eq!(
            conversation.answer_tools([ToolResultBlock::success("call_1", "early")]),
            Err(ConversationError::NotWaitingForTools)
        );

        let turn = conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        let Step::RunTools(calls) = turn.step else {
            panic!("expected tool calls");
        };
        let before = conversation.clone();

        assert_eq!(
            conversation.answer_tools([calls[1].result("b")]),
            Err(ConversationError::MissingResults {
                tool_use_ids: vec![calls[0].id.clone()]
            })
        );
        assert_eq!(
            conversation.answer_tools([
                calls[0].result("a"),
                calls[1].result("b"),
                ToolResultBlock::success("call_other", "c"),
            ]),
            Err(ConversationError::UnexpectedResult {
                tool_use_id: "call_other".to_owned()
            })
        );
        assert_eq!(
            conversation.answer_tools([calls[0].result("a"), calls[0].error("again")]),
            Err(ConversationError::DuplicateResult {
                tool_use_id: calls[0].id.clone()
            })
        );
        assert_eq!(conversation, before);
    }

    #[tokio::test]
    async fn a_cut_refused_or_failed_turn_leaves_the_conversation_as_it_was() {
        let fake = FakeLlm::new("test-model");
        fake.script([
            ScriptedTurn::truncated(),
            ScriptedTurn::refused(),
            ScriptedTurn::error(LlmErrorKind::Unavailable, "Overloaded"),
            ScriptedTurn::answer("Here I am."),
        ]);
        let mut conversation = conversation();
        let before = conversation.clone();

        let cut = conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        assert_eq!(
            cut.step,
            Step::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: false
            }
        );
        assert_eq!(conversation, before);

        let refused = conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        assert!(matches!(refused.step, Step::Refused(_)));
        assert_eq!(conversation, before);

        let error = conversation.turn(&fake, &mut NoLiveText).await.unwrap_err();
        assert!(error.is_transient());
        assert_eq!(conversation, before);

        // Asking again sent the same request each time, which is allowed.
        conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        assert_eq!(conversation.messages().len(), 2);
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn the_caller_speaks_again_once_the_model_finished() {
        let fake = FakeLlm::new("test-model");
        fake.script([
            ScriptedTurn::answer("Kill the tasks pod."),
            ScriptedTurn::answer("Then add latency to the notifier."),
        ]);
        let mut conversation = Conversation::new("You are Red.", [], "Choose an attack.");

        conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        conversation
            .add_user_message("Refused: the tasks service was attacked last round.")
            .unwrap();
        let second = conversation.turn(&fake, &mut NoLiveText).await.unwrap();

        assert_eq!(
            second.step,
            Step::Finished {
                text: "Then add latency to the notifier.".to_owned()
            }
        );
        let roles: Vec<_> = conversation.messages().iter().map(|m| m.role).collect();
        assert_eq!(
            roles,
            [Role::User, Role::Assistant, Role::User, Role::Assistant]
        );
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn a_model_that_finishes_with_nothing_still_hands_the_turn_over() {
        let fake = FakeLlm::new("test-model");
        fake.script([ScriptedTurn::answer(""), ScriptedTurn::answer("Sorry.")]);
        let mut conversation = conversation();

        let empty = conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        assert_eq!(empty.assistant, None);
        assert_eq!(conversation.messages().len(), 1);

        conversation.add_user_message("Say something.").unwrap();
        conversation.turn(&fake, &mut NoLiveText).await.unwrap();
        assert_eq!(conversation.messages().len(), 3);
        fake.assert_no_violations();
    }

    #[test]
    fn misuse_errors_name_what_is_wrong() {
        assert_eq!(
            ConversationError::ToolResultsPending {
                tool_use_ids: vec!["call_1".to_owned(), "call_2".to_owned()]
            }
            .to_string(),
            "the tool call(s) call_1, call_2 have no result yet"
        );
        assert_eq!(
            ConversationError::MissingResults {
                tool_use_ids: vec!["call_2".to_owned()]
            }
            .to_string(),
            "no tool result for the tool call(s) call_2"
        );
        let error: LlmError = ConversationError::NothingToAnswer.into();
        assert_eq!(error.kind(), LlmErrorKind::Misuse);
        assert!(error.to_string().contains("add a user message"), "{error}");
    }
}
