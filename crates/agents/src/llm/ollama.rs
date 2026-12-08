//! [`Llm`] over the chat API of a local Ollama server.
//!
//! Written from the Ollama documentation (`docs/api.md`, the tool calling,
//! streaming, thinking, usage and errors pages, and `docs/openapi.yaml` of
//! the `ollama/ollama` repository) and tested against a local fake server
//! only: **this adapter has never talked to a real Ollama**. The fixtures it
//! is tested with are transcribed from the examples of those pages;
//! `tests/llm_ollama.rs` says from which.
//!
//! # How a turn is translated
//!
//! | In the trait | In `POST /api/chat` |
//! | --- | --- |
//! | system prompt | first message, `role: "system"` |
//! | user text | `role: "user"`, `content` |
//! | assistant turn | `role: "assistant"` with `content`, `thinking` and `tool_calls` |
//! | tool definition | `{"type": "function", "function": {name, description, parameters}}` |
//! | tool call | `tool_calls[i].function`: `name` and `arguments`, an object |
//! | tool result | one `role: "tool"` message per result, with `tool_name` and `content`, in call order |
//! | live text | `message.thinking` is reasoning, `message.content` is the answer |
//! | usage | `prompt_eval_count`, `prompt_eval_cached_count` and `eval_count` of the last chunk |
//!
//! The response is always streamed: one JSON object per line, the last one
//! with `done: true`.
//!
//! # What a local model gets wrong
//!
//! - **A tool that does not exist, or arguments that do not fit the schema.**
//!   Not the adapter's to judge: the call is returned as the model made it,
//!   the caller's tool runner refuses it, and the refusal goes back to the
//!   model as a tool result.
//! - **Arguments that are not an object.** The documentation says they are
//!   one. When they are a string, the adapter reads it as JSON if it parses
//!   (the habit of other chat APIs) and returns it as it is otherwise, for
//!   the tool runner to refuse. Sent back in the history, a value that is
//!   not an object is wrapped as `{"invalid_arguments": <value>}`, since the
//!   server only accepts objects there.
//! - **No call id.** The documented tool calls have none. The adapter names
//!   them `call_<position of the turn>_<index>`, unique in a conversation,
//!   and keeps an `id` the server would send. No id is sent back: a tool
//!   result names its tool, as documented, and the results follow the order
//!   of the calls.
//! - **No usage counters.** [`CallUsage::tokens`] is then `None`.
//! - **An error in the middle of the stream** (`{"error": "..."}`), or a
//!   stream that ends before `done`: the turn fails as
//!   [`LlmErrorKind::Unavailable`], and tells whether text was shown.
//!
//! # What it does not do
//!
//! - It does not look for a tool call a model wrote as plain text in its
//!   answer: that answer is a finished turn without a call.
//! - It never reports a refusal: the API has no signal for one.
//! - It does not retry: the server is local, and the caller decides.
//! - It ignores `strict` on a tool definition, and assistant blocks that are
//!   neither text, a tool call nor reasoning text.
//! - It only tells a truncated answer from `done_reason: "length"`, a value
//!   the server's source defines but its documentation pages do not show.
//! - It does not check that the prompt fits the context window. The
//!   Modelfile reference gives `num_ctx` a default of 2048 tokens, less than
//!   a Blue conversation, and the chat documentation does not say what the
//!   server does with a prompt that does not fit: set
//!   [`OllamaOptions::context_tokens`].

use std::time::{Duration, Instant};

use ::claude::{ContentBlock, Message, Role, ToolResultContent, ToolUseBlock, Truncation};
use async_trait::async_trait;
use reqwest::header::CONTENT_TYPE;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::error::{LlmError, LlmErrorKind};
use super::turn::{CallUsage, LiveSink, Step, TextKind, TokenUsage, Turn, TurnRequest};
use super::Llm;

/// Where a local Ollama listens by default.
pub const DEFAULT_OLLAMA_BASE_URL: &str = "http://localhost:11434";

const CHAT_PATH: &str = "/api/chat";

/// Longest excerpt of an error body that is not the documented JSON kept as
/// the error message.
const RAW_MESSAGE_MAX_CHARS: usize = 512;

/// What the adapter sets on every request of a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OllamaOptions {
    /// Size of the context window, in tokens (`options.num_ctx`). `None`
    /// leaves the default of the server or of the model, which the Modelfile
    /// reference gives as 2048 tokens.
    pub context_tokens: Option<u32>,
    /// Upper bound on the tokens of one answer (`options.num_predict`).
    /// `None` leaves the model's default.
    pub max_output_tokens: Option<u32>,
    /// Whether a thinking model returns its reasoning (`think`). `None`
    /// leaves the model's default.
    pub think: Option<bool>,
    /// How long the adapter waits without receiving anything: for the
    /// response to start, which includes loading the model, then between two
    /// reads. Default: [`OllamaOptions::DEFAULT_IDLE_TIMEOUT`].
    pub idle_timeout: Duration,
}

impl OllamaOptions {
    /// Default of [`OllamaOptions::idle_timeout`]: 10 minutes.
    pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(600);
}

impl Default for OllamaOptions {
    fn default() -> Self {
        Self {
            context_tokens: None,
            max_output_tokens: None,
            think: None,
            idle_timeout: Self::DEFAULT_IDLE_TIMEOUT,
        }
    }
}

/// A model served by Ollama behind the [`Llm`] trait.
///
/// See the [module documentation](self) for the translation and its limits.
#[derive(Debug, Clone)]
pub struct OllamaLlm {
    http: reqwest::Client,
    endpoint: Url,
    model: String,
    options: OllamaOptions,
}

impl OllamaLlm {
    /// The model called `model` on the server at `base_url`, with the
    /// default options.
    ///
    /// Fails with [`LlmErrorKind::Config`] when the base URL is not an
    /// `http` or `https` URL or when the model name is blank.
    pub fn new(base_url: &str, model: impl Into<String>) -> Result<Self, LlmError> {
        Self::with_options(base_url, model, OllamaOptions::default())
    }

    /// [`OllamaLlm::new`] with these options.
    pub fn with_options(
        base_url: &str,
        model: impl Into<String>,
        options: OllamaOptions,
    ) -> Result<Self, LlmError> {
        let model = model.into();
        if model.trim().is_empty() {
            return Err(config_error("the Ollama model name is blank"));
        }
        let endpoint = chat_endpoint(base_url)?;
        let http = reqwest::Client::builder()
            .read_timeout(options.idle_timeout)
            .build()
            .map_err(|error| {
                config_error(format!("cannot build the HTTP client: {error}")).with_source(error)
            })?;
        Ok(Self {
            http,
            endpoint,
            model,
            options,
        })
    }

    /// The options.
    #[must_use]
    pub fn options(&self) -> OllamaOptions {
        self.options
    }

    /// The body of the request the adapter sends for a turn.
    #[must_use]
    pub fn chat_request(&self, turn: TurnRequest<'_>) -> Value {
        let body = ChatBody {
            model: &self.model,
            messages: chat_messages(turn.system, turn.messages),
            tools: turn
                .tools
                .iter()
                .map(|tool| WireTool {
                    kind: "function",
                    function: WireFunction {
                        name: &tool.name,
                        description: &tool.description,
                        parameters: &tool.input_schema,
                    },
                })
                .collect(),
            stream: true,
            think: self.options.think,
            options: WireOptions {
                num_ctx: self.options.context_tokens,
                num_predict: self.options.max_output_tokens,
            },
        };
        // Strings, numbers, booleans and JSON values always serialize.
        serde_json::to_value(body).unwrap_or(Value::Null)
    }

    fn usage(&self, tokens: Option<TokenUsage>, started: Instant) -> CallUsage {
        CallUsage {
            model: self.model.clone(),
            tokens,
            duration: started.elapsed(),
        }
    }
}

#[async_trait]
impl Llm for OllamaLlm {
    fn model(&self) -> &str {
        &self.model
    }

    async fn turn(
        &self,
        request: TurnRequest<'_>,
        live: &mut dyn LiveSink,
    ) -> Result<Turn, LlmError> {
        let started = Instant::now();
        let position = request.messages.len();
        let body = serde_json::to_vec(&self.chat_request(request)).map_err(|error| {
            config_error("failed to encode the request body").with_source(error)
        })?;

        let sent = self
            .http
            .post(self.endpoint.clone())
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await;
        let mut response = match sent {
            Ok(response) => response,
            Err(error) => {
                return Err(transport_error(error).with_usage(self.usage(None, started)));
            }
        };

        let status = response.status();
        if !status.is_success() {
            let message = match response.bytes().await {
                Ok(bytes) => error_message(&bytes),
                Err(error) => error.to_string(),
            };
            let kind = if status.as_u16() == 429 || status.is_server_error() {
                LlmErrorKind::Unavailable
            } else {
                LlmErrorKind::Rejected
            };
            return Err(LlmError::new(kind, message)
                .with_status(status.as_u16())
                .with_usage(self.usage(None, started)));
        }

        let mut stream = ChatStream::new(position);
        let failed = |failure: LlmError, stream: &ChatStream| {
            failure
                .with_usage(self.usage(stream.tokens(), started))
                .with_live_text_emitted(stream.emitted)
        };
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(failure) = stream.feed(&chunk, live) {
                        return Err(failed(failure, &stream));
                    }
                    if stream.is_done() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(error) => return Err(failed(transport_error(error), &stream)),
            }
        }
        if let Err(failure) = stream.end(live) {
            return Err(failed(failure, &stream));
        }

        let usage = self.usage(stream.tokens(), started);
        let (step, content) = stream.into_turn();
        Ok(Turn::new(step, content, usage))
    }
}

fn config_error(message: impl Into<String>) -> LlmError {
    LlmError::new(LlmErrorKind::Config, message)
}

/// A request or a body that the network or a timeout interrupted.
fn transport_error(error: reqwest::Error) -> LlmError {
    let what = if error.is_timeout() {
        "no data received from the Ollama server in time"
    } else if error.is_connect() {
        "cannot connect to the Ollama server"
    } else {
        "the connection to the Ollama server failed"
    };
    LlmError::new(LlmErrorKind::Unavailable, what).with_source(error)
}

/// Resolves the chat endpoint under `base_url`.
fn chat_endpoint(base_url: &str) -> Result<Url, LlmError> {
    let mut url = Url::parse(base_url)
        .map_err(|error| config_error(format!("invalid Ollama base URL `{base_url}`: {error}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(config_error(format!(
            "invalid Ollama base URL `{base_url}`: the scheme must be http or https"
        )));
    }
    let path = format!("{}{CHAT_PATH}", url.path().trim_end_matches('/'));
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// The message of an error body: the documented `{"error": "..."}`, or an
/// excerpt of anything else.
fn error_message(bytes: &[u8]) -> String {
    let documented = serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|body| body.get("error").map(error_text));
    documented.unwrap_or_else(|| {
        let raw = String::from_utf8_lossy(bytes);
        let raw = raw.trim();
        if raw.is_empty() {
            "the error response has no body".to_owned()
        } else {
            raw.chars().take(RAW_MESSAGE_MAX_CHARS).collect()
        }
    })
}

/// The `error` property as text; the documentation says it is a string.
fn error_text(error: &Value) -> String {
    error
        .as_str()
        .map_or_else(|| error.to_string(), str::to_owned)
}

// --- Request ---------------------------------------------------------------

#[derive(Debug, Serialize)]
struct ChatBody<'a> {
    model: &'a str,
    messages: Vec<WireMessage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<WireTool<'a>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    think: Option<bool>,
    #[serde(skip_serializing_if = "WireOptions::is_empty")]
    options: WireOptions,
}

#[derive(Debug, Serialize)]
struct WireOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    num_ctx: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_predict: Option<u32>,
}

impl WireOptions {
    fn is_empty(&self) -> bool {
        self.num_ctx.is_none() && self.num_predict.is_none()
    }
}

#[derive(Debug, Serialize)]
struct WireTool<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    function: WireFunction<'a>,
}

#[derive(Debug, Serialize)]
struct WireFunction<'a> {
    name: &'a str,
    description: &'a str,
    parameters: &'a Value,
}

#[derive(Debug, Serialize)]
struct WireMessage {
    role: &'static str,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tool_calls: Vec<WireToolCall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_name: Option<String>,
}

impl WireMessage {
    fn text(role: &'static str, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            thinking: None,
            tool_calls: Vec::new(),
            tool_name: None,
        }
    }
}

#[derive(Debug, Serialize)]
struct WireToolCall {
    #[serde(rename = "type")]
    kind: &'static str,
    function: WireFunctionCall,
}

#[derive(Debug, Serialize)]
struct WireFunctionCall {
    index: usize,
    name: String,
    arguments: Value,
}

/// The conversation as the chat API wants it.
fn chat_messages(system: &str, messages: &[Message]) -> Vec<WireMessage> {
    let mut wire = Vec::with_capacity(messages.len() + 1);
    if !system.is_empty() {
        wire.push(WireMessage::text("system", system));
    }
    // Id and name of the tool calls of the last assistant turn: a tool
    // result names its tool, where the trait quotes the id of its call.
    let mut calls: Vec<(&str, &str)> = Vec::new();
    for message in messages {
        if message.role == Role::Assistant {
            calls.clear();
            let mut assistant = WireMessage::text("assistant", "");
            let mut thinking = String::new();
            for block in &message.content {
                match block {
                    ContentBlock::Text(text) => assistant.content.push_str(&text.text),
                    ContentBlock::ToolUse(call) => {
                        calls.push((&call.id, &call.name));
                        assistant.tool_calls.push(WireToolCall {
                            kind: "function",
                            function: WireFunctionCall {
                                index: assistant.tool_calls.len(),
                                name: call.name.clone(),
                                arguments: arguments_object(&call.input),
                            },
                        });
                    }
                    other => {
                        if let Some(text) = thinking_text(other) {
                            thinking.push_str(text);
                        }
                    }
                }
            }
            assistant.thinking = (!thinking.is_empty()).then_some(thinking);
            wire.push(assistant);
        } else {
            let mut texts: Vec<&str> = Vec::new();
            for block in &message.content {
                match block {
                    ContentBlock::ToolResult(result) => {
                        let text = result_text(result.content.as_ref());
                        let mut tool = WireMessage::text(
                            "tool",
                            if result.is_error {
                                format!("Error: {text}")
                            } else {
                                text
                            },
                        );
                        tool.tool_name = calls
                            .iter()
                            .find(|(id, _)| *id == result.tool_use_id)
                            .map(|(_, name)| (*name).to_owned());
                        wire.push(tool);
                    }
                    ContentBlock::Text(text) => texts.push(&text.text),
                    _ => {}
                }
            }
            if !texts.is_empty() {
                wire.push(WireMessage::text("user", texts.join("\n\n")));
            }
        }
    }
    wire
}

/// The reasoning text of a `thinking` block, which is how the adapter keeps
/// `message.thinking` in the history.
fn thinking_text(block: &ContentBlock) -> Option<&str> {
    let ContentBlock::Other(value) = block else {
        return None;
    };
    if value.get("type").and_then(Value::as_str) != Some("thinking") {
        return None;
    }
    value.get("thinking").and_then(Value::as_str)
}

/// What a tool returned, as the text of a `tool` message.
fn result_text(content: Option<&ToolResultContent>) -> String {
    match content {
        Some(ToolResultContent::Text(text)) => text.clone(),
        Some(ToolResultContent::Blocks(blocks)) => blocks
            .iter()
            .filter_map(ContentBlock::as_text)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The arguments of a tool call as the object the server accepts in the
/// history.
fn arguments_object(input: &Value) -> Value {
    if input.is_object() {
        input.clone()
    } else {
        json!({ "invalid_arguments": input })
    }
}

// --- Response --------------------------------------------------------------

/// One line of a chat response.
#[derive(Debug, Deserialize)]
struct Chunk {
    #[serde(default)]
    message: Option<ChunkMessage>,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    done_reason: Option<String>,
    #[serde(default)]
    prompt_eval_count: Option<u64>,
    #[serde(default)]
    prompt_eval_cached_count: Option<u64>,
    #[serde(default)]
    eval_count: Option<u64>,
    #[serde(default)]
    error: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct ChunkMessage {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<Value>>,
}

/// What the last chunk of a response says.
#[derive(Debug)]
struct Done {
    reason: Option<String>,
    tokens: Option<TokenUsage>,
}

/// From the bytes of a chat response to the turn: the lines, the chunks and
/// what they add up to. It holds no I/O, so the same bytes give the same
/// turn however they are cut.
#[derive(Debug)]
struct ChatStream {
    /// Bytes of a line that is not complete yet.
    line: Vec<u8>,
    thinking: String,
    content: String,
    calls: Vec<ToolUseBlock>,
    done: Option<Done>,
    /// Number of messages of the request: the position of this turn in the
    /// conversation, used to name its tool calls.
    position: usize,
    /// Text was given to the live sink.
    emitted: bool,
}

impl ChatStream {
    fn new(position: usize) -> Self {
        Self {
            line: Vec::new(),
            thinking: String::new(),
            content: String::new(),
            calls: Vec::new(),
            done: None,
            position,
            emitted: false,
        }
    }

    fn is_done(&self) -> bool {
        self.done.is_some()
    }

    fn tokens(&self) -> Option<TokenUsage> {
        self.done.as_ref().and_then(|done| done.tokens)
    }

    /// Reads the next bytes of the body. Nothing is read past the chunk that
    /// says `done`.
    fn feed(&mut self, bytes: &[u8], live: &mut dyn LiveSink) -> Result<(), LlmError> {
        for byte in bytes {
            if self.is_done() {
                break;
            }
            if *byte == b'\n' {
                let line = std::mem::take(&mut self.line);
                self.read_line(&line, live)?;
            } else {
                self.line.push(*byte);
            }
        }
        Ok(())
    }

    /// The body ended: reads a last line that has no line break, and fails
    /// when the response never said `done`.
    fn end(&mut self, live: &mut dyn LiveSink) -> Result<(), LlmError> {
        if !self.is_done() {
            let line = std::mem::take(&mut self.line);
            match self.read_line(&line, live) {
                Ok(()) => {}
                // Half a line is the sign of a body that ended early.
                Err(error) if error.kind() == LlmErrorKind::InvalidResponse => {
                    return Err(incomplete().with_source(error));
                }
                Err(error) => return Err(error),
            }
        }
        if self.is_done() {
            Ok(())
        } else {
            Err(incomplete())
        }
    }

    fn read_line(&mut self, line: &[u8], live: &mut dyn LiveSink) -> Result<(), LlmError> {
        let line = line.trim_ascii();
        if line.is_empty() {
            return Ok(());
        }
        let chunk: Chunk = serde_json::from_slice(line).map_err(|error| {
            LlmError::new(
                LlmErrorKind::InvalidResponse,
                "a line of the Ollama response is not a chat response object",
            )
            .with_source(error)
        })?;
        if let Some(error) = &chunk.error {
            return Err(LlmError::new(
                LlmErrorKind::Unavailable,
                format!("Ollama error in the stream: {}", error_text(error)),
            ));
        }

        if let Some(message) = chunk.message {
            if let Some(thinking) = message.thinking.filter(|text| !text.is_empty()) {
                self.emitted = true;
                live.text(TextKind::Reasoning, &thinking);
                self.thinking.push_str(&thinking);
            }
            if let Some(content) = message.content.filter(|text| !text.is_empty()) {
                self.emitted = true;
                live.text(TextKind::Answer, &content);
                self.content.push_str(&content);
            }
            for call in message.tool_calls.unwrap_or_default() {
                let call = tool_call(&call, self.position, self.calls.len());
                self.calls.push(call);
            }
        }
        if chunk.done {
            self.done = Some(Done {
                reason: chunk.done_reason,
                tokens: tokens(
                    chunk.prompt_eval_count,
                    chunk.prompt_eval_cached_count,
                    chunk.eval_count,
                ),
            });
        }
        Ok(())
    }

    /// What the response asks of the caller, and the content of the
    /// assistant turn: the reasoning, the text and the calls.
    fn into_turn(self) -> (Step, Vec<ContentBlock>) {
        let truncated = self
            .done
            .as_ref()
            .and_then(|done| done.reason.as_deref())
            .is_some_and(|reason| reason == "length");
        let step = if truncated {
            Step::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: !self.calls.is_empty(),
            }
        } else if self.calls.is_empty() {
            Step::Finished {
                text: self.content.clone(),
            }
        } else {
            Step::RunTools(self.calls.clone())
        };

        let mut content = Vec::new();
        if !self.thinking.is_empty() {
            content.push(ContentBlock::Other(
                json!({"type": "thinking", "thinking": self.thinking}),
            ));
        }
        if !self.content.is_empty() {
            content.push(ContentBlock::text(self.content));
        }
        content.extend(self.calls.into_iter().map(ContentBlock::ToolUse));
        (step, content)
    }
}

fn incomplete() -> LlmError {
    LlmError::new(
        LlmErrorKind::Unavailable,
        "the Ollama response ended before its last chunk (`done`)",
    )
}

/// The counters of the last chunk as non-overlapping counts, `None` when the
/// server sent neither a prompt count nor an output count.
///
/// The documentation gives `prompt_eval_count` as the tokens of the prompt
/// and `prompt_eval_cached_count` as those read from the cache, in an
/// example where the second is smaller than the first: the cached tokens are
/// read here as a part of the prompt count.
fn tokens(prompt: Option<u64>, cached: Option<u64>, output: Option<u64>) -> Option<TokenUsage> {
    if prompt.is_none() && output.is_none() {
        return None;
    }
    let cached = cached.unwrap_or(0);
    Some(TokenUsage {
        input_tokens: prompt.unwrap_or(0).saturating_sub(cached),
        output_tokens: output.unwrap_or(0),
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: cached,
    })
}

/// A tool call of a response, whatever the model made of it.
fn tool_call(call: &Value, position: usize, index: usize) -> ToolUseBlock {
    let function = call.get("function");
    let name = function
        .and_then(|function| function.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let input = match function.and_then(|function| function.get("arguments")) {
        None | Some(Value::Null) => json!({}),
        Some(Value::String(text)) => {
            serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.clone()))
        }
        Some(arguments) => arguments.clone(),
    };
    let id = call
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map_or_else(|| format!("call_{position}_{index}"), str::to_owned);
    ToolUseBlock::new(id, name, input)
}

#[cfg(test)]
mod tests {
    use ::claude::{ToolDefinition, ToolResultBlock};

    use super::*;
    use crate::llm::LiveText;

    const TOOL_CALL: &str =
        include_str!("../../tests/fixtures/ollama/chat_stream_tool_call.ndjson");
    const THINKING_TEXT: &str =
        include_str!("../../tests/fixtures/ollama/chat_stream_thinking_text.ndjson");
    const PARALLEL: &str =
        include_str!("../../tests/fixtures/ollama/chat_stream_parallel_tool_calls.ndjson");
    const MALFORMED: &str =
        include_str!("../../tests/fixtures/ollama/chat_stream_malformed_tool_calls.ndjson");
    const LENGTH: &str = include_str!("../../tests/fixtures/ollama/chat_stream_length.ndjson");
    const ERROR_MIDWAY: &str =
        include_str!("../../tests/fixtures/ollama/chat_stream_error_midway.ndjson");
    const NOT_STREAMED: &str = include_str!("../../tests/fixtures/ollama/chat_not_streamed.json");

    /// A response read to its end: the step, the content of the assistant
    /// turn and the token counts.
    type Answer = (Step, Vec<ContentBlock>, Option<TokenUsage>);
    /// A response that failed: the kind of error, and whether text was
    /// given live before it.
    type Failure = (LlmErrorKind, bool);

    /// Everything a caller can observe of a response.
    #[derive(Debug, PartialEq)]
    struct Outcome {
        live: Vec<LiveText>,
        result: Result<Answer, Failure>,
    }

    /// Reads `body` cut into pieces of `size` bytes.
    fn read(body: &str, size: usize) -> Outcome {
        let mut live: Vec<LiveText> = Vec::new();
        let mut stream = ChatStream::new(1);
        let mut failure = None;
        for piece in body.as_bytes().chunks(size) {
            if let Err(error) = stream.feed(piece, &mut live) {
                failure = Some(error);
                break;
            }
        }
        if failure.is_none() {
            failure = stream.end(&mut live).err();
        }
        let result = match failure {
            Some(error) => Err((error.kind(), stream.emitted)),
            None => {
                let tokens = stream.tokens();
                let (step, content) = stream.into_turn();
                Ok((step, content, tokens))
            }
        };
        Outcome { live, result }
    }

    fn joined(live: &[LiveText], kind: TextKind) -> String {
        live.iter()
            .filter(|piece| piece.kind == kind)
            .map(|piece| piece.text.as_str())
            .collect()
    }

    #[test]
    fn a_tool_call_comes_whole_with_a_generated_id_and_the_usage() {
        let outcome = read(TOOL_CALL, usize::MAX);
        let (step, content, tokens) = outcome.result.unwrap();

        let call = ToolUseBlock::new("call_1_0", "get_weather", json!({"city": "Tokyo"}));
        assert_eq!(step, Step::RunTools(vec![call.clone()]));
        assert_eq!(content, [ContentBlock::from(call)]);
        assert_eq!(
            tokens,
            Some(TokenUsage {
                input_tokens: 169,
                output_tokens: 15,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 0,
            })
        );
        assert!(outcome.live.is_empty());
    }

    #[test]
    fn reasoning_and_answer_are_given_live_and_kept_for_the_history() {
        let outcome = read(THINKING_TEXT, usize::MAX);
        let reasoning = joined(&outcome.live, TextKind::Reasoning);
        let answer = joined(&outcome.live, TextKind::Answer);
        let (step, content, tokens) = outcome.result.unwrap();

        assert_eq!(reasoning, "The user asks for 17 times 23. That is 391.");
        assert_eq!(answer, "17 × 23 = 391.");
        assert_eq!(
            step,
            Step::Finished {
                text: answer.clone()
            }
        );
        assert_eq!(
            content,
            [
                ContentBlock::Other(json!({"type": "thinking", "thinking": reasoning})),
                ContentBlock::text(answer),
            ]
        );
        // 8 of the 26 prompt tokens were read from the cache.
        assert_eq!(
            tokens,
            Some(TokenUsage {
                input_tokens: 18,
                output_tokens: 31,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 8,
            })
        );
    }

    #[test]
    fn calls_spread_over_several_chunks_are_gathered_in_order() {
        let (step, content, _) = read(PARALLEL, usize::MAX).result.unwrap();

        let Step::RunTools(calls) = step else {
            panic!("expected tool calls, got {step:?}");
        };
        let seen: Vec<_> = calls
            .iter()
            .map(|call| (call.id.as_str(), call.name.as_str(), &call.input))
            .collect();
        assert_eq!(
            seen,
            [
                ("call_1_0", "get_temperature", &json!({"city": "New York"})),
                ("call_1_1", "get_conditions", &json!({"city": "New York"})),
                ("call_1_2", "get_temperature", &json!({"city": "London"})),
            ]
        );
        // The reasoning comes first in the turn, then the calls.
        assert_eq!(content.len(), 4);
        assert_eq!(content[0].block_type(), Some("thinking"));
    }

    #[test]
    fn what_a_model_gets_wrong_in_a_call_is_returned_for_the_tool_runner_to_refuse() {
        let (step, _, tokens) = read(MALFORMED, usize::MAX).result.unwrap();

        let Step::RunTools(calls) = step else {
            panic!("expected tool calls, got {step:?}");
        };
        let seen: Vec<_> = calls
            .iter()
            .map(|call| (call.id.as_str(), call.name.as_str(), &call.input))
            .collect();
        assert_eq!(
            seen,
            [
                // A tool that does not exist.
                ("call_1_0", "restart_everything", &json!({})),
                // Arguments sent as a JSON string: read as JSON.
                ("call_1_1", "logs", &json!({"service": "tasks"})),
                // Arguments cut in the middle: kept as the text received.
                ("call_1_2", "logs", &json!("{\"service\": \"noti")),
                // Arguments of the wrong shape, and an id the server sent.
                ("call_x9", "scale", &json!({"replicas": "three"})),
                // No arguments and no name at all.
                ("call_1_4", "", &json!({})),
            ]
        );
        // The last chunk has no counters.
        assert_eq!(tokens, None);
    }

    #[test]
    fn an_answer_cut_by_the_output_limit_is_truncated() {
        let (step, _, tokens) = read(LENGTH, usize::MAX).result.unwrap();

        assert_eq!(
            step,
            Step::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: false
            }
        );
        assert_eq!(tokens.map(|tokens| tokens.output_tokens), Some(64));
    }

    #[test]
    fn an_error_in_the_stream_fails_the_turn_after_the_text_it_followed() {
        let outcome = read(ERROR_MIDWAY, usize::MAX);

        assert_eq!(joined(&outcome.live, TextKind::Answer), "The notifier");
        assert_eq!(outcome.result, Err((LlmErrorKind::Unavailable, true)));
    }

    #[test]
    fn a_body_that_is_one_object_without_a_line_break_is_read_too() {
        let (step, _, tokens) = read(NOT_STREAMED.trim_end(), usize::MAX).result.unwrap();

        assert_eq!(
            step,
            Step::Finished {
                text: "Hello! How are you today?".to_owned()
            }
        );
        assert_eq!(tokens.map(|tokens| tokens.total()), Some(26 + 298));
    }

    #[test]
    fn the_same_bytes_give_the_same_turn_however_they_are_cut() {
        for (name, body) in [
            ("tool call", TOOL_CALL),
            ("thinking and text", THINKING_TEXT),
            ("parallel tool calls", PARALLEL),
            ("malformed tool calls", MALFORMED),
            ("length", LENGTH),
            ("error midway", ERROR_MIDWAY),
        ] {
            let whole = read(body, usize::MAX);
            for size in [1, 2, 3, 7, 64] {
                assert_eq!(read(body, size), whole, "{name}, pieces of {size} byte(s)");
            }
            let crlf = body.replace('\n', "\r\n");
            assert_eq!(read(&crlf, 5), whole, "{name}, CRLF");
        }
    }

    #[test]
    fn a_body_that_ends_early_is_unavailable_wherever_it_is_cut() {
        let last_line = THINKING_TEXT.trim_end().rfind('\n').unwrap() + 1;
        for cut in [0, 10, last_line, last_line + 20] {
            let outcome = read(&THINKING_TEXT[..cut], usize::MAX);
            let Err((kind, _)) = outcome.result else {
                panic!("cut at {cut}: expected a failure");
            };
            assert_eq!(kind, LlmErrorKind::Unavailable, "cut at {cut}");
        }
    }

    #[test]
    fn a_line_that_is_not_a_chat_response_is_an_invalid_response() {
        let outcome = read("<html>502 Bad Gateway</html>\n", usize::MAX);
        assert_eq!(outcome.result, Err((LlmErrorKind::InvalidResponse, false)));

        let outcome = read("{\"done\": \"yes\"}\n", usize::MAX);
        assert_eq!(outcome.result, Err((LlmErrorKind::InvalidResponse, false)));
    }

    #[test]
    fn nothing_is_read_after_the_last_chunk() {
        let body = format!("{TOOL_CALL}this is not JSON\n");
        assert_eq!(read(&body, 4), read(TOOL_CALL, 4));
    }

    #[test]
    fn counters_are_split_without_overlap_and_absent_when_none_came() {
        assert_eq!(tokens(None, None, None), None);
        assert_eq!(tokens(None, Some(4), None), None);
        assert_eq!(
            tokens(Some(11), Some(8), Some(18)),
            Some(TokenUsage {
                input_tokens: 3,
                output_tokens: 18,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 8,
            })
        );
        // A cached count above the prompt count never underflows.
        assert_eq!(
            tokens(Some(5), Some(9), None).map(|tokens| tokens.input_tokens),
            Some(0)
        );
        assert_eq!(
            tokens(None, None, Some(7)),
            Some(TokenUsage {
                output_tokens: 7,
                ..TokenUsage::default()
            })
        );
    }

    #[test]
    fn a_history_is_translated_message_by_message() {
        let first = ToolUseBlock::new("call_1_0", "get_temperature", json!({"city": "New York"}));
        let second = ToolUseBlock::new("call_1_1", "get_conditions", json!("not an object"));
        let messages = [
            Message::user("What is the weather in New York?"),
            Message::new(
                Role::Assistant,
                vec![
                    ContentBlock::Other(json!({"type": "thinking", "thinking": "Two tools."})),
                    ContentBlock::Other(json!({"type": "hologram", "data": 1})),
                    ContentBlock::text("Let me look."),
                    first.clone().into(),
                    second.clone().into(),
                ],
            ),
            Message::new(
                Role::User,
                vec![
                    first.result("22°C").into(),
                    second.error("arguments must be an object").into(),
                ],
            ),
            Message::new(Role::Assistant, vec![ContentBlock::text("22°C.")]),
            Message::new(
                Role::User,
                vec![ContentBlock::text("And"), ContentBlock::text("London?")],
            ),
        ];

        let wire = serde_json::to_value(chat_messages("Be brief.", &messages)).unwrap();

        assert_eq!(
            wire,
            json!([
                {"role": "system", "content": "Be brief."},
                {"role": "user", "content": "What is the weather in New York?"},
                {
                    "role": "assistant",
                    "content": "Let me look.",
                    "thinking": "Two tools.",
                    "tool_calls": [
                        {
                            "type": "function",
                            "function": {
                                "index": 0,
                                "name": "get_temperature",
                                "arguments": {"city": "New York"}
                            }
                        },
                        {
                            "type": "function",
                            "function": {
                                "index": 1,
                                "name": "get_conditions",
                                "arguments": {"invalid_arguments": "not an object"}
                            }
                        }
                    ]
                },
                {"role": "tool", "content": "22°C", "tool_name": "get_temperature"},
                {
                    "role": "tool",
                    "content": "Error: arguments must be an object",
                    "tool_name": "get_conditions"
                },
                {"role": "assistant", "content": "22°C."},
                {"role": "user", "content": "And\n\nLondon?"}
            ])
        );
    }

    #[test]
    fn a_result_without_text_or_for_an_unknown_call_is_still_a_tool_message() {
        let mut empty = ToolResultBlock::success("call_9", "");
        empty.content = None;
        let mut blocks = ToolResultBlock::success("call_9", "");
        blocks.content = Some(ToolResultContent::Blocks(vec![
            ContentBlock::text("line 1"),
            ContentBlock::text("line 2"),
        ]));
        let messages = [Message::new(Role::User, vec![empty.into(), blocks.into()])];

        let wire = serde_json::to_value(chat_messages("", &messages)).unwrap();

        assert_eq!(
            wire,
            json!([
                {"role": "tool", "content": ""},
                {"role": "tool", "content": "line 1\nline 2"}
            ])
        );
    }

    #[test]
    fn the_request_carries_the_model_the_tools_and_only_the_options_that_are_set() {
        let tools = [ToolDefinition::new(
            "get_weather",
            "Get the weather in a given city",
            json!({
                "type": "object",
                "properties": {"city": {"type": "string"}},
                "required": ["city"]
            }),
        )
        .strict(true)];
        let messages = [Message::user("what is the weather in tokyo?")];
        let request = TurnRequest {
            system: "",
            tools: &tools,
            messages: &messages,
        };

        let plain = OllamaLlm::new(DEFAULT_OLLAMA_BASE_URL, "llama3.2").unwrap();
        assert_eq!(plain.model(), "llama3.2");
        assert_eq!(
            plain.chat_request(request),
            json!({
                "model": "llama3.2",
                "messages": [{"role": "user", "content": "what is the weather in tokyo?"}],
                "tools": [{
                    "type": "function",
                    "function": {
                        "name": "get_weather",
                        "description": "Get the weather in a given city",
                        "parameters": {
                            "type": "object",
                            "properties": {"city": {"type": "string"}},
                            "required": ["city"]
                        }
                    }
                }],
                "stream": true
            })
        );

        let options = OllamaOptions {
            context_tokens: Some(16_384),
            max_output_tokens: Some(2048),
            think: Some(true),
            ..OllamaOptions::default()
        };
        let tuned = OllamaLlm::with_options(DEFAULT_OLLAMA_BASE_URL, "qwen3", options).unwrap();
        assert_eq!(tuned.options(), options);
        let body = tuned.chat_request(TurnRequest {
            system: "",
            tools: &[],
            messages: &messages,
        });
        assert_eq!(body["think"], json!(true));
        assert_eq!(
            body["options"],
            json!({"num_ctx": 16_384, "num_predict": 2048})
        );
        assert!(!body.as_object().unwrap().contains_key("tools"));
    }

    #[test]
    fn the_endpoint_is_resolved_under_the_base_url() {
        for (base, endpoint) in [
            ("http://localhost:11434", "http://localhost:11434/api/chat"),
            ("http://localhost:11434/", "http://localhost:11434/api/chat"),
            (
                "https://ollama.example/proxy/?x=1#y",
                "https://ollama.example/proxy/api/chat",
            ),
        ] {
            assert_eq!(chat_endpoint(base).unwrap().as_str(), endpoint);
        }
    }

    #[test]
    fn a_bad_base_url_or_a_blank_model_is_a_configuration_error() {
        for base in ["", "localhost:11434", "ftp://localhost"] {
            let error = OllamaLlm::new(base, "llama3.2").unwrap_err();
            assert_eq!(error.kind(), LlmErrorKind::Config, "{base}");
            assert_eq!(error.usage(), None);
        }
        let error = OllamaLlm::new(DEFAULT_OLLAMA_BASE_URL, "  ").unwrap_err();
        assert_eq!(error.kind(), LlmErrorKind::Config);
    }

    #[test]
    fn an_error_body_gives_its_message_whatever_its_shape() {
        assert_eq!(
            error_message(br#"{"error": "model 'nope' not found"}"#),
            "model 'nope' not found"
        );
        assert_eq!(error_message(br#"{"error": {"code": 7}}"#), r#"{"code":7}"#);
        assert_eq!(error_message(b"  Bad Gateway \n"), "Bad Gateway");
        assert_eq!(error_message(b""), "the error response has no body");
        assert_eq!(
            error_message("é".repeat(600).as_bytes()).chars().count(),
            512
        );
    }
}
