//! Typed request and response bodies of `POST /v1/messages`.
//!
//! The types cover what the agents send and read today. Structs and enums are
//! `#[non_exhaustive]` so that later fields and variants are additions, and
//! anything the API returns that this crate does not model yet is kept or
//! ignored instead of failing the decode.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::tools::{ToolChoice, ToolDefinition, ToolResultBlock, ToolUseBlock};

/// Body of a `POST /v1/messages` request.
///
/// `temperature`, `top_p` and `top_k` are absent on purpose: API version
/// `2026-10-21` rejects them with a 400 on every model.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct MessagesRequest {
    /// Model id, for example `claude-opus-5-5`.
    pub model: String,
    /// Upper bound on the tokens generated for this response.
    pub max_tokens: u32,
    /// System prompt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<SystemPrompt>,
    /// Conversation so far, oldest turn first.
    pub messages: Vec<Message>,
    /// Custom strings that stop the generation when the model produces them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stop_sequences: Vec<String>,
    /// How the model thinks and what of its thinking is returned. Left out
    /// of the request when `None`: the model then follows its defaults, which
    /// on current models means that thinking blocks come back empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<ThinkingConfig>,
    /// Tools the model may call. Keep the same tools, in the same order, on
    /// every request of a conversation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolDefinition>,
    /// How the model may use the tools; the API default is
    /// [`ToolChoice::auto`] when the request has tools.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_choice: Option<ToolChoice>,
    /// Settings of the output, the effort among them. Left out of the
    /// request when `None`: the model then works at its default effort.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_config: Option<OutputConfig>,
    /// Automatic prompt caching: the API puts a cache breakpoint on the last
    /// block of the request that can hold one, so the breakpoint follows the
    /// conversation as it grows. Left out of the request when `None`. See
    /// [`CacheControl`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<CacheControl>,
}

impl MessagesRequest {
    /// A request with the three required fields and nothing else.
    pub fn new(model: impl Into<String>, max_tokens: u32, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            max_tokens,
            system: None,
            messages,
            stop_sequences: Vec::new(),
            thinking: None,
            tools: Vec::new(),
            tool_choice: None,
            output_config: None,
            cache_control: None,
        }
    }

    /// Sets the system prompt.
    #[must_use]
    pub fn system(mut self, system: impl Into<SystemPrompt>) -> Self {
        self.system = Some(system.into());
        self
    }

    /// Sets the stop sequences.
    #[must_use]
    pub fn stop_sequences<I, S>(mut self, stop_sequences: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.stop_sequences = stop_sequences.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the thinking configuration.
    #[must_use]
    pub fn thinking(mut self, thinking: ThinkingConfig) -> Self {
        self.thinking = Some(thinking);
        self
    }

    /// Sets the tools the model may call.
    #[must_use]
    pub fn tools<I>(mut self, tools: I) -> Self
    where
        I: IntoIterator<Item = ToolDefinition>,
    {
        self.tools = tools.into_iter().collect();
        self
    }

    /// Sets how the model may use the tools.
    #[must_use]
    pub fn tool_choice(mut self, tool_choice: ToolChoice) -> Self {
        self.tool_choice = Some(tool_choice);
        self
    }

    /// Sets how much the model works on the response; see [`Effort`].
    #[must_use]
    pub fn effort(mut self, effort: Effort) -> Self {
        self.output_config = Some(OutputConfig {
            effort: Some(effort),
        });
        self
    }

    /// Turns on automatic prompt caching: a breakpoint on the last block of
    /// the request that can hold one. See [`CacheControl`].
    #[must_use]
    pub fn cache_control(mut self, cache_control: CacheControl) -> Self {
        self.cache_control = Some(cache_control);
        self
    }

    /// Values of the `anthropic-beta` header that the request needs.
    pub(crate) fn beta_features(&self) -> Vec<&'static str> {
        let mut features = Vec::new();
        let display = self.thinking.and_then(|thinking| thinking.display);
        if display == Some(ThinkingDisplay::Updates) {
            features.push(THINKING_DISPLAY_UPDATES_BETA);
        }
        features
    }
}

/// The `output_config` field of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[non_exhaustive]
pub struct OutputConfig {
    /// How much the model works on the response. Left out when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
}

/// How much the model works on a response (`output_config.effort`): how
/// deeply it thinks and how many tokens it spends overall.
///
/// It is the setting that replaces the sampling parameters, which the API no
/// longer accepts. The default depends on the model (`medium` on
/// `claude-opus-5-5` and `claude-haiku-5-5`, `high` on `claude-sonnet-5-5`
/// and `claude-fable-5-2`), so a caller that compares models sets it. Keep
/// the same value on every request of a conversation: changing it
/// invalidates the prompt cache of the messages.
///
/// ```
/// use claude::{Effort, Message, MessagesRequest};
///
/// let request = MessagesRequest::new("claude-opus-5-5", 1024, vec![Message::user("Hi")])
///     .effort(Effort::Low);
/// assert_eq!(
///     serde_json::to_value(&request).unwrap()["output_config"],
///     serde_json::json!({"effort": "low"})
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Effort {
    /// The least work: short answers, few and grouped tool calls.
    Low,
    /// Between `low` and `high`.
    Medium,
    /// Thorough work.
    High,
    /// Between `high` and `max`.
    Xhigh,
    /// The most work, whatever it costs in tokens and time.
    Max,
}

/// Beta that [`ThinkingDisplay::Updates`] needs; the client sends it in the
/// `anthropic-beta` header of the requests that use that display.
pub const THINKING_DISPLAY_UPDATES_BETA: &str = "thinking-display-updates-2026-08-18";

/// The `thinking` field of a request: adaptive thinking, where the model
/// decides when and how much to think, with what is returned of it.
///
/// ```
/// use claude::{ThinkingConfig, ThinkingDisplay};
///
/// let thinking = ThinkingConfig::adaptive().display(ThinkingDisplay::Summarized);
/// assert_eq!(
///     serde_json::to_string(&thinking).unwrap(),
///     r#"{"type":"adaptive","display":"summarized"}"#
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct ThinkingConfig {
    #[serde(rename = "type")]
    mode: &'static str,
    /// What the `thinking` blocks of the response hold. Left out of the
    /// request when `None`: the default of current models is
    /// [`ThinkingDisplay::Omitted`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<ThinkingDisplay>,
}

impl ThinkingConfig {
    /// Adaptive thinking, with the model's default display.
    pub fn adaptive() -> Self {
        Self {
            mode: "adaptive",
            display: None,
        }
    }

    /// Sets what the `thinking` blocks of the response hold.
    #[must_use]
    pub fn display(mut self, display: ThinkingDisplay) -> Self {
        self.display = Some(display);
        self
    }
}

/// What the `thinking` blocks of a response hold (`thinking.display`).
///
/// The setting changes what is returned, not what the model does or what is
/// billed: thinking is produced and counted in `output_tokens` the same way
/// under every value, the `signature` of a block is the same too, and the
/// raw reasoning is never returned. Whatever the display, send `thinking`
/// blocks back unchanged in the assistant turn.
///
/// It decides what a spectator can read while a model works. On current
/// models, what the model writes between two tool calls (what it found, what
/// it does next) is no longer a `text` block when it is longer than a
/// sentence or two: it is a progress update, returned as a `thinking` block,
/// and empty unless the request asks to display it. With streaming, the text
/// of the displayed blocks arrives as
/// [`StreamUpdate::Thinking`](crate::StreamUpdate::Thinking).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ThinkingDisplay {
    /// Every `thinking` block comes back with an empty text: a client that
    /// shows thinking has nothing to show. The default of current models.
    Omitted,
    /// `thinking` blocks hold a readable summary: the summary of the model's
    /// reasoning, and its progress updates, which cannot be told apart from
    /// the reasoning.
    Summarized,
    /// Reasoning stays empty and progress updates come back as text, so any
    /// `thinking` block with text is a progress update. A beta: the client
    /// adds [`THINKING_DISPLAY_UPDATES_BETA`] to the request. Only some
    /// models write progress updates; the API reference lists them.
    Updates,
}

/// A prompt cache breakpoint: the `cache_control` of a block, of a tool
/// definition or of the whole request.
///
/// The API renders a request in the order `tools`, `system`, `messages`. A
/// breakpoint writes everything up to and including the block that carries
/// it to the prompt cache; a later request that starts with exactly the same
/// prefix reads it from there. On the current models a cache write costs
/// 1.25 times the input price and a read 0.025 to 0.1 times, and both are
/// reported apart from the input tokens ([`Usage::cache_creation_input_tokens`],
/// [`Usage::cache_read_input_tokens`]).
///
/// What it takes for a read:
///
/// - **The same bytes.** Any change before the breakpoint (a tool, the
///   system prompt, an earlier turn) misses the entry. Another model misses
///   every entry; another thinking configuration, effort or tool choice
///   misses at least those of the conversation. Keep everything that varies
///   after the last breakpoint.
/// - **A long enough prefix.** Below a minimum that depends on the model
///   (512 tokens on the current ones) nothing is cached, and nothing says so
///   but the two counts staying at zero.
/// - **Five minutes.** An entry lives five minutes from the start of the
///   last request that wrote or read it; each read restarts the clock at no
///   cost.
///
/// A request holds at most four breakpoints, the automatic one of
/// [`MessagesRequest::cache_control`] included. Thinking blocks and empty
/// text blocks cannot hold one.
///
/// Only the five-minute duration, the default of the API, is modelled. The
/// one-hour duration (`"ttl": "1h"`) writes at twice the input price, and a
/// [`Usage`] of this crate does not tell its writes apart from the
/// five-minute ones: priced at the five-minute rate, they would cost 1.6
/// times more than estimated.
///
/// ```
/// use claude::{CacheControl, Message, MessagesRequest, TextBlock};
///
/// let request = MessagesRequest::new("claude-opus-5-5", 1024, vec![Message::user("Hi")])
///     .system(vec![TextBlock::new("You are on call.").cache_control(CacheControl::ephemeral())])
///     .cache_control(CacheControl::ephemeral());
/// let body = serde_json::to_value(&request).unwrap();
/// assert_eq!(body["system"][0]["cache_control"], serde_json::json!({"type": "ephemeral"}));
/// assert_eq!(body["cache_control"], serde_json::json!({"type": "ephemeral"}));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename = "ephemeral")]
#[non_exhaustive]
pub struct CacheControl {}

impl CacheControl {
    /// A breakpoint with the five-minute duration: `{"type": "ephemeral"}`.
    pub const fn ephemeral() -> Self {
        Self {}
    }
}

/// System prompt: a plain string, or text blocks.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum SystemPrompt {
    /// Sent as a JSON string.
    Text(String),
    /// Sent as an array of text blocks.
    Blocks(Vec<TextBlock>),
}

impl From<&str> for SystemPrompt {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for SystemPrompt {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<Vec<TextBlock>> for SystemPrompt {
    fn from(blocks: Vec<TextBlock>) -> Self {
        Self::Blocks(blocks)
    }
}

/// Author of a conversation turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Role {
    /// The caller.
    User,
    /// The model.
    Assistant,
}

/// One turn of the conversation sent in a request.
///
/// The content is always sent as an array of blocks, which the API accepts
/// wherever it accepts a plain string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Message {
    /// Who wrote the turn.
    pub role: Role,
    /// Content blocks of the turn.
    pub content: Vec<ContentBlock>,
}

impl Message {
    /// A turn with the given blocks. Passing the `content` of a response back
    /// as an assistant turn keeps every block as it was received.
    pub fn new(role: Role, content: Vec<ContentBlock>) -> Self {
        Self { role, content }
    }

    /// A user turn holding one text block.
    pub fn user(text: impl Into<String>) -> Self {
        Self::new(Role::User, vec![ContentBlock::text(text)])
    }

    /// An assistant turn holding one text block.
    pub fn assistant(text: impl Into<String>) -> Self {
        Self::new(Role::Assistant, vec![ContentBlock::text(text)])
    }
}

/// A `text` content block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename = "text")]
#[non_exhaustive]
pub struct TextBlock {
    /// The text.
    pub text: String,
    /// A prompt cache breakpoint on this block; see [`CacheControl`]. Left
    /// out of the request when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<CacheControl>,
}

impl TextBlock {
    /// A text block.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            cache_control: None,
        }
    }

    /// Puts a prompt cache breakpoint on the block.
    #[must_use]
    pub fn cache_control(mut self, cache_control: CacheControl) -> Self {
        self.cache_control = Some(cache_control);
        self
    }
}

/// One block of message content, in a request or in a response.
///
/// A block whose `type` this crate does not model (`thinking` included) is
/// kept verbatim in [`ContentBlock::Other`]: decoding never fails on a block
/// type added by the API, and such a block is serialized back exactly as it
/// was received. The modelled blocks keep the fields they do not model too,
/// so the content of a response can always be sent back without loss.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ContentBlock {
    /// A `text` block.
    Text(TextBlock),
    /// A `tool_use` block: the model asks for a tool to be run.
    ToolUse(ToolUseBlock),
    /// A `tool_result` block: the outcome of a tool call, in a user turn.
    ToolResult(ToolResultBlock),
    /// Any other block, as the raw JSON object.
    Other(Value),
}

impl ContentBlock {
    /// A text block.
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(TextBlock::new(text))
    }

    /// The text of a `text` block, `None` for any other block.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(block) => Some(&block.text),
            _ => None,
        }
    }

    /// The tool call of a `tool_use` block, `None` for any other block.
    pub fn as_tool_use(&self) -> Option<&ToolUseBlock> {
        match self {
            Self::ToolUse(block) => Some(block),
            _ => None,
        }
    }

    /// The value of the block's `type` field, `None` if a block kept in
    /// [`ContentBlock::Other`] has no string `type`.
    pub fn block_type(&self) -> Option<&str> {
        match self {
            Self::Text(_) => Some("text"),
            Self::ToolUse(_) => Some("tool_use"),
            Self::ToolResult(_) => Some("tool_result"),
            Self::Other(value) => value.get("type").and_then(Value::as_str),
        }
    }
}

impl From<ToolUseBlock> for ContentBlock {
    fn from(block: ToolUseBlock) -> Self {
        Self::ToolUse(block)
    }
}

impl From<ToolResultBlock> for ContentBlock {
    fn from(block: ToolResultBlock) -> Self {
        Self::ToolResult(block)
    }
}

impl Serialize for ContentBlock {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Text(block) => block.serialize(serializer),
            Self::ToolUse(block) => block.serialize(serializer),
            Self::ToolResult(block) => block.serialize(serializer),
            Self::Other(value) => value.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for ContentBlock {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        match value.get("type").and_then(Value::as_str) {
            Some("text") => TextBlock::deserialize(value)
                .map(Self::Text)
                .map_err(D::Error::custom),
            Some("tool_use") => ToolUseBlock::deserialize(value)
                .map(Self::ToolUse)
                .map_err(D::Error::custom),
            Some("tool_result") => ToolResultBlock::deserialize(value)
                .map(Self::ToolResult)
                .map_err(D::Error::custom),
            _ => Ok(Self::Other(value)),
        }
    }
}

/// Why the model stopped generating.
///
/// A value this crate does not know is kept in [`StopReason::Unknown`], so a
/// stop reason added by the API never fails the decode.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum StopReason {
    /// The model reached a natural stopping point.
    EndTurn,
    /// `max_tokens` or the model's own output limit was reached.
    MaxTokens,
    /// One of the request's `stop_sequences` was generated.
    StopSequence,
    /// The model invoked one or more tools.
    ToolUse,
    /// A long-running turn was paused and can be continued by sending the
    /// response back as it is.
    PauseTurn,
    /// The request was declined for policy reasons.
    Refusal,
    /// The model's context window was exceeded.
    ModelContextWindowExceeded,
    /// A stop reason this crate does not know yet.
    Unknown(String),
}

impl StopReason {
    /// The value as the API spells it.
    pub fn as_str(&self) -> &str {
        match self {
            Self::EndTurn => "end_turn",
            Self::MaxTokens => "max_tokens",
            Self::StopSequence => "stop_sequence",
            Self::ToolUse => "tool_use",
            Self::PauseTurn => "pause_turn",
            Self::Refusal => "refusal",
            Self::ModelContextWindowExceeded => "model_context_window_exceeded",
            Self::Unknown(other) => other,
        }
    }
}

impl From<String> for StopReason {
    fn from(value: String) -> Self {
        match value.as_str() {
            "end_turn" => Self::EndTurn,
            "max_tokens" => Self::MaxTokens,
            "stop_sequence" => Self::StopSequence,
            "tool_use" => Self::ToolUse,
            "pause_turn" => Self::PauseTurn,
            "refusal" => Self::Refusal,
            "model_context_window_exceeded" => Self::ModelContextWindowExceeded,
            _ => Self::Unknown(value),
        }
    }
}

impl From<StopReason> for String {
    fn from(value: StopReason) -> Self {
        match value {
            StopReason::Unknown(other) => other,
            known => known.as_str().to_owned(),
        }
    }
}

/// Token counts of one response.
///
/// `input_tokens` only counts what was neither written to nor read from the
/// prompt cache: the total input of a request is the sum of `input_tokens`,
/// `cache_creation_input_tokens` and `cache_read_input_tokens`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[non_exhaustive]
pub struct Usage {
    /// Input tokens that were neither written to nor read from the cache.
    pub input_tokens: u64,
    /// Output tokens, thinking included.
    pub output_tokens: u64,
    /// Input tokens written to the prompt cache; `0` when the API sends
    /// `null` or leaves the field out.
    #[serde(default, deserialize_with = "null_as_zero")]
    pub cache_creation_input_tokens: u64,
    /// Input tokens read from the prompt cache; `0` when the API sends `null`
    /// or leaves the field out.
    #[serde(default, deserialize_with = "null_as_zero")]
    pub cache_read_input_tokens: u64,
}

fn null_as_zero<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    Ok(Option::<u64>::deserialize(deserializer)?.unwrap_or(0))
}

/// Details the API gives about a refusal (`stop_details`).
///
/// They are informational: branch on [`StopReason::Refusal`], never on these
/// fields, which can all be absent on a refusal.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[non_exhaustive]
pub struct StopDetails {
    /// Policy category behind the refusal, for example `cyber`, `bio`,
    /// `frontier_llm`, `reasoning_extraction` or `general_harms`. The set is
    /// open, and `None` when the refusal maps to no named category.
    #[serde(default)]
    pub category: Option<String>,
    /// Human-readable explanation. Its wording is not stable.
    #[serde(default)]
    pub explanation: Option<String>,
}

/// Decodes `stop_details`, and gives up on it instead of failing the whole
/// response when it does not have the documented shape.
fn lenient_stop_details<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<StopDetails>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| StopDetails::deserialize(value).ok()))
}

/// Body of a successful `POST /v1/messages` response.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct MessagesResponse {
    /// Unique id of the message.
    pub id: String,
    /// Model that produced the message.
    pub model: String,
    /// Always [`Role::Assistant`].
    pub role: Role,
    /// Generated content. Empty when the request is declined before any
    /// output: check `stop_reason` before reading it.
    pub content: Vec<ContentBlock>,
    /// Why the model stopped. Always set outside streaming.
    /// [`MessagesResponse::next_step`] turns it into what the caller has to
    /// do next.
    pub stop_reason: Option<StopReason>,
    /// Details about a refusal; `None` for every other stop reason, and
    /// possibly on a refusal too.
    #[serde(default, deserialize_with = "lenient_stop_details")]
    pub stop_details: Option<StopDetails>,
    /// The stop sequence that was generated, if one was.
    #[serde(default)]
    pub stop_sequence: Option<String>,
    /// Token counts used for billing and rate limiting.
    pub usage: Usage,
}

impl MessagesResponse {
    /// The text of every `text` block, concatenated in order.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(ContentBlock::as_text)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SUCCESS: &str = include_str!("../tests/fixtures/message_success.json");
    const MINIMAL_USAGE: &str = include_str!("../tests/fixtures/message_minimal_usage.json");
    const TOOL_USE: &str = include_str!("../tests/fixtures/message_tool_use.json");
    const FUTURE_FIELDS: &str = include_str!("../tests/fixtures/message_future_fields.json");
    const REQUEST_BASIC: &str = include_str!("../tests/fixtures/request_basic.json");
    const REQUEST_TOOLS: &str = include_str!("../tests/fixtures/request_tools.json");
    const REQUEST_CACHE_CONTROL: &str =
        include_str!("../tests/fixtures/request_cache_control.json");
    const REFUSAL: &str = include_str!("../tests/fixtures/message_refusal.json");

    fn decode(fixture: &str) -> MessagesResponse {
        serde_json::from_str(fixture).unwrap()
    }

    #[test]
    fn request_serializes_to_the_documented_json() {
        let request = MessagesRequest::new(
            "claude-opus-5-5",
            1024,
            vec![
                Message::user("The checkout service is down."),
                Message::assistant("Checking the pods."),
                Message::new(Role::User, vec![ContentBlock::text("Go on.")]),
            ],
        )
        .system("You are the on-call engineer.")
        .stop_sequences(["DONE"]);

        let expected: Value = serde_json::from_str(REQUEST_BASIC).unwrap();
        assert_eq!(serde_json::to_value(&request).unwrap(), expected);
    }

    #[test]
    fn request_omits_unset_optional_fields() {
        let request = MessagesRequest::new("claude-haiku-5-5", 16, vec![Message::user("Hi")]);

        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            r#"{"model":"claude-haiku-5-5","max_tokens":16,"messages":[{"role":"user","content":[{"type":"text","text":"Hi"}]}]}"#
        );
    }

    #[test]
    fn request_with_tools_and_tool_choice_serializes_to_the_documented_json() {
        let request = MessagesRequest::new(
            "claude-haiku-5-5",
            1024,
            vec![Message::user("What is the weather in Paris?")],
        )
        .tools([
            ToolDefinition::new(
                "get_weather",
                "Get current weather for a location",
                json!({
                    "type": "object",
                    "properties": {
                        "location": {"type": "string", "description": "City name"},
                        "unit": {
                            "type": "string",
                            "enum": ["celsius", "fahrenheit"],
                            "description": "Temperature unit"
                        }
                    },
                    "required": ["location"]
                }),
            ),
            ToolDefinition::new(
                "get_time",
                "Get the current time in a given time zone",
                json!({
                    "type": "object",
                    "properties": {
                        "timezone": {
                            "type": "string",
                            "description": "IANA time zone name, e.g. Europe/Paris"
                        }
                    },
                    "required": ["timezone"],
                    "additionalProperties": false
                }),
            )
            .strict(true),
        ])
        .tool_choice(ToolChoice::tool("get_weather").disable_parallel_tool_use());

        let expected: Value = serde_json::from_str(REQUEST_TOOLS).unwrap();
        assert_eq!(serde_json::to_value(&request).unwrap(), expected);
    }

    #[test]
    fn tools_and_tool_choice_are_sent_after_the_other_fields() {
        let request = MessagesRequest::new("claude-haiku-5-5", 16, vec![Message::user("Hi")])
            .tools([ToolDefinition::new(
                "pods",
                "Lists the pods.",
                json!({"type": "object"}),
            )])
            .tool_choice(ToolChoice::none());

        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            concat!(
                r#"{"model":"claude-haiku-5-5","max_tokens":16,"#,
                r#""messages":[{"role":"user","content":[{"type":"text","text":"Hi"}]}],"#,
                r#""tools":[{"name":"pods","description":"Lists the pods.","input_schema":{"type":"object"}}],"#,
                r#""tool_choice":{"type":"none"}}"#
            )
        );
    }

    #[test]
    fn thinking_is_sent_before_the_tools_and_only_when_set() {
        let request = MessagesRequest::new("claude-opus-5-5", 16, vec![Message::user("Hi")])
            .thinking(ThinkingConfig::adaptive().display(ThinkingDisplay::Updates))
            .tools([ToolDefinition::new(
                "pods",
                "Lists the pods.",
                json!({"type": "object"}),
            )]);

        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            concat!(
                r#"{"model":"claude-opus-5-5","max_tokens":16,"#,
                r#""messages":[{"role":"user","content":[{"type":"text","text":"Hi"}]}],"#,
                r#""thinking":{"type":"adaptive","display":"updates"},"#,
                r#""tools":[{"name":"pods","description":"Lists the pods.","input_schema":{"type":"object"}}]}"#
            )
        );
    }

    #[test]
    fn effort_is_sent_last_in_output_config_and_only_when_set() {
        let request = MessagesRequest::new("claude-opus-5-5", 16, vec![Message::user("Hi")])
            .tool_choice(ToolChoice::none())
            .effort(Effort::Medium);

        assert_eq!(
            request.output_config,
            Some(OutputConfig {
                effort: Some(Effort::Medium)
            })
        );
        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            concat!(
                r#"{"model":"claude-opus-5-5","max_tokens":16,"#,
                r#""messages":[{"role":"user","content":[{"type":"text","text":"Hi"}]}],"#,
                r#""tool_choice":{"type":"none"},"#,
                r#""output_config":{"effort":"medium"}}"#
            )
        );
        assert!(request.beta_features().is_empty());

        for (effort, spelling) in [
            (Effort::Low, "low"),
            (Effort::Medium, "medium"),
            (Effort::High, "high"),
            (Effort::Xhigh, "xhigh"),
            (Effort::Max, "max"),
        ] {
            assert_eq!(serde_json::to_value(effort).unwrap(), json!(spelling));
        }
        assert_eq!(
            serde_json::to_value(OutputConfig::default()).unwrap(),
            json!({})
        );
    }

    #[test]
    fn thinking_config_serializes_its_display_when_there_is_one() {
        assert_eq!(
            serde_json::to_value(ThinkingConfig::adaptive()).unwrap(),
            json!({"type": "adaptive"})
        );
        for (display, spelling) in [
            (ThinkingDisplay::Omitted, "omitted"),
            (ThinkingDisplay::Summarized, "summarized"),
            (ThinkingDisplay::Updates, "updates"),
        ] {
            let thinking = ThinkingConfig::adaptive().display(display);
            assert_eq!(thinking.display, Some(display));
            assert_eq!(
                serde_json::to_value(thinking).unwrap(),
                json!({"type": "adaptive", "display": spelling})
            );
        }
    }

    #[test]
    fn only_the_updates_display_needs_a_beta() {
        let request = |thinking: Option<ThinkingConfig>| {
            let mut request =
                MessagesRequest::new("claude-opus-5-5", 16, vec![Message::user("Hi")]);
            request.thinking = thinking;
            request.beta_features()
        };

        assert!(request(None).is_empty());
        assert!(request(Some(ThinkingConfig::adaptive())).is_empty());
        assert!(request(Some(
            ThinkingConfig::adaptive().display(ThinkingDisplay::Summarized)
        ))
        .is_empty());
        assert_eq!(
            request(Some(
                ThinkingConfig::adaptive().display(ThinkingDisplay::Updates)
            )),
            ["thinking-display-updates-2026-08-18"]
        );
    }

    #[test]
    fn a_breakpoint_is_the_ephemeral_cache_control() {
        let breakpoint = CacheControl::ephemeral();

        assert_eq!(
            serde_json::to_string(&breakpoint).unwrap(),
            r#"{"type":"ephemeral"}"#
        );
        assert_eq!(
            serde_json::from_value::<CacheControl>(json!({"type": "ephemeral"})).unwrap(),
            breakpoint
        );
    }

    #[test]
    fn request_with_breakpoints_serializes_to_the_documented_json() {
        let request = MessagesRequest::new(
            "claude-opus-5-5",
            1024,
            vec![Message::user("Is the checkout service healthy?")],
        )
        .system(vec![TextBlock::new("You are the on-call engineer.")
            .cache_control(CacheControl::ephemeral())])
        .tools([ToolDefinition::new(
            "pods",
            "Lists the pods of a service with their status.",
            json!({
                "type": "object",
                "properties": {"service": {"type": "string", "description": "Service name"}},
                "required": ["service"]
            }),
        )
        .cache_control(CacheControl::ephemeral())])
        .cache_control(CacheControl::ephemeral());

        let expected: Value = serde_json::from_str(REQUEST_CACHE_CONTROL).unwrap();
        assert_eq!(serde_json::to_value(&request).unwrap(), expected);
        // Prompt caching needs no beta.
        assert!(request.beta_features().is_empty());
    }

    #[test]
    fn automatic_caching_is_sent_last_and_only_when_set() {
        let request = MessagesRequest::new("claude-opus-5-5", 16, vec![Message::user("Hi")])
            .effort(Effort::Low)
            .cache_control(CacheControl::ephemeral());

        assert_eq!(request.cache_control, Some(CacheControl::ephemeral()));
        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            concat!(
                r#"{"model":"claude-opus-5-5","max_tokens":16,"#,
                r#""messages":[{"role":"user","content":[{"type":"text","text":"Hi"}]}],"#,
                r#""output_config":{"effort":"low"},"#,
                r#""cache_control":{"type":"ephemeral"}}"#
            )
        );
    }

    #[test]
    fn a_text_block_carries_a_breakpoint_only_when_it_has_one() {
        let plain = ContentBlock::text("The pods are fine.");
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"type":"text","text":"The pods are fine."}"#
        );

        let marked = ContentBlock::Text(
            TextBlock::new("The pods are fine.").cache_control(CacheControl::ephemeral()),
        );
        let value = serde_json::to_value(&marked).unwrap();
        assert_eq!(
            value,
            json!({"type": "text", "text": "The pods are fine.", "cache_control": {"type": "ephemeral"}})
        );
        // Decoded again, the breakpoint is kept, and the text is the same.
        let decoded: ContentBlock = serde_json::from_value(value).unwrap();
        assert_eq!(decoded, marked);
        assert_eq!(decoded.as_text(), Some("The pods are fine."));
        assert_ne!(decoded, plain);
    }

    #[test]
    fn system_prompt_serializes_as_a_string_or_as_text_blocks() {
        let text: SystemPrompt = "Be brief.".into();
        assert_eq!(serde_json::to_value(&text).unwrap(), json!("Be brief."));

        let owned: SystemPrompt = String::from("Be brief.").into();
        assert_eq!(owned, text);

        let blocks: SystemPrompt = vec![TextBlock::new("Be brief.")].into();
        assert_eq!(
            serde_json::to_value(&blocks).unwrap(),
            json!([{"type": "text", "text": "Be brief."}])
        );
    }

    #[test]
    fn success_response_is_decoded() {
        let response = decode(SUCCESS);

        assert_eq!(response.id, "msg_013Zva2CMHLNnXjNJJKqJ2EF");
        assert_eq!(response.model, "claude-opus-5-5");
        assert_eq!(response.role, Role::Assistant);
        assert_eq!(
            response.content,
            vec![ContentBlock::text("Hi! My name is Claude.")]
        );
        assert_eq!(response.text(), "Hi! My name is Claude.");
        assert_eq!(response.stop_reason, Some(StopReason::EndTurn));
        assert_eq!(response.stop_sequence, None);
        assert_eq!(response.usage.input_tokens, 2095);
        assert_eq!(response.usage.output_tokens, 503);
        assert_eq!(response.usage.cache_creation_input_tokens, 2051);
        assert_eq!(response.usage.cache_read_input_tokens, 1024);
    }

    #[test]
    fn null_or_missing_cache_counts_are_zero() {
        let response = decode(MINIMAL_USAGE);

        assert_eq!(response.usage.input_tokens, 14);
        assert_eq!(response.usage.output_tokens, 4);
        assert_eq!(response.usage.cache_creation_input_tokens, 0);
        assert_eq!(response.usage.cache_read_input_tokens, 0);
        assert_eq!(response.stop_reason, Some(StopReason::StopSequence));
        assert_eq!(response.stop_sequence.as_deref(), Some("\n\n"));

        let missing: Usage =
            serde_json::from_value(json!({"input_tokens": 1, "output_tokens": 2})).unwrap();
        assert_eq!(missing.cache_creation_input_tokens, 0);
        assert_eq!(missing.cache_read_input_tokens, 0);
    }

    #[test]
    fn tool_use_response_is_decoded_and_replayed_verbatim() {
        let response = decode(TOOL_USE);
        let raw: Value = serde_json::from_str(TOOL_USE).unwrap();

        let types: Vec<_> = response
            .content
            .iter()
            .map(ContentBlock::block_type)
            .collect();
        assert_eq!(types, [Some("thinking"), Some("text"), Some("tool_use")]);
        assert_eq!(response.text(), "Let me check the weather.");
        assert_eq!(response.stop_reason, Some(StopReason::ToolUse));
        assert_eq!(response.stop_details, None);
        // The thinking block is not modelled: it is kept as raw JSON.
        assert_eq!(
            response.content[0],
            ContentBlock::Other(raw["content"][0].clone())
        );
        assert_eq!(response.content[0].as_tool_use(), None);
        // The tool call is typed and keeps the `caller` it came with.
        let call = response.content[2].as_tool_use().unwrap();
        assert_eq!(call.id, "toolu_abc123");
        assert_eq!(call.name, "get_weather");
        assert_eq!(call.input, json!({"location": "Paris"}));
        assert_eq!(call.extra()["caller"], json!({"type": "direct"}));
        assert_eq!(response.content[2].as_text(), None);

        // Sent back as an assistant turn, the thinking block (with its
        // signature) and the tool call are byte-for-byte what was received.
        let turn = Message::new(Role::Assistant, response.content);
        assert_eq!(
            serde_json::to_value(&turn).unwrap()["content"],
            raw["content"]
        );
    }

    #[test]
    fn unknown_block_types_stop_reasons_and_fields_are_tolerated() {
        let response = decode(FUTURE_FIELDS);

        assert_eq!(response.content.len(), 3);
        assert_eq!(response.content[1].block_type(), Some("hologram"));
        assert_eq!(response.content[1].as_text(), None);
        assert_eq!(response.text(), "Before. After.");
        assert_eq!(
            response.stop_reason,
            Some(StopReason::Unknown("quantum_decoherence".to_owned()))
        );
        assert_eq!(response.usage.output_tokens, 20);
    }

    #[test]
    fn block_without_a_type_is_kept_and_a_broken_text_block_is_an_error() {
        let untyped: ContentBlock = serde_json::from_value(json!({"data": 1})).unwrap();
        assert_eq!(untyped, ContentBlock::Other(json!({"data": 1})));
        assert_eq!(untyped.block_type(), None);

        let broken = serde_json::from_value::<ContentBlock>(json!({"type": "text"}));
        assert!(broken.is_err());
    }

    #[test]
    fn broken_tool_blocks_are_errors_and_surprising_tool_input_is_not() {
        let no_id = json!({"type": "tool_use", "name": "pods", "input": {}});
        assert!(serde_json::from_value::<ContentBlock>(no_id).is_err());

        let no_call_id = json!({"type": "tool_result", "content": "ok"});
        assert!(serde_json::from_value::<ContentBlock>(no_call_id).is_err());

        let response: MessagesResponse = serde_json::from_value(json!({
            "id": "msg_1",
            "model": "claude-opus-5-5",
            "role": "assistant",
            "content": [
                {"type": "tool_use", "id": "toolu_1", "name": "scale", "input": "three replicas"},
                {"type": "tool_use", "id": "toolu_2", "name": "no_such_tool", "input": [1, {"a": null}]}
            ],
            "stop_reason": "tool_use",
            "usage": {"input_tokens": 1, "output_tokens": 1}
        }))
        .unwrap();
        let inputs: Vec<_> = response
            .content
            .iter()
            .filter_map(ContentBlock::as_tool_use)
            .map(|call| &call.input)
            .collect();
        assert_eq!(inputs, [&json!("three replicas"), &json!([1, {"a": null}])]);
    }

    #[test]
    fn tool_blocks_convert_into_content_blocks_with_their_type() {
        let call: ContentBlock = ToolUseBlock::new("toolu_1", "pods", json!({})).into();
        assert_eq!(call.block_type(), Some("tool_use"));
        assert_eq!(call.as_tool_use().unwrap().name, "pods");
        assert_eq!(
            serde_json::from_value::<ContentBlock>(serde_json::to_value(&call).unwrap()).unwrap(),
            call
        );

        let result: ContentBlock = ToolResultBlock::error("toolu_1", "boom").into();
        assert_eq!(result.block_type(), Some("tool_result"));
        assert_eq!(result.as_tool_use(), None);
        assert_eq!(result.as_text(), None);
        assert_eq!(
            serde_json::to_value(&result).unwrap(),
            json!({"type": "tool_result", "tool_use_id": "toolu_1", "content": "boom", "is_error": true})
        );
        assert_eq!(
            serde_json::from_value::<ContentBlock>(serde_json::to_value(&result).unwrap()).unwrap(),
            result
        );
    }

    #[test]
    fn stop_details_are_decoded_on_a_refusal() {
        let response = decode(REFUSAL);

        assert_eq!(response.stop_reason, Some(StopReason::Refusal));
        assert!(response.content.is_empty());
        let details = response.stop_details.unwrap();
        assert_eq!(details.category.as_deref(), Some("cyber"));
        assert_eq!(
            details.explanation.as_deref(),
            Some("This request was declined because it could enable cyber harm.")
        );
    }

    #[test]
    fn missing_null_partial_or_malformed_stop_details_never_fail_the_decode() {
        let decode_with = |stop_details: Option<Value>| {
            let mut body = json!({
                "id": "msg_1",
                "model": "claude-fable-5-2",
                "role": "assistant",
                "content": [],
                "stop_reason": "refusal",
                "usage": {"input_tokens": 1, "output_tokens": 0}
            });
            if let Some(stop_details) = stop_details {
                body["stop_details"] = stop_details;
            }
            serde_json::from_value::<MessagesResponse>(body)
                .unwrap()
                .stop_details
        };

        assert_eq!(decode_with(None), None);
        assert_eq!(decode_with(Some(json!(null))), None);
        assert_eq!(
            decode_with(Some(json!({"type": "refusal", "category": null}))),
            Some(StopDetails::default())
        );
        assert_eq!(
            decode_with(Some(
                json!({"type": "refusal", "category": "bio", "later": 1})
            ))
            .unwrap()
            .category
            .as_deref(),
            Some("bio")
        );
        assert_eq!(decode_with(Some(json!("declined"))), None);
        assert_eq!(decode_with(Some(json!({"category": 7}))), None);
    }

    #[test]
    fn text_block_round_trips_with_its_type_tag() {
        let block = ContentBlock::text("hello");
        let value = serde_json::to_value(&block).unwrap();

        assert_eq!(value, json!({"type": "text", "text": "hello"}));
        assert_eq!(
            serde_json::from_value::<ContentBlock>(value).unwrap(),
            block
        );
        assert_eq!(block.as_text(), Some("hello"));
        assert_eq!(block.block_type(), Some("text"));
    }

    #[test]
    fn stop_reasons_map_to_and_from_the_api_spelling() {
        let known = [
            ("end_turn", StopReason::EndTurn),
            ("max_tokens", StopReason::MaxTokens),
            ("stop_sequence", StopReason::StopSequence),
            ("tool_use", StopReason::ToolUse),
            ("pause_turn", StopReason::PauseTurn),
            ("refusal", StopReason::Refusal),
            (
                "model_context_window_exceeded",
                StopReason::ModelContextWindowExceeded,
            ),
        ];
        for (spelling, reason) in known {
            assert_eq!(StopReason::from(spelling.to_owned()), reason);
            assert_eq!(reason.as_str(), spelling);
            assert_eq!(serde_json::to_value(&reason).unwrap(), json!(spelling));
        }

        let unknown = StopReason::from("later".to_owned());
        assert_eq!(unknown, StopReason::Unknown("later".to_owned()));
        assert_eq!(unknown.as_str(), "later");
        assert_eq!(String::from(unknown), "later");
    }

    #[test]
    fn null_stop_reason_is_decoded_as_none() {
        let response: MessagesResponse = serde_json::from_value(json!({
            "id": "msg_1",
            "model": "claude-opus-5-5",
            "role": "assistant",
            "content": [],
            "stop_reason": null,
            "usage": {"input_tokens": 0, "output_tokens": 0}
        }))
        .unwrap();

        assert_eq!(response.stop_reason, None);
        assert_eq!(response.text(), "");
    }
}
