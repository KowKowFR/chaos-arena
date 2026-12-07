//! Folds the events of a message stream into the response a non-streaming
//! call would have returned.
//!
//! The accumulator rebuilds the JSON of the message: the object of
//! `message_start`, its `content` filled with the blocks as their deltas
//! complete them, and the fields and token counts of the `message_delta`
//! events on top. That JSON then goes through the decoder of the
//! non-streaming path, so a streamed [`MessagesResponse`] is equal to the
//! non-streamed one: `thinking` blocks keep their signature, blocks this crate
//! does not model are kept verbatim, and everything built on a response
//! ([`MessagesResponse::next_step`], [`MessagesResponse::assistant_message`],
//! [`MessagesResponse::tool_results_message`]) works unchanged.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::conversation::NextStep;
use crate::error::StreamErrorKind;
use crate::events::{ContentDelta, StreamEvent};
use crate::types::{ContentBlock, MessagesResponse, StopReason, Usage};

/// What a stream event gives the caller to show or to act on.
///
/// Tool input is never part of an update before it is complete: the fragments
/// of its JSON are accumulated, and the call comes whole in
/// [`StreamUpdate::Block`] once its block stops.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum StreamUpdate {
    /// Text of the answer, to append to what was shown so far (a
    /// `text_delta`).
    Text {
        /// Position of the `text` block in the content of the message.
        index: usize,
        /// The new text. Never empty.
        text: String,
    },
    /// Readable thinking text, to append to what was shown so far for this
    /// block (a `thinking_delta` that carries text).
    ///
    /// It only arrives when the request asks for it with
    /// [`ThinkingDisplay`](crate::ThinkingDisplay): with `Updates` it is a
    /// progress update, the note the model writes for whoever watches it
    /// before a tool call; with `Summarized` it is also the summary of the
    /// model's reasoning. Under the API default of current models, thinking
    /// blocks stream empty and this update never comes.
    Thinking {
        /// Position of the `thinking` block in the content of the message.
        index: usize,
        /// The new text. Never empty.
        text: String,
    },
    /// A content block is complete: the whole text of a `text` block, a tool
    /// call with its parsed input, a `thinking` block with its signature, or
    /// a block this crate does not model.
    ///
    /// A tool call seen here is not yet one to run: the stop reason comes
    /// after the blocks, and a truncated or refused response can hold a call
    /// that was cut. Run the calls that
    /// [`MessagesResponse::next_step`] returns for the final response.
    Block {
        /// Position of the block in the content of the message.
        index: usize,
        /// The block, as it will be in the final response.
        block: ContentBlock,
    },
}

impl StreamUpdate {
    /// The text to show to someone who watches the model work: the new text
    /// of [`StreamUpdate::Text`] or of [`StreamUpdate::Thinking`], `None` for
    /// a completed block (its text was already given piece by piece).
    pub fn live_text(&self) -> Option<&str> {
        match self {
            Self::Text { text, .. } | Self::Thinking { text, .. } => Some(text),
            Self::Block { .. } => None,
        }
    }
}

/// What had been received of a message when its stream failed.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct PartialMessage {
    /// Id of the message; `None` when the stream failed before
    /// `message_start`.
    pub id: Option<String>,
    /// Model that was producing the message; `None` when the stream failed
    /// before `message_start`.
    pub model: Option<String>,
    /// The content blocks that were complete, in order. A block that was
    /// still open is not here: a tool call or a `thinking` block cannot be
    /// used without its end.
    pub content: Vec<ContentBlock>,
    /// All the text received in `text` blocks, in order, the block that was
    /// still open included: what a spectator has read of the answer.
    pub text: String,
    /// Token counts known so far; `None` when the stream failed before
    /// `message_start`. The input and cache counts come with
    /// `message_start`; the output count is only final in the last
    /// `message_delta`, so it is a lower bound here.
    pub usage: Option<Usage>,
    /// The stop reason, when a `message_delta` had already given it.
    pub stop_reason: Option<StopReason>,
}

/// A tool input whose accumulated JSON text could not be parsed.
#[derive(Debug)]
struct InvalidInput {
    index: usize,
    partial_json: String,
    source: serde_json::Error,
}

/// A content block being received.
#[derive(Debug, Clone)]
struct Block {
    /// The block as JSON: what `content_block_start` gave, with the deltas
    /// applied.
    value: Map<String, Value>,
    /// The `input_json_delta` fragments received so far.
    input_json: String,
    /// `content_block_stop` was received.
    complete: bool,
}

impl Block {
    fn block_type(&self) -> Option<&str> {
        self.value.get("type").and_then(Value::as_str)
    }
}

/// Builds a [`MessagesResponse`] from the events of a message stream.
///
/// Give it every event with [`MessageAccumulator::push`], in order, then call
/// [`MessageAccumulator::finish`]. `ping` events and events of unknown types
/// are ignored. A delta of an unknown type is skipped with a warning: the
/// block is then built without it.
///
/// An `error` event is not the accumulator's to interpret: `push` ignores it,
/// and the stream it came from ends without `message_stop`, which `finish`
/// reports.
#[derive(Debug, Default)]
pub struct MessageAccumulator {
    /// The message object of `message_start`, updated by `message_delta`.
    message: Option<Map<String, Value>>,
    blocks: BTreeMap<usize, Block>,
    invalid_inputs: Vec<InvalidInput>,
    complete: bool,
}

impl MessageAccumulator {
    /// An accumulator at the start of a stream.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `message_start` was received.
    pub fn has_started(&self) -> bool {
        self.message.is_some()
    }

    /// Whether `message_stop` was received: the message is whole and
    /// [`MessageAccumulator::finish`] can build it.
    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// Folds the next event of the stream, and returns what it gives the
    /// caller to show or to act on, if anything.
    ///
    /// Fails with [`StreamErrorKind::Protocol`] when the event cannot follow
    /// the ones before it (a delta for a block that was never started, a
    /// second `message_start`, anything after `message_stop`), and with
    /// [`StreamErrorKind::Decode`] when a completed block is not a valid
    /// content block. The stream is unusable after an error.
    pub fn push(&mut self, event: StreamEvent) -> Result<Option<StreamUpdate>, StreamErrorKind> {
        let ignored = matches!(
            event,
            StreamEvent::Ping | StreamEvent::Error { .. } | StreamEvent::Unknown { .. }
        );
        if self.complete && !ignored {
            return Err(protocol("an event came after `message_stop`"));
        }

        match event {
            StreamEvent::Ping | StreamEvent::Error { .. } => Ok(None),
            StreamEvent::Unknown { event, .. } => {
                tracing::debug!(event = %event, "unknown stream event ignored");
                Ok(None)
            }
            StreamEvent::MessageStart { message } => {
                if self.message.is_some() {
                    return Err(protocol("`message_start` came twice"));
                }
                let Value::Object(message) = message else {
                    return Err(protocol("the message of `message_start` is not an object"));
                };
                self.message = Some(message);
                Ok(None)
            }
            StreamEvent::ContentBlockStart {
                index,
                content_block,
            } => {
                self.started("content_block_start")?;
                let Value::Object(value) = content_block else {
                    return Err(protocol(format!("content block {index} is not an object")));
                };
                if self.blocks.contains_key(&index) {
                    return Err(protocol(format!("content block {index} started twice")));
                }
                self.blocks.insert(
                    index,
                    Block {
                        value,
                        input_json: String::new(),
                        complete: false,
                    },
                );
                Ok(None)
            }
            StreamEvent::ContentBlockDelta { index, delta } => {
                self.started("content_block_delta")?;
                let block = self.open_block(index, "delta")?;
                apply_delta(block, index, delta)
            }
            StreamEvent::ContentBlockStop { index } => {
                self.started("content_block_stop")?;
                self.open_block(index, "stop")?;
                let block = self.close_block(index)?;
                Ok(Some(StreamUpdate::Block { index, block }))
            }
            StreamEvent::MessageDelta { delta, usage } => {
                let message = self.started("message_delta")?;
                merge_non_null(message, delta);
                merge_usage(message, usage);
                Ok(None)
            }
            StreamEvent::MessageStop => {
                self.started("message_stop")?;
                // Every block has its own stop event. Should one be missing,
                // the block ends with the message.
                let open: Vec<usize> = self
                    .blocks
                    .iter()
                    .filter(|(_, block)| !block.complete)
                    .map(|(index, _)| *index)
                    .collect();
                for index in open {
                    self.close_block(index)?;
                }
                self.complete = true;
                Ok(None)
            }
        }
    }

    /// The message object, or the error of an event that came before it.
    fn started(&mut self, event: &str) -> Result<&mut Map<String, Value>, StreamErrorKind> {
        self.message
            .as_mut()
            .ok_or_else(|| protocol(format!("`{event}` came before `message_start`")))
    }

    /// The block at `index`, which must have started and not stopped.
    fn open_block(&mut self, index: usize, event: &str) -> Result<&mut Block, StreamErrorKind> {
        match self.blocks.get_mut(&index) {
            Some(block) if !block.complete => Ok(block),
            Some(_) => Err(protocol(format!(
                "{event} for content block {index}, which has already stopped"
            ))),
            None => Err(protocol(format!(
                "{event} for content block {index}, which never started"
            ))),
        }
    }

    /// Completes the block at `index`: parses its accumulated tool input and
    /// checks that it is a valid content block.
    fn close_block(&mut self, index: usize) -> Result<ContentBlock, StreamErrorKind> {
        let Some(block) = self.blocks.get_mut(&index) else {
            return Err(protocol(format!("content block {index} never started")));
        };
        block.complete = true;

        // Without any fragment, the input stays what the block started with
        // (`{}`): the model called the tool without arguments.
        if !block.input_json.trim().is_empty() {
            let partial_json = std::mem::take(&mut block.input_json);
            match serde_json::from_str::<Value>(&partial_json) {
                Ok(input) => {
                    block.value.insert("input".to_owned(), input);
                }
                Err(source) => {
                    // Kept as text, never as an empty input: `finish` decides
                    // what the cut call means once the stop reason is known.
                    block
                        .value
                        .insert("input".to_owned(), Value::String(partial_json.clone()));
                    self.invalid_inputs.push(InvalidInput {
                        index,
                        partial_json,
                        source,
                    });
                }
            }
        }

        ContentBlock::deserialize(Value::Object(block.value.clone())).map_err(|source| {
            StreamErrorKind::Decode {
                what: format!("content block {index}"),
                source,
            }
        })
    }

    /// The message as JSON, with its content blocks in the order of their
    /// index.
    fn message_json(&self) -> Option<Value> {
        let mut message = self.message.clone()?;
        let content = self
            .blocks
            .values()
            .map(|block| Value::Object(block.value.clone()))
            .collect();
        message.insert("content".to_owned(), Value::Array(content));
        Some(Value::Object(message))
    }

    /// Builds the response once the stream is over.
    ///
    /// Fails with:
    ///
    /// - [`StreamErrorKind::Incomplete`] when `message_stop` was not
    ///   received: the body ended early, or an `error` event ended the
    ///   stream;
    /// - [`StreamErrorKind::Decode`] when the assembled message is not a
    ///   valid response, for example because no event carried its `usage`;
    /// - [`StreamErrorKind::InvalidToolInput`] when the JSON of a tool input
    ///   does not parse although the stop reason presents the response as
    ///   usable (`tool_use`, `end_turn`, `pause_turn`...). Running the call
    ///   or sending the turn back is impossible; ask for the turn again.
    ///
    /// A tool input that does not parse because the response was cut is not
    /// an error: with `max_tokens`, `model_context_window_exceeded` or
    /// `refusal`, the response is returned and
    /// [`MessagesResponse::next_step`] reports the truncation or the refusal
    /// exactly as it does outside streaming, with
    /// [`NextStep::Truncated::in_tool_call`] set when the cut call is the
    /// last block. The input of that call is then the JSON text received, as
    /// a JSON string: visibly not an input, and never run.
    pub fn finish(mut self) -> Result<MessagesResponse, StreamErrorKind> {
        self.build()
    }

    /// [`MessageAccumulator::finish`], leaving the accumulator in place so
    /// that a failure can still be reported with what was received.
    pub(crate) fn build(&mut self) -> Result<MessagesResponse, StreamErrorKind> {
        if !self.complete {
            return Err(StreamErrorKind::Incomplete);
        }
        let message = self.message_json().ok_or(StreamErrorKind::Incomplete)?;
        let response =
            MessagesResponse::deserialize(message).map_err(|source| StreamErrorKind::Decode {
                what: "assembled message".to_owned(),
                source,
            })?;

        let Some(invalid) = std::mem::take(&mut self.invalid_inputs).into_iter().next() else {
            return Ok(response);
        };
        // When the step tells the caller to discard the content, the cut call
        // is part of what the step already reports.
        let discarded = matches!(
            response.next_step(),
            NextStep::Truncated { .. } | NextStep::Refused { .. } | NextStep::Unsupported { .. }
        );
        if discarded {
            return Ok(response);
        }

        let block = self.blocks.get(&invalid.index);
        let field = |name: &str| {
            block
                .and_then(|block| block.value.get(name))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        Err(StreamErrorKind::InvalidToolInput {
            index: invalid.index,
            id: field("id"),
            name: field("name"),
            partial_json: invalid.partial_json,
            source: invalid.source,
        })
    }

    /// What was received so far, for a caller whose stream failed.
    pub fn partial(&self) -> PartialMessage {
        let field = |name: &str| {
            self.message
                .as_ref()
                .and_then(|message| message.get(name))
                .cloned()
        };
        let text_of = |name: &str| field(name).and_then(|value| value.as_str().map(str::to_owned));

        PartialMessage {
            id: text_of("id"),
            model: text_of("model"),
            content: self
                .blocks
                .values()
                .filter(|block| block.complete)
                .filter_map(|block| {
                    ContentBlock::deserialize(Value::Object(block.value.clone())).ok()
                })
                .collect(),
            text: self
                .blocks
                .values()
                .filter(|block| block.block_type() == Some("text"))
                .filter_map(|block| block.value.get("text").and_then(Value::as_str))
                .collect(),
            usage: field("usage").and_then(|usage| Usage::deserialize(usage).ok()),
            stop_reason: text_of("stop_reason").map(StopReason::from),
        }
    }
}

fn protocol(message: impl Into<String>) -> StreamErrorKind {
    StreamErrorKind::Protocol(message.into())
}

/// Applies a delta to its block; returns the update it gives the caller.
fn apply_delta(
    block: &mut Block,
    index: usize,
    delta: ContentDelta,
) -> Result<Option<StreamUpdate>, StreamErrorKind> {
    match delta {
        ContentDelta::Text(text) => {
            append(block, index, "text", &text)?;
            Ok((!text.is_empty()).then_some(StreamUpdate::Text { index, text }))
        }
        ContentDelta::Thinking(text) => {
            append(block, index, "thinking", &text)?;
            Ok((!text.is_empty()).then_some(StreamUpdate::Thinking { index, text }))
        }
        ContentDelta::Signature(signature) => {
            block
                .value
                .insert("signature".to_owned(), Value::String(signature));
            Ok(None)
        }
        ContentDelta::InputJson(partial_json) => {
            block.input_json.push_str(&partial_json);
            Ok(None)
        }
        ContentDelta::Citation(citation) => {
            let citations = block
                .value
                .entry("citations")
                .or_insert_with(|| Value::Array(Vec::new()));
            if citations.is_null() {
                *citations = Value::Array(Vec::new());
            }
            match citations {
                Value::Array(citations) => citations.push(citation),
                _ => {
                    return Err(protocol(format!(
                        "citation for content block {index}, whose `citations` is not an array"
                    )))
                }
            }
            Ok(None)
        }
        ContentDelta::Other(delta) => {
            let delta_type = delta.get("type").and_then(Value::as_str).unwrap_or("none");
            tracing::warn!(
                index,
                delta_type,
                block_type = block.block_type().unwrap_or("none"),
                "unknown content block delta skipped: the block is built without it"
            );
            Ok(None)
        }
    }
}

/// Appends `text` to the string field `field` of the block.
fn append(block: &mut Block, index: usize, field: &str, text: &str) -> Result<(), StreamErrorKind> {
    let value = block
        .value
        .entry(field)
        .or_insert_with(|| Value::String(String::new()));
    if value.is_null() {
        *value = Value::String(String::new());
    }
    match value {
        Value::String(current) => {
            current.push_str(text);
            Ok(())
        }
        _ => Err(protocol(format!(
            "`{field}` delta for content block {index}, whose `{field}` is not a string"
        ))),
    }
}

/// Copies the fields of `changes` into `target`. A `null` never replaces a
/// value: the events of a stream add to the message, they take nothing back.
fn merge_non_null(target: &mut Map<String, Value>, changes: Map<String, Value>) {
    for (field, value) in changes {
        if !value.is_null() || !target.contains_key(&field) {
            target.insert(field, value);
        }
    }
}

/// Applies the cumulative `usage` of a `message_delta` to the message: every
/// count that is present and not `null` replaces the one known so far.
fn merge_usage(message: &mut Map<String, Value>, usage: Map<String, Value>) {
    if usage.is_empty() {
        return;
    }
    let current = message
        .entry("usage")
        .or_insert_with(|| Value::Object(Map::new()));
    if !current.is_object() {
        *current = Value::Object(Map::new());
    }
    if let Value::Object(current) = current {
        merge_non_null(current, usage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::Truncation;
    use crate::sse::SseDecoder;
    use crate::types::{Message, Role};
    use serde_json::json;

    const STREAM_TEXT: &str = include_str!("../tests/fixtures/stream_text.sse");
    const STREAM_TOOL_USE: &str = include_str!("../tests/fixtures/stream_tool_use.sse");
    const STREAM_TOOL_FINAL: &str = include_str!("../tests/fixtures/stream_tool_final.sse");
    const STREAM_PARALLEL: &str = include_str!("../tests/fixtures/stream_tool_use_parallel.sse");
    const STREAM_UPDATES: &str = include_str!("../tests/fixtures/stream_thinking_updates.sse");
    const STREAM_UNKNOWN: &str = include_str!("../tests/fixtures/stream_unknown.sse");
    const STREAM_MAX_TOKENS: &str =
        include_str!("../tests/fixtures/stream_max_tokens_tool_use.sse");

    const MESSAGE_SUCCESS: &str = include_str!("../tests/fixtures/message_success.json");
    const MESSAGE_TOOL_USE: &str = include_str!("../tests/fixtures/message_tool_use.json");
    const MESSAGE_TOOL_FINAL: &str = include_str!("../tests/fixtures/message_tool_final.json");
    const MESSAGE_PARALLEL: &str = include_str!("../tests/fixtures/message_tool_use_parallel.json");
    const MESSAGE_UPDATES: &str = include_str!("../tests/fixtures/message_thinking_updates.json");
    const MESSAGE_FUTURE_FIELDS: &str =
        include_str!("../tests/fixtures/message_future_fields.json");
    const MESSAGE_MAX_TOKENS: &str =
        include_str!("../tests/fixtures/message_max_tokens_tool_use.json");

    /// The typed events of a stream fixture.
    fn events(stream: &str) -> Vec<StreamEvent> {
        SseDecoder::new()
            .feed(stream.as_bytes())
            .iter()
            .map(|event| StreamEvent::parse(event).unwrap())
            .collect()
    }

    /// A typed event from its JSON data.
    fn event(data: Value) -> StreamEvent {
        let event = crate::sse::SseEvent {
            event: None,
            data: data.to_string(),
        };
        StreamEvent::parse(&event).unwrap()
    }

    fn message_start() -> StreamEvent {
        event(json!({"type": "message_start", "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
            "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": {"input_tokens": 412, "cache_creation_input_tokens": 7,
                      "cache_read_input_tokens": 9, "output_tokens": 1}
        }}))
    }

    fn block_start(index: usize, block: Value) -> StreamEvent {
        event(json!({"type": "content_block_start", "index": index, "content_block": block}))
    }

    fn tool_start(index: usize, id: &str) -> StreamEvent {
        block_start(
            index,
            json!({"type": "tool_use", "id": id, "name": "get_weather", "input": {}}),
        )
    }

    fn delta(index: usize, delta: Value) -> StreamEvent {
        event(json!({"type": "content_block_delta", "index": index, "delta": delta}))
    }

    fn input_json(index: usize, fragment: &str) -> StreamEvent {
        delta(
            index,
            json!({"type": "input_json_delta", "partial_json": fragment}),
        )
    }

    fn text_delta(index: usize, text: &str) -> StreamEvent {
        delta(index, json!({"type": "text_delta", "text": text}))
    }

    fn block_stop(index: usize) -> StreamEvent {
        event(json!({"type": "content_block_stop", "index": index}))
    }

    fn message_delta(stop_reason: &str, output_tokens: u64) -> StreamEvent {
        event(json!({
            "type": "message_delta",
            "delta": {"stop_reason": stop_reason, "stop_sequence": null},
            "usage": {"output_tokens": output_tokens}
        }))
    }

    fn message_stop() -> StreamEvent {
        event(json!({"type": "message_stop"}))
    }

    /// Folds the events; returns the updates and the accumulator.
    fn fold(events: Vec<StreamEvent>) -> (Vec<StreamUpdate>, MessageAccumulator) {
        let mut accumulator = MessageAccumulator::new();
        let updates = events
            .into_iter()
            .filter_map(|event| accumulator.push(event).unwrap())
            .collect();
        (updates, accumulator)
    }

    fn response(events: Vec<StreamEvent>) -> MessagesResponse {
        fold(events).1.finish().unwrap()
    }

    fn decode(fixture: &str) -> MessagesResponse {
        serde_json::from_str(fixture).unwrap()
    }

    /// The error of pushing `last` after `before`.
    fn protocol_error(before: Vec<StreamEvent>, last: StreamEvent) -> String {
        let (_, mut accumulator) = fold(before);
        match accumulator.push(last) {
            Err(StreamErrorKind::Protocol(message)) => message,
            other => panic!("expected a protocol error, got {other:?}"),
        }
    }

    #[test]
    fn every_stream_folds_into_the_response_of_the_non_streaming_call() {
        for (stream, message) in [
            (STREAM_TEXT, MESSAGE_SUCCESS),
            (STREAM_TOOL_USE, MESSAGE_TOOL_USE),
            (STREAM_TOOL_FINAL, MESSAGE_TOOL_FINAL),
            (STREAM_PARALLEL, MESSAGE_PARALLEL),
            (STREAM_UPDATES, MESSAGE_UPDATES),
            (STREAM_UNKNOWN, MESSAGE_FUTURE_FIELDS),
        ] {
            let streamed = response(events(stream));
            let expected = decode(message);

            assert_eq!(streamed, expected);
            assert_eq!(streamed.next_step(), expected.next_step());
        }
    }

    #[test]
    fn streamed_assistant_turn_is_replayed_as_the_non_streamed_one() {
        // Thinking blocks with their signature, the `caller` of the tool
        // calls and the block this crate does not model go back unchanged.
        for (stream, message) in [
            (STREAM_TOOL_USE, MESSAGE_TOOL_USE),
            (STREAM_PARALLEL, MESSAGE_PARALLEL),
            (STREAM_UPDATES, MESSAGE_UPDATES),
            (STREAM_UNKNOWN, MESSAGE_FUTURE_FIELDS),
        ] {
            let raw: Value = serde_json::from_str(message).unwrap();
            let turn = response(events(stream)).into_assistant_message();

            assert_eq!(
                serde_json::to_value(&turn).unwrap(),
                json!({"role": "assistant", "content": raw["content"]})
            );
        }
    }

    #[test]
    fn streamed_tool_calls_are_answered_like_non_streamed_ones() {
        let streamed = response(events(STREAM_PARALLEL));
        let NextStep::RunTools(calls) = streamed.next_step() else {
            panic!("expected RunTools, got {:?}", streamed.next_step());
        };
        let inputs: Vec<_> = calls.iter().map(|call| call.input.clone()).collect();
        assert_eq!(
            inputs,
            [
                json!({"location": "San Francisco, CA", "unit": "celsius"}),
                json!({"timezone": "Europe/Paris"}),
                json!({"location": "Paris", "unit": "celsius"}),
            ]
        );

        let results = calls.iter().map(|call| call.result("ok"));
        let turn: Message = streamed.tool_results_message(results).unwrap();
        assert_eq!(turn.role, Role::User);
        assert_eq!(turn.content.len(), 3);
    }

    #[test]
    fn usage_is_the_start_counts_with_the_cumulative_counts_on_top() {
        let text = response(events(STREAM_TEXT));
        assert_eq!(text.usage.input_tokens, 2095);
        assert_eq!(text.usage.cache_creation_input_tokens, 2051);
        assert_eq!(text.usage.cache_read_input_tokens, 1024);
        assert_eq!(text.usage.output_tokens, 503);

        // Counts restated by `message_delta` replace the ones of
        // `message_start`; `null` and missing counts leave them alone; the
        // last `message_delta` wins.
        let restated = response(vec![
            message_start(),
            event(json!({
                "type": "message_delta",
                "delta": {"stop_reason": "pause_turn"},
                "usage": {"input_tokens": 10682, "cache_creation_input_tokens": null,
                          "output_tokens": 300, "server_tool_use": {"web_search_requests": 1}}
            })),
            event(json!({
                "type": "message_delta",
                "delta": {"stop_reason": "end_turn", "stop_sequence": null},
                "usage": {"output_tokens": 510}
            })),
            message_stop(),
        ]);
        assert_eq!(restated.usage.input_tokens, 10682);
        assert_eq!(restated.usage.cache_creation_input_tokens, 7);
        assert_eq!(restated.usage.cache_read_input_tokens, 9);
        assert_eq!(restated.usage.output_tokens, 510);
        assert_eq!(restated.stop_reason, Some(StopReason::EndTurn));

        // Without any `usage` in `message_delta`, the counts of
        // `message_start` stand.
        let unchanged = response(vec![
            message_start(),
            event(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}})),
            message_stop(),
        ]);
        assert_eq!(unchanged.usage.input_tokens, 412);
        assert_eq!(unchanged.usage.output_tokens, 1);
    }

    #[test]
    fn later_message_delta_adds_to_the_earlier_ones_and_null_takes_nothing_back() {
        let streamed = response(vec![
            message_start(),
            event(json!({
                "type": "message_delta",
                "delta": {"stop_reason": "stop_sequence", "stop_sequence": "DONE"},
                "usage": {"output_tokens": 8}
            })),
            event(json!({
                "type": "message_delta",
                "delta": {"stop_reason": null, "stop_sequence": null, "container": null},
                "usage": {"output_tokens": 9, "input_tokens": null}
            })),
            message_stop(),
        ]);

        assert_eq!(streamed.stop_reason, Some(StopReason::StopSequence));
        assert_eq!(streamed.stop_sequence.as_deref(), Some("DONE"));
        assert_eq!(streamed.usage.output_tokens, 9);
        assert_eq!(streamed.usage.input_tokens, 412);
    }

    #[test]
    fn message_without_any_usage_is_a_decode_error() {
        let (_, accumulator) = fold(vec![
            event(json!({"type": "message_start", "message": {
                "id": "msg_1", "type": "message", "role": "assistant",
                "model": "claude-opus-5-5", "content": []
            }})),
            event(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}})),
            message_stop(),
        ]);

        match accumulator.finish() {
            Err(StreamErrorKind::Decode { what, .. }) => assert_eq!(what, "assembled message"),
            other => panic!("expected a decode error, got {other:?}"),
        }
    }

    #[test]
    fn usage_given_only_by_message_delta_is_used() {
        let streamed = response(vec![
            event(json!({"type": "message_start", "message": {
                "id": "msg_1", "type": "message", "role": "assistant",
                "model": "claude-opus-5-5", "content": []
            }})),
            event(json!({
                "type": "message_delta",
                "delta": {"stop_reason": "end_turn"},
                "usage": {"input_tokens": 3, "output_tokens": 5}
            })),
            message_stop(),
        ]);

        assert_eq!(streamed.usage.input_tokens, 3);
        assert_eq!(streamed.usage.output_tokens, 5);
    }

    #[test]
    fn text_and_thinking_text_are_given_as_they_arrive() {
        let (updates, _) = fold(events(STREAM_UPDATES));

        let live: Vec<_> = updates.iter().filter_map(StreamUpdate::live_text).collect();
        assert_eq!(
            live,
            [
                "Confirmed the retry path never refreshes the expired token.",
                " Editing auth.py to add the refresh call.",
            ]
        );
        // The empty reasoning block gave its completed block first.
        assert_eq!(
            updates[1],
            StreamUpdate::Thinking {
                index: 1,
                text: "Confirmed the retry path never refreshes the expired token.".to_owned()
            }
        );

        let (updates, _) = fold(events(STREAM_TOOL_USE));
        let live: Vec<_> = updates.iter().filter_map(StreamUpdate::live_text).collect();
        assert_eq!(live, ["Let", " me check", " the weather", "."]);
        assert!(matches!(&updates[1], StreamUpdate::Text { index: 1, text } if text == "Let"));
    }

    #[test]
    fn empty_deltas_signatures_and_tool_input_fragments_give_no_update() {
        let (updates, _) = fold(events(STREAM_TOOL_USE));

        // One update per completed block, one per piece of text, and nothing
        // for the empty thinking delta, the signature, the ping and the four
        // fragments of the tool input.
        let kinds: Vec<_> = updates
            .iter()
            .map(|update| match update {
                StreamUpdate::Text { .. } => "text",
                StreamUpdate::Thinking { .. } => "thinking",
                StreamUpdate::Block { .. } => "block",
            })
            .collect();
        assert_eq!(
            kinds,
            ["block", "text", "text", "text", "text", "block", "block"]
        );
    }

    #[test]
    fn tool_call_is_given_whole_once_its_block_stops() {
        let mut accumulator = MessageAccumulator::new();
        accumulator.push(message_start()).unwrap();
        accumulator.push(tool_start(0, "toolu_1")).unwrap();
        for fragment in ["", "{\"location\":", " \"Par", "is\"}"] {
            assert_eq!(accumulator.push(input_json(0, fragment)).unwrap(), None);
        }

        let update = accumulator.push(block_stop(0)).unwrap();

        let Some(StreamUpdate::Block { index: 0, block }) = update else {
            panic!("expected the completed block, got {update:?}");
        };
        let call = block.as_tool_use().unwrap();
        assert_eq!(call.id, "toolu_1");
        assert_eq!(call.name, "get_weather");
        assert_eq!(call.input, json!({"location": "Paris"}));
        assert_eq!(StreamUpdate::Block { index: 0, block }.live_text(), None);
    }

    #[test]
    fn completed_blocks_are_given_as_they_are_in_the_response() {
        let (updates, accumulator) = fold(events(STREAM_UNKNOWN));
        let blocks: Vec<_> = updates
            .into_iter()
            .filter_map(|update| match update {
                StreamUpdate::Block { block, .. } => Some(block),
                _ => None,
            })
            .collect();

        assert_eq!(blocks, accumulator.finish().unwrap().content);
        assert_eq!(blocks[1].block_type(), Some("hologram"));
    }

    #[test]
    fn tool_call_without_input_fragments_keeps_its_empty_input() {
        // The non-streaming fixture of a response cut inside a tool call has
        // an empty input: its stream has no fragment to accumulate.
        let streamed = response(vec![
            event(json!({"type": "message_start", "message": {
                "id": "msg_01Cq9w938a90dw8s", "type": "message", "role": "assistant",
                "model": "claude-opus-5-5", "content": [], "stop_reason": null,
                "stop_sequence": null,
                "usage": {"input_tokens": 412, "cache_creation_input_tokens": 0,
                          "cache_read_input_tokens": 0, "output_tokens": 1}
            }})),
            block_start(0, json!({"type": "text", "text": ""})),
            text_delta(0, "Let me check the weather."),
            block_stop(0),
            block_start(
                1,
                json!({"type": "tool_use", "id": "toolu_01D7FLrfh4GYq7yT1ULFeyMV",
                       "name": "get_weather", "input": {}, "caller": {"type": "direct"}}),
            ),
            input_json(1, ""),
            block_stop(1),
            message_delta("max_tokens", 24),
            message_stop(),
        ]);

        assert_eq!(streamed, decode(MESSAGE_MAX_TOKENS));
    }

    #[test]
    fn tool_input_cut_by_max_tokens_is_reported_as_the_non_streaming_truncation() {
        let streamed = response(events(STREAM_MAX_TOKENS));
        let expected = decode(MESSAGE_MAX_TOKENS);

        assert_eq!(
            streamed.next_step(),
            NextStep::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: true
            }
        );
        assert_eq!(streamed.next_step(), expected.next_step());
        // The cut input is neither parsed nor emptied: it is the text that
        // was received.
        let call = streamed.tool_calls().next().unwrap();
        assert_eq!(call.id, "toolu_01D7FLrfh4GYq7yT1ULFeyMV");
        assert_eq!(call.input, json!("{\"location\": \"San Fra"));
        assert!(call
            .parse_input::<serde_json::Map<String, Value>>()
            .is_err());
        // Everything else is the non-streamed response.
        assert_eq!(streamed.content[0], expected.content[0]);
        assert_eq!(streamed.usage, expected.usage);
        assert_eq!(streamed.stop_reason, expected.stop_reason);
        assert_eq!(streamed.id, expected.id);
    }

    #[test]
    fn tool_input_cut_by_a_refusal_or_the_context_window_is_not_an_error() {
        for (stop_reason, refused) in [("refusal", true), ("model_context_window_exceeded", false)]
        {
            let streamed = response(vec![
                message_start(),
                tool_start(0, "toolu_1"),
                input_json(0, "{\"location\": \"Pa"),
                block_stop(0),
                event(json!({
                    "type": "message_delta",
                    "delta": {
                        "stop_reason": stop_reason,
                        "stop_sequence": null,
                        "stop_details": {"type": "refusal", "category": "cyber",
                                         "explanation": "Declined."}
                    },
                    "usage": {"output_tokens": 9}
                })),
                message_stop(),
            ]);

            if refused {
                let NextStep::Refused { details } = streamed.next_step() else {
                    panic!("expected Refused, got {:?}", streamed.next_step());
                };
                assert_eq!(details.unwrap().category.as_deref(), Some("cyber"));
            } else {
                assert_eq!(
                    streamed.next_step(),
                    NextStep::Truncated {
                        limit: Truncation::ContextWindow,
                        in_tool_call: true
                    }
                );
            }
        }
    }

    #[test]
    fn invalid_tool_input_in_a_usable_response_is_a_typed_error() {
        for stop_reason in ["tool_use", "end_turn", "pause_turn"] {
            let (_, accumulator) = fold(vec![
                message_start(),
                tool_start(0, "toolu_1"),
                input_json(0, "{\"location\": \"Paris\""),
                input_json(0, ", oops}"),
                block_stop(0),
                tool_start(1, "toolu_2"),
                input_json(1, "{}"),
                block_stop(1),
                message_delta(stop_reason, 30),
                message_stop(),
            ]);

            match accumulator.finish() {
                Err(StreamErrorKind::InvalidToolInput {
                    index,
                    id,
                    name,
                    partial_json,
                    ..
                }) => {
                    assert_eq!(index, 0);
                    assert_eq!(id.as_deref(), Some("toolu_1"));
                    assert_eq!(name.as_deref(), Some("get_weather"));
                    assert_eq!(partial_json, "{\"location\": \"Paris\", oops}");
                }
                other => panic!("expected an invalid tool input, got {other:?}"),
            }
        }
    }

    #[test]
    fn tool_input_that_is_valid_json_but_not_an_object_is_kept_as_it_is() {
        // Same as outside streaming: the input is model output, to validate
        // before running the tool.
        let streamed = response(vec![
            message_start(),
            tool_start(0, "toolu_1"),
            input_json(0, "[1, "),
            input_json(0, "2]"),
            block_stop(0),
            message_delta("tool_use", 12),
            message_stop(),
        ]);

        assert_eq!(streamed.tool_calls().next().unwrap().input, json!([1, 2]));
    }

    #[test]
    fn input_fragments_complete_blocks_this_crate_does_not_model() {
        let streamed = response(vec![
            message_start(),
            block_start(
                0,
                json!({"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search",
                       "input": {}}),
            ),
            input_json(0, ""),
            input_json(0, "{\"query"),
            input_json(0, "\": \"weather NYC\"}"),
            block_stop(0),
            block_start(
                1,
                json!({"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1",
                       "content": [{"type": "web_search_result", "title": "Weather"}]}),
            ),
            block_stop(1),
            message_delta("pause_turn", 40),
            message_stop(),
        ]);

        assert_eq!(
            serde_json::to_value(&streamed.content).unwrap(),
            json!([
                {"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search",
                 "input": {"query": "weather NYC"}},
                {"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1",
                 "content": [{"type": "web_search_result", "title": "Weather"}]}
            ])
        );
        assert_eq!(streamed.next_step(), NextStep::Resume);
    }

    #[test]
    fn citations_are_appended_to_their_block() {
        let (_, mut accumulator) = fold(vec![
            message_start(),
            block_start(0, json!({"type": "text", "text": "", "citations": null})),
            text_delta(0, "The grass is green."),
            delta(
                0,
                json!({"type": "citations_delta",
                       "citation": {"type": "char_location", "cited_text": "green"}}),
            ),
            delta(
                0,
                json!({"type": "citations_delta",
                       "citation": {"type": "char_location", "cited_text": "grass"}}),
            ),
        ]);

        assert_eq!(
            accumulator.blocks[&0].value["citations"],
            json!([
                {"type": "char_location", "cited_text": "green"},
                {"type": "char_location", "cited_text": "grass"}
            ])
        );
        assert!(accumulator.push(block_stop(0)).unwrap().is_some());
    }

    #[test]
    fn unknown_deltas_and_events_are_skipped_without_failing() {
        let (updates, accumulator) = fold(vec![
            event(json!({"type": "ping"})),
            event(json!({"type": "quantum_state"})),
            message_start(),
            block_start(0, json!({"type": "text", "text": ""})),
            delta(0, json!({"type": "hologram_delta", "flicker": 0.5})),
            text_delta(0, "Hi"),
            event(json!({"type": "error", "error": {"type": "overloaded_error", "message": "x"}})),
            block_stop(0),
            message_delta("end_turn", 2),
            message_stop(),
            event(json!({"type": "ping"})),
            event(json!({"type": "quantum_state"})),
        ]);

        assert_eq!(updates.len(), 2);
        assert_eq!(accumulator.finish().unwrap().text(), "Hi");
    }

    #[test]
    fn block_left_open_ends_with_the_message() {
        let streamed = response(vec![
            message_start(),
            block_start(0, json!({"type": "text", "text": ""})),
            text_delta(0, "Checking."),
            tool_start(1, "toolu_1"),
            input_json(1, "{\"location\": \"Paris\"}"),
            message_delta("tool_use", 12),
            message_stop(),
        ]);

        assert_eq!(streamed.text(), "Checking.");
        assert_eq!(
            streamed.tool_calls().next().unwrap().input,
            json!({"location": "Paris"})
        );
    }

    #[test]
    fn blocks_are_ordered_by_index_whatever_their_arrival_order() {
        let streamed = response(vec![
            message_start(),
            block_start(1, json!({"type": "text", "text": ""})),
            block_start(0, json!({"type": "text", "text": ""})),
            text_delta(1, "second"),
            text_delta(0, "first, "),
            block_stop(1),
            block_stop(0),
            message_delta("end_turn", 4),
            message_stop(),
        ]);

        assert_eq!(streamed.text(), "first, second");
    }

    #[test]
    fn events_out_of_order_are_protocol_errors() {
        let text = || block_start(0, json!({"type": "text", "text": ""}));

        assert_eq!(
            protocol_error(vec![], text()),
            "`content_block_start` came before `message_start`"
        );
        assert_eq!(
            protocol_error(vec![], message_delta("end_turn", 1)),
            "`message_delta` came before `message_start`"
        );
        assert_eq!(
            protocol_error(vec![], message_stop()),
            "`message_stop` came before `message_start`"
        );
        assert_eq!(
            protocol_error(vec![message_start()], message_start()),
            "`message_start` came twice"
        );
        assert_eq!(
            protocol_error(vec![message_start(), text()], text()),
            "content block 0 started twice"
        );
        assert_eq!(
            protocol_error(vec![message_start()], text_delta(3, "x")),
            "delta for content block 3, which never started"
        );
        assert_eq!(
            protocol_error(vec![message_start()], block_stop(3)),
            "stop for content block 3, which never started"
        );
        assert_eq!(
            protocol_error(
                vec![message_start(), text(), block_stop(0)],
                text_delta(0, "x")
            ),
            "delta for content block 0, which has already stopped"
        );
        assert_eq!(
            protocol_error(vec![message_start(), text(), block_stop(0)], block_stop(0)),
            "stop for content block 0, which has already stopped"
        );
        assert_eq!(
            protocol_error(vec![message_start(), message_stop()], text()),
            "an event came after `message_stop`"
        );
        assert_eq!(
            protocol_error(
                vec![
                    message_start(),
                    block_start(0, json!({"type": "odd", "text": 7}))
                ],
                text_delta(0, "x")
            ),
            "`text` delta for content block 0, whose `text` is not a string"
        );
        assert_eq!(
            protocol_error(
                vec![
                    message_start(),
                    block_start(0, json!({"type": "text", "text": "", "citations": 7}))
                ],
                delta(0, json!({"type": "citations_delta", "citation": {}}))
            ),
            "citation for content block 0, whose `citations` is not an array"
        );
    }

    #[test]
    fn completed_block_that_is_not_a_valid_block_is_a_decode_error() {
        let (_, mut accumulator) = fold(vec![
            message_start(),
            block_start(0, json!({"type": "tool_use", "name": "pods", "input": {}})),
        ]);

        match accumulator.push(block_stop(0)) {
            Err(StreamErrorKind::Decode { what, .. }) => assert_eq!(what, "content block 0"),
            other => panic!("expected a decode error, got {other:?}"),
        }
    }

    #[test]
    fn finish_before_message_stop_is_incomplete() {
        assert!(matches!(
            MessageAccumulator::new().finish(),
            Err(StreamErrorKind::Incomplete)
        ));

        let (_, accumulator) = fold(vec![
            message_start(),
            block_start(0, json!({"type": "text", "text": ""})),
            text_delta(0, "The po"),
            block_stop(0),
            message_delta("end_turn", 3),
        ]);
        assert!(!accumulator.is_complete());
        assert!(matches!(
            accumulator.finish(),
            Err(StreamErrorKind::Incomplete)
        ));
    }

    #[test]
    fn progress_is_visible_through_has_started_and_is_complete() {
        let mut accumulator = MessageAccumulator::new();
        assert!(!accumulator.has_started());
        assert!(!accumulator.is_complete());

        accumulator.push(event(json!({"type": "ping"}))).unwrap();
        assert!(!accumulator.has_started());

        accumulator.push(message_start()).unwrap();
        assert!(accumulator.has_started());
        assert!(!accumulator.is_complete());

        accumulator.push(message_delta("end_turn", 1)).unwrap();
        accumulator.push(message_stop()).unwrap();
        assert!(accumulator.is_complete());
    }

    #[test]
    fn partial_message_holds_what_was_received() {
        assert_eq!(
            MessageAccumulator::new().partial(),
            PartialMessage::default()
        );

        let (_, accumulator) = fold(vec![
            message_start(),
            block_start(
                0,
                json!({"type": "thinking", "thinking": "", "signature": ""}),
            ),
            delta(0, json!({"type": "signature_delta", "signature": "EqQB"})),
            block_stop(0),
            block_start(1, json!({"type": "text", "text": ""})),
            text_delta(1, "Checking the pods."),
            block_stop(1),
            tool_start(2, "toolu_1"),
            input_json(2, "{\"location\": \"Par"),
            block_start(3, json!({"type": "text", "text": ""})),
            text_delta(3, " The po"),
        ]);

        let partial = accumulator.partial();

        assert_eq!(partial.id.as_deref(), Some("msg_1"));
        assert_eq!(partial.model.as_deref(), Some("claude-opus-5-5"));
        // The two complete blocks; the open tool call and the open text
        // block are left out of the content.
        assert_eq!(
            serde_json::to_value(&partial.content).unwrap(),
            json!([
                {"type": "thinking", "thinking": "", "signature": "EqQB"},
                {"type": "text", "text": "Checking the pods."}
            ])
        );
        assert_eq!(partial.text, "Checking the pods. The po");
        let usage = partial.usage.unwrap();
        assert_eq!(usage.input_tokens, 412);
        assert_eq!(usage.cache_creation_input_tokens, 7);
        assert_eq!(usage.cache_read_input_tokens, 9);
        assert_eq!(usage.output_tokens, 1);
        assert_eq!(partial.stop_reason, None);
    }

    #[test]
    fn partial_message_follows_the_message_deltas() {
        let (_, accumulator) = fold(vec![message_start(), message_delta("max_tokens", 77)]);

        let partial = accumulator.partial();

        assert_eq!(partial.stop_reason, Some(StopReason::MaxTokens));
        assert_eq!(partial.usage.unwrap().output_tokens, 77);
        assert!(partial.content.is_empty());
        assert_eq!(partial.text, "");
    }
}
