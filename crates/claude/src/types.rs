//! Typed request and response bodies of `POST /v1/messages`.
//!
//! The types cover what the agents send and read today. Structs and enums are
//! `#[non_exhaustive]` so that later fields and variants (tool use, cache
//! control, streaming) are additions, and anything the API returns that this
//! crate does not model yet is kept or ignored instead of failing the decode.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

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
}

impl TextBlock {
    /// A text block.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}

/// One block of message content, in a request or in a response.
///
/// A block whose `type` this crate does not model is kept verbatim in
/// [`ContentBlock::Other`]: decoding never fails on a block type added by the
/// API, and such a block is serialized back exactly as it was received.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ContentBlock {
    /// A `text` block.
    Text(TextBlock),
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
            Self::Other(_) => None,
        }
    }

    /// The value of the block's `type` field, `None` if a block kept in
    /// [`ContentBlock::Other`] has no string `type`.
    pub fn block_type(&self) -> Option<&str> {
        match self {
            Self::Text(_) => Some("text"),
            Self::Other(value) => value.get("type").and_then(Value::as_str),
        }
    }
}

impl Serialize for ContentBlock {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Text(block) => block.serialize(serializer),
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
    pub stop_reason: Option<StopReason>,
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
    fn blocks_not_modelled_yet_are_kept_verbatim() {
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
        assert_eq!(
            response.content[2],
            ContentBlock::Other(raw["content"][2].clone())
        );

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
