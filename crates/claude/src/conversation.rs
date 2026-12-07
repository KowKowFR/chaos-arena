//! Continuing a conversation from a response: what the stop reason asks of
//! the caller, and the turns to append before the next request.
//!
//! A tool-using conversation alternates requests and tool runs. For each
//! response:
//!
//! 1. [`MessagesResponse::next_step`] says what to do.
//! 2. On [`NextStep::RunTools`], run every call, then append
//!    [`MessagesResponse::assistant_message`] and
//!    [`MessagesResponse::tool_results_message`] to the request's messages
//!    and send it again with the same `system` and `tools`.
//!
//! The history is append-only: the assistant turn goes back exactly as it was
//! received, `thinking` blocks and blocks this crate does not know included.
//! The API rejects a `thinking` block whose earlier turns were edited,
//! reordered or dropped.

use crate::tools::{ToolResultBlock, ToolUseBlock};
use crate::types::{ContentBlock, Message, MessagesResponse, Role, StopDetails, StopReason};

/// What the caller has to do after a response, from its stop reason.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum NextStep<'a> {
    /// `tool_use`: the model waits for tools. Run every call, failures
    /// included, then send a new request whose messages end with
    /// [`MessagesResponse::assistant_message`] followed by
    /// [`MessagesResponse::tool_results_message`]. The calls are in the order
    /// the model made them; nothing forces them to be run in that order.
    RunTools(Vec<&'a ToolUseBlock>),
    /// `end_turn` or `stop_sequence`: the model is done and the response is
    /// the answer. The content can be empty, typically after tool results
    /// when the model has nothing to add. Sending it back unchanged does not
    /// produce more.
    Finished {
        /// The stop sequence that ended the response, `None` on `end_turn`.
        stop_sequence: Option<&'a str>,
    },
    /// `max_tokens` or `model_context_window_exceeded`: the response was cut.
    /// Its content is incomplete: do not run any of its tool calls and do not
    /// send it back as an assistant turn.
    Truncated {
        /// Which limit was hit, hence what can help.
        limit: Truncation,
        /// `true` when the content ends with a `tool_use` block. Its input
        /// can be cut and still be valid JSON, so the call cannot be trusted.
        in_tool_call: bool,
    },
    /// `pause_turn`: the API paused a long turn of server-side tools. Send a
    /// new request whose messages end with
    /// [`MessagesResponse::assistant_message`] and no user turn after it; the
    /// model resumes where it stopped. Bound the number of resumptions.
    Resume,
    /// `refusal`: the request was declined. The content is empty or partial:
    /// discard it and run none of its tool calls. Sending the same request to
    /// the same model again is refused again.
    Refused {
        /// What the API says about the refusal, when it says anything.
        details: Option<&'a StopDetails>,
    },
    /// Nothing safe can be done: the stop reason is missing or unknown to
    /// this crate, or it is `tool_use` but the content holds no tool call.
    /// Treat it as a failed turn: run no tool and do not use the content as
    /// an answer.
    Unsupported {
        /// The stop reason of the response.
        stop_reason: Option<&'a StopReason>,
    },
}

/// The limit that cut a response short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Truncation {
    /// `max_tokens`: the request's `max_tokens` (or the model's own output
    /// limit) was reached. Send the same request again with a higher
    /// `max_tokens`.
    MaxTokens,
    /// `model_context_window_exceeded`: input and output filled the model's
    /// context window. A higher `max_tokens` does not help: the conversation
    /// has to get shorter.
    ContextWindow,
}

/// Why [`MessagesResponse::tool_results_message`] refused to build the turn.
/// The request it would have produced is one the API rejects.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ToolResultsError {
    /// The response does not wait for tool results: its stop reason is not
    /// `tool_use`, or it holds no tool call.
    #[error(
        "the response does not wait for tool results (stop reason: {})",
        .stop_reason.as_ref().map_or("none", StopReason::as_str)
    )]
    NotWaitingForTools {
        /// The stop reason of the response.
        stop_reason: Option<StopReason>,
    },
    /// Some tool calls of the response have no result. Every call needs one,
    /// with `is_error` when it failed or was not run.
    #[error("no tool result for the tool call(s) {}", .tool_use_ids.join(", "))]
    Missing {
        /// Ids of the calls left without a result, in call order.
        tool_use_ids: Vec<String>,
    },
    /// A result answers a call that the response did not make.
    #[error("tool result for `{tool_use_id}`, which is not a tool call of the response")]
    Unexpected {
        /// The `tool_use_id` of the result.
        tool_use_id: String,
    },
    /// Two results answer the same call.
    #[error("more than one tool result for the tool call `{tool_use_id}`")]
    Duplicate {
        /// The `tool_use_id` of the results.
        tool_use_id: String,
    },
}

impl MessagesResponse {
    /// The tool calls of the response, in the order the model made them.
    ///
    /// Run them only when [`MessagesResponse::next_step`] returns
    /// [`NextStep::RunTools`]: a truncated or refused response can hold a
    /// call that was cut off.
    pub fn tool_calls(&self) -> impl Iterator<Item = &ToolUseBlock> {
        self.content.iter().filter_map(ContentBlock::as_tool_use)
    }

    /// What to do after this response; see [`NextStep`].
    pub fn next_step(&self) -> NextStep<'_> {
        let unsupported = NextStep::Unsupported {
            stop_reason: self.stop_reason.as_ref(),
        };
        match &self.stop_reason {
            Some(StopReason::ToolUse) => {
                let calls: Vec<_> = self.tool_calls().collect();
                if calls.is_empty() {
                    unsupported
                } else {
                    NextStep::RunTools(calls)
                }
            }
            Some(StopReason::EndTurn | StopReason::StopSequence) => NextStep::Finished {
                stop_sequence: self.stop_sequence.as_deref(),
            },
            Some(StopReason::MaxTokens) => self.truncated(Truncation::MaxTokens),
            Some(StopReason::ModelContextWindowExceeded) => {
                self.truncated(Truncation::ContextWindow)
            }
            Some(StopReason::PauseTurn) => NextStep::Resume,
            Some(StopReason::Refusal) => NextStep::Refused {
                details: self.stop_details.as_ref(),
            },
            Some(StopReason::Unknown(_)) | None => unsupported,
        }
    }

    fn truncated(&self, limit: Truncation) -> NextStep<'_> {
        NextStep::Truncated {
            limit,
            in_tool_call: matches!(self.content.last(), Some(ContentBlock::ToolUse(_))),
        }
    }

    /// The assistant turn to send back in the next request: every content
    /// block of the response, unchanged and in order.
    pub fn assistant_message(&self) -> Message {
        Message::new(Role::Assistant, self.content.clone())
    }

    /// [`MessagesResponse::assistant_message`] without the copy.
    pub fn into_assistant_message(self) -> Message {
        Message::new(Role::Assistant, self.content)
    }

    /// The user turn that answers the tool calls of this response, to append
    /// right after [`MessagesResponse::assistant_message`].
    ///
    /// The turn holds the `tool_result` blocks and nothing else, in the order
    /// of the calls whatever the order of `results`. The API wants all the
    /// results of a response in one user turn, and text added to that turn
    /// teaches the model to end its own turns early.
    ///
    /// Fails, instead of building a request the API rejects, unless the
    /// response stopped on `tool_use` and `results` holds exactly one result
    /// for each of its calls.
    pub fn tool_results_message<I>(&self, results: I) -> Result<Message, ToolResultsError>
    where
        I: IntoIterator<Item = ToolResultBlock>,
    {
        let calls: Vec<_> = self.tool_calls().collect();
        if self.stop_reason != Some(StopReason::ToolUse) || calls.is_empty() {
            return Err(ToolResultsError::NotWaitingForTools {
                stop_reason: self.stop_reason.clone(),
            });
        }

        let mut answers: Vec<Option<ToolResultBlock>> = calls.iter().map(|_| None).collect();
        for result in results {
            let mut known = false;
            let mut free = None;
            for (call, answer) in calls.iter().zip(answers.iter_mut()) {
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
                    return Err(ToolResultsError::Duplicate {
                        tool_use_id: result.tool_use_id,
                    })
                }
                None => {
                    return Err(ToolResultsError::Unexpected {
                        tool_use_id: result.tool_use_id,
                    })
                }
            }
        }

        let missing: Vec<String> = calls
            .iter()
            .zip(&answers)
            .filter(|(_, answer)| answer.is_none())
            .map(|(call, _)| call.id.clone())
            .collect();
        if !missing.is_empty() {
            return Err(ToolResultsError::Missing {
                tool_use_ids: missing,
            });
        }

        let content = answers
            .into_iter()
            .flatten()
            .map(ContentBlock::ToolResult)
            .collect();
        Ok(Message::new(Role::User, content))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const TOOL_USE: &str = include_str!("../tests/fixtures/message_tool_use.json");
    const PARALLEL: &str = include_str!("../tests/fixtures/message_tool_use_parallel.json");
    const FINAL: &str = include_str!("../tests/fixtures/message_tool_final.json");
    const MAX_TOKENS_IN_TOOL_CALL: &str =
        include_str!("../tests/fixtures/message_max_tokens_tool_use.json");
    const PAUSE_TURN: &str = include_str!("../tests/fixtures/message_pause_turn.json");
    const REFUSAL: &str = include_str!("../tests/fixtures/message_refusal.json");
    const FUTURE_FIELDS: &str = include_str!("../tests/fixtures/message_future_fields.json");

    fn decode(fixture: &str) -> MessagesResponse {
        serde_json::from_str(fixture).unwrap()
    }

    /// A response with the given stop reason and content blocks.
    fn response(stop_reason: Value, content: Value) -> MessagesResponse {
        serde_json::from_value(json!({
            "id": "msg_1",
            "model": "claude-opus-5-5",
            "role": "assistant",
            "content": content,
            "stop_reason": stop_reason,
            "stop_sequence": null,
            "usage": {"input_tokens": 1, "output_tokens": 1}
        }))
        .unwrap()
    }

    fn tool_use(id: &str) -> Value {
        json!({"type": "tool_use", "id": id, "name": "pods", "input": {}})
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
    fn tool_calls_are_extracted_in_order() {
        let one = decode(TOOL_USE);
        let calls: Vec<_> = one.tool_calls().collect();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "toolu_abc123");
        assert_eq!(calls[0].name, "get_weather");
        assert_eq!(calls[0].input, json!({"location": "Paris"}));

        let several = decode(PARALLEL);
        let calls: Vec<_> = several
            .tool_calls()
            .map(|call| (call.id.as_str(), call.name.as_str()))
            .collect();
        assert_eq!(
            calls,
            [
                ("toolu_01A09q90qw90lq917835lq9", "get_weather"),
                ("toolu_01B7xk3mVq2fL8nP4tR6sYwZ", "get_time"),
                ("toolu_01C4hd8sNe5gT1jK9uW2vXyA", "get_weather"),
            ]
        );

        assert_eq!(decode(FINAL).tool_calls().count(), 0);
    }

    #[test]
    fn tool_use_stop_asks_to_run_every_call() {
        let one = decode(TOOL_USE);
        let NextStep::RunTools(calls) = one.next_step() else {
            panic!("expected RunTools, got {:?}", one.next_step());
        };
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "get_weather");

        let several = decode(PARALLEL);
        let NextStep::RunTools(calls) = several.next_step() else {
            panic!("expected RunTools, got {:?}", several.next_step());
        };
        let names: Vec<_> = calls.iter().map(|call| call.name.as_str()).collect();
        assert_eq!(names, ["get_weather", "get_time", "get_weather"]);
    }

    #[test]
    fn end_turn_and_stop_sequence_are_finished() {
        assert_eq!(
            decode(FINAL).next_step(),
            NextStep::Finished {
                stop_sequence: None
            }
        );

        let mut stopped = response(
            json!("stop_sequence"),
            json!([{"type": "text", "text": "A"}]),
        );
        stopped.stop_sequence = Some("DONE".to_owned());
        assert_eq!(
            stopped.next_step(),
            NextStep::Finished {
                stop_sequence: Some("DONE")
            }
        );

        let empty = response(json!("end_turn"), json!([]));
        assert_eq!(
            empty.next_step(),
            NextStep::Finished {
                stop_sequence: None
            }
        );
    }

    #[test]
    fn max_tokens_is_truncated_and_tells_when_a_tool_call_was_cut() {
        let cut = decode(MAX_TOKENS_IN_TOOL_CALL);
        assert_eq!(
            cut.next_step(),
            NextStep::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: true
            }
        );
        // The cut call is visible, and refused as an answerable turn.
        assert_eq!(cut.tool_calls().count(), 1);
        let call = cut.tool_calls().next().unwrap().result("ignored");
        assert_eq!(
            cut.tool_results_message([call]),
            Err(ToolResultsError::NotWaitingForTools {
                stop_reason: Some(StopReason::MaxTokens)
            })
        );

        let text = response(
            json!("max_tokens"),
            json!([{"type": "text", "text": "The po"}]),
        );
        assert_eq!(
            text.next_step(),
            NextStep::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: false
            }
        );

        let nothing = response(json!("max_tokens"), json!([]));
        assert_eq!(
            nothing.next_step(),
            NextStep::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: false
            }
        );
    }

    #[test]
    fn context_window_exceeded_is_truncated_with_its_own_limit() {
        let text = response(
            json!("model_context_window_exceeded"),
            json!([{"type": "text", "text": "The po"}]),
        );
        assert_eq!(
            text.next_step(),
            NextStep::Truncated {
                limit: Truncation::ContextWindow,
                in_tool_call: false
            }
        );

        let call = response(
            json!("model_context_window_exceeded"),
            json!([tool_use("toolu_1")]),
        );
        assert_eq!(
            call.next_step(),
            NextStep::Truncated {
                limit: Truncation::ContextWindow,
                in_tool_call: true
            }
        );
    }

    #[test]
    fn pause_turn_asks_to_resume_with_the_content_unchanged() {
        let paused = decode(PAUSE_TURN);
        let raw: Value = serde_json::from_str(PAUSE_TURN).unwrap();

        assert_eq!(paused.next_step(), NextStep::Resume);
        // The server tool call without a result is not a call to run here.
        assert_eq!(paused.tool_calls().count(), 0);
        assert_eq!(
            serde_json::to_value(paused.assistant_message()).unwrap(),
            json!({"role": "assistant", "content": raw["content"]})
        );
    }

    #[test]
    fn refusal_is_refused_with_its_details_when_there_are_some() {
        let refused = decode(REFUSAL);
        let NextStep::Refused { details } = refused.next_step() else {
            panic!("expected Refused, got {:?}", refused.next_step());
        };
        let details = details.unwrap();
        assert_eq!(details.category.as_deref(), Some("cyber"));
        assert!(details.explanation.as_deref().unwrap().contains("cyber"));
        assert!(refused.content.is_empty());

        let bare = response(json!("refusal"), json!([tool_use("toolu_1")]));
        assert_eq!(bare.next_step(), NextStep::Refused { details: None });
    }

    #[test]
    fn unknown_or_missing_stop_reasons_are_unsupported() {
        let future = decode(FUTURE_FIELDS);
        assert_eq!(
            future.next_step(),
            NextStep::Unsupported {
                stop_reason: Some(&StopReason::Unknown("quantum_decoherence".to_owned()))
            }
        );

        // Even with a tool call in the content, nothing is to be run.
        let unknown = response(json!("later"), json!([tool_use("toolu_1")]));
        assert!(matches!(unknown.next_step(), NextStep::Unsupported { .. }));

        let none = response(json!(null), json!([tool_use("toolu_1")]));
        assert_eq!(
            none.next_step(),
            NextStep::Unsupported { stop_reason: None }
        );
    }

    #[test]
    fn tool_use_stop_without_a_tool_call_is_unsupported() {
        let no_call = response(json!("tool_use"), json!([{"type": "text", "text": "Hm."}]));

        assert_eq!(
            no_call.next_step(),
            NextStep::Unsupported {
                stop_reason: Some(&StopReason::ToolUse)
            }
        );
        assert_eq!(
            no_call.tool_results_message([]),
            Err(ToolResultsError::NotWaitingForTools {
                stop_reason: Some(StopReason::ToolUse)
            })
        );
    }

    #[test]
    fn assistant_message_keeps_every_block_unchanged_and_in_order() {
        let raw: Value = serde_json::from_str(TOOL_USE).unwrap();
        let response = decode(TOOL_USE);

        let turn = response.assistant_message();

        assert_eq!(turn.role, Role::Assistant);
        assert_eq!(turn.content, response.content);
        let types: Vec<_> = turn.content.iter().map(ContentBlock::block_type).collect();
        assert_eq!(types, [Some("thinking"), Some("text"), Some("tool_use")]);
        // The thinking block with its signature and empty text, and the
        // `caller` of the tool call, are what was received.
        assert_eq!(
            serde_json::to_value(&turn).unwrap(),
            json!({"role": "assistant", "content": raw["content"]})
        );
        assert_eq!(response.into_assistant_message(), turn);
    }

    #[test]
    fn assistant_message_keeps_unknown_blocks() {
        let raw: Value = serde_json::from_str(FUTURE_FIELDS).unwrap();

        let turn = decode(FUTURE_FIELDS).into_assistant_message();

        assert_eq!(turn.content[1].block_type(), Some("hologram"));
        assert_eq!(
            serde_json::to_value(&turn).unwrap()["content"],
            raw["content"]
        );
    }

    #[test]
    fn tool_results_message_holds_one_result_per_call() {
        let response = decode(TOOL_USE);
        let call = response.tool_calls().next().unwrap();

        let turn = response
            .tool_results_message([call.result("72°F and sunny")])
            .unwrap();

        assert_eq!(
            serde_json::to_value(&turn).unwrap(),
            json!({
                "role": "user",
                "content": [
                    {"type": "tool_result", "tool_use_id": "toolu_abc123", "content": "72°F and sunny"}
                ]
            })
        );
    }

    #[test]
    fn tool_results_message_puts_results_in_call_order() {
        let response = decode(PARALLEL);
        let calls: Vec<_> = response.tool_calls().collect();

        // Results arrive as the tools finish: last call first, one failure.
        let turn = response
            .tool_results_message([
                calls[2].error("ConnectionError: the weather service API is not available"),
                calls[0].result("15 degrees"),
                calls[1].result("14:02 CET"),
            ])
            .unwrap();

        assert_eq!(turn.role, Role::User);
        assert_eq!(
            ids(&turn),
            [
                "toolu_01A09q90qw90lq917835lq9",
                "toolu_01B7xk3mVq2fL8nP4tR6sYwZ",
                "toolu_01C4hd8sNe5gT1jK9uW2vXyA",
            ]
        );
        assert_eq!(
            serde_json::to_value(&turn).unwrap()["content"][2],
            json!({
                "type": "tool_result",
                "tool_use_id": "toolu_01C4hd8sNe5gT1jK9uW2vXyA",
                "content": "ConnectionError: the weather service API is not available",
                "is_error": true
            })
        );
    }

    #[test]
    fn tool_results_message_refuses_a_missing_result() {
        let response = decode(PARALLEL);
        let calls: Vec<_> = response.tool_calls().collect();

        assert_eq!(
            response.tool_results_message([calls[1].result("14:02 CET")]),
            Err(ToolResultsError::Missing {
                tool_use_ids: vec![
                    "toolu_01A09q90qw90lq917835lq9".to_owned(),
                    "toolu_01C4hd8sNe5gT1jK9uW2vXyA".to_owned(),
                ]
            })
        );
        assert_eq!(
            response.tool_results_message([]),
            Err(ToolResultsError::Missing {
                tool_use_ids: calls.iter().map(|call| call.id.clone()).collect()
            })
        );
    }

    #[test]
    fn tool_results_message_refuses_unexpected_and_duplicate_results() {
        let response = decode(TOOL_USE);
        let call = response.tool_calls().next().unwrap();

        assert_eq!(
            response.tool_results_message([
                call.result("sunny"),
                ToolResultBlock::success("toolu_other", "rain"),
            ]),
            Err(ToolResultsError::Unexpected {
                tool_use_id: "toolu_other".to_owned()
            })
        );
        assert_eq!(
            response.tool_results_message([call.result("sunny"), call.error("rain")]),
            Err(ToolResultsError::Duplicate {
                tool_use_id: "toolu_abc123".to_owned()
            })
        );
    }

    #[test]
    fn tool_results_message_refuses_a_response_that_does_not_wait_for_tools() {
        let finished = decode(FINAL);
        assert_eq!(
            finished.tool_results_message([ToolResultBlock::success("toolu_abc123", "sunny")]),
            Err(ToolResultsError::NotWaitingForTools {
                stop_reason: Some(StopReason::EndTurn)
            })
        );

        let refused = response(json!("refusal"), json!([tool_use("toolu_1")]));
        assert_eq!(
            refused.tool_results_message([ToolResultBlock::success("toolu_1", "ok")]),
            Err(ToolResultsError::NotWaitingForTools {
                stop_reason: Some(StopReason::Refusal)
            })
        );
    }

    #[test]
    fn calls_sharing_an_id_each_take_one_result() {
        let response = response(
            json!("tool_use"),
            json!([tool_use("toolu_1"), tool_use("toolu_1")]),
        );
        let result = || ToolResultBlock::success("toolu_1", "ok");

        let turn = response.tool_results_message([result(), result()]).unwrap();
        assert_eq!(ids(&turn), ["toolu_1", "toolu_1"]);

        assert_eq!(
            response.tool_results_message([result(), result(), result()]),
            Err(ToolResultsError::Duplicate {
                tool_use_id: "toolu_1".to_owned()
            })
        );
        assert_eq!(
            response.tool_results_message([result()]),
            Err(ToolResultsError::Missing {
                tool_use_ids: vec!["toolu_1".to_owned()]
            })
        );
    }

    #[test]
    fn tool_results_errors_name_what_is_wrong() {
        assert_eq!(
            ToolResultsError::NotWaitingForTools {
                stop_reason: Some(StopReason::MaxTokens)
            }
            .to_string(),
            "the response does not wait for tool results (stop reason: max_tokens)"
        );
        assert_eq!(
            ToolResultsError::NotWaitingForTools { stop_reason: None }.to_string(),
            "the response does not wait for tool results (stop reason: none)"
        );
        assert_eq!(
            ToolResultsError::Missing {
                tool_use_ids: vec!["toolu_1".to_owned(), "toolu_2".to_owned()]
            }
            .to_string(),
            "no tool result for the tool call(s) toolu_1, toolu_2"
        );
        assert_eq!(
            ToolResultsError::Unexpected {
                tool_use_id: "toolu_9".to_owned()
            }
            .to_string(),
            "tool result for `toolu_9`, which is not a tool call of the response"
        );
        assert_eq!(
            ToolResultsError::Duplicate {
                tool_use_id: "toolu_1".to_owned()
            }
            .to_string(),
            "more than one tool result for the tool call `toolu_1`"
        );
    }
}
