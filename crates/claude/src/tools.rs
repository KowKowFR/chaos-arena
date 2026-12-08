//! Tool use: the definitions sent with a request, the `tool_use` blocks the
//! model answers with and the `tool_result` blocks that carry the outcome
//! back.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::types::{CacheControl, ContentBlock};

/// A tool the model may call, as sent in the `tools` array of a request.
///
/// The tool runs on the caller's side: the model only produces a
/// [`ToolUseBlock`] naming it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct ToolDefinition {
    /// Name the model calls the tool by. The API accepts
    /// `^[a-zA-Z0-9_-]{1,128}$`.
    pub name: String,
    /// What the tool does, when to call it and what it returns. The model
    /// decides from this text.
    pub description: String,
    /// JSON Schema of the tool input: an object schema
    /// (`{"type": "object", "properties": {...}, "required": [...]}`).
    pub input_schema: Value,
    /// `true` makes the API guarantee that the input of every call validates
    /// against `input_schema`, which must then set
    /// `"additionalProperties": false` on every object. Left out of the
    /// request when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
    /// A prompt cache breakpoint after this tool: on the last tool, it caches
    /// every tool definition. Left out of the request when `None`. See
    /// [`CacheControl`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<CacheControl>,
}

impl ToolDefinition {
    /// A tool with its name, description and input schema.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
            strict: None,
            cache_control: None,
        }
    }

    /// Turns strict schema validation of the tool input on or off.
    #[must_use]
    pub fn strict(mut self, strict: bool) -> Self {
        self.strict = Some(strict);
        self
    }

    /// Puts a prompt cache breakpoint after the tool.
    #[must_use]
    pub fn cache_control(mut self, cache_control: CacheControl) -> Self {
        self.cache_control = Some(cache_control);
        self
    }
}

/// How the model may use the tools of a request (`tool_choice`).
///
/// Build it with [`ToolChoice::auto`], [`ToolChoice::any`],
/// [`ToolChoice::tool`] or [`ToolChoice::none`]. When a request has tools and
/// no `tool_choice`, the API behaves as `auto`.
///
/// Forcing a call with `any` or `tool` is rejected with a 400 by
/// `claude-fable-5-2`, `claude-fable-5-1`, `claude-opus-5-5` and
/// `claude-sonnet-5-5`: use `auto` there, name the expected tool in the
/// prompt and check that a call was made. Changing `tool_choice` between two
/// requests of a conversation invalidates the prompt cache of its messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ToolChoice {
    /// The model decides whether to call tools.
    #[non_exhaustive]
    Auto {
        /// `true` limits the response to at most one tool call.
        #[serde(skip_serializing_if = "is_false")]
        disable_parallel_tool_use: bool,
    },
    /// The model must call at least one tool.
    #[non_exhaustive]
    Any {
        /// `true` limits the response to exactly one tool call.
        #[serde(skip_serializing_if = "is_false")]
        disable_parallel_tool_use: bool,
    },
    /// The model must call the named tool.
    #[non_exhaustive]
    Tool {
        /// Name of the tool to call.
        name: String,
        /// `true` limits the response to exactly one tool call.
        #[serde(skip_serializing_if = "is_false")]
        disable_parallel_tool_use: bool,
    },
    /// The model cannot call tools.
    None,
}

/// For `skip_serializing_if`, which passes the field by reference.
fn is_false(value: &bool) -> bool {
    !*value
}

impl ToolChoice {
    /// The model decides whether to call tools.
    pub fn auto() -> Self {
        Self::Auto {
            disable_parallel_tool_use: false,
        }
    }

    /// The model must call at least one tool.
    pub fn any() -> Self {
        Self::Any {
            disable_parallel_tool_use: false,
        }
    }

    /// The model must call the tool called `name`.
    pub fn tool(name: impl Into<String>) -> Self {
        Self::Tool {
            name: name.into(),
            disable_parallel_tool_use: false,
        }
    }

    /// The model cannot call tools.
    pub fn none() -> Self {
        Self::None
    }

    /// Forbids several tool calls in one response: at most one with `auto`,
    /// exactly one with `any` and `tool`. No effect on `none`, which has no
    /// such setting.
    #[must_use]
    pub fn disable_parallel_tool_use(mut self) -> Self {
        match &mut self {
            Self::Auto {
                disable_parallel_tool_use,
            }
            | Self::Any {
                disable_parallel_tool_use,
            }
            | Self::Tool {
                disable_parallel_tool_use,
                ..
            } => *disable_parallel_tool_use = true,
            Self::None => {}
        }
        self
    }
}

/// A `tool_use` content block: the model asks the caller to run a tool.
///
/// The fields this crate does not model (`caller`, `toolset_name`, anything
/// added later) are kept and serialized back, so the block can be replayed in
/// the assistant turn without loss.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ToolUseBlock {
    /// Id of the call, to quote in the matching [`ToolResultBlock`].
    pub id: String,
    /// Name of the tool the model wants to run. Nothing guarantees that it is
    /// one of the request's tools.
    pub name: String,
    /// Input chosen by the model, as it was received. It is model output:
    /// nothing guarantees that it matches the tool's schema, or even that it
    /// is an object. Validate it before running the tool, for instance with
    /// [`ToolUseBlock::parse_input`]. `null` when the block has no `input`.
    pub input: Value,
    extra: Map<String, Value>,
}

impl ToolUseBlock {
    /// A tool call with the given id, tool name and input.
    pub fn new(id: impl Into<String>, name: impl Into<String>, input: Value) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            input,
            extra: Map::new(),
        }
    }

    /// Decodes the input into `T`.
    ///
    /// An error means that the model sent an input the tool cannot accept:
    /// answer the call with [`ToolUseBlock::error`] so that the model can
    /// correct itself, instead of failing the conversation.
    pub fn parse_input<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        T::deserialize(&self.input)
    }

    /// The fields of the block other than `type`, `id`, `name` and `input`,
    /// for example `caller`.
    pub fn extra(&self) -> &Map<String, Value> {
        &self.extra
    }

    /// The result that answers this call with the tool's output.
    pub fn result(&self, output: impl Into<String>) -> ToolResultBlock {
        ToolResultBlock::success(self.id.clone(), output)
    }

    /// The result that answers this call with an error: the tool failed, the
    /// input was invalid, the tool does not exist or the call was not run.
    pub fn error(&self, message: impl Into<String>) -> ToolResultBlock {
        ToolResultBlock::error(self.id.clone(), message)
    }
}

#[derive(Serialize)]
struct ToolUseOut<'a> {
    #[serde(rename = "type")]
    block_type: &'static str,
    id: &'a str,
    name: &'a str,
    input: &'a Value,
    #[serde(flatten)]
    extra: &'a Map<String, Value>,
}

#[derive(Deserialize)]
struct ToolUseIn {
    id: String,
    name: String,
    #[serde(default)]
    input: Value,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Serialize for ToolUseBlock {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ToolUseOut {
            block_type: "tool_use",
            id: &self.id,
            name: &self.name,
            input: &self.input,
            extra: &self.extra,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ToolUseBlock {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ToolUseIn {
            id,
            name,
            input,
            mut extra,
        } = ToolUseIn::deserialize(deserializer)?;
        extra.remove("type");
        Ok(Self {
            id,
            name,
            input,
            extra,
        })
    }
}

/// What a tool returned, inside a [`ToolResultBlock`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum ToolResultContent {
    /// Sent as a JSON string.
    Text(String),
    /// Sent as an array of content blocks (`text`, `image`, `document`...).
    Blocks(Vec<ContentBlock>),
}

impl From<&str> for ToolResultContent {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for ToolResultContent {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<Vec<ContentBlock>> for ToolResultContent {
    fn from(blocks: Vec<ContentBlock>) -> Self {
        Self::Blocks(blocks)
    }
}

/// A `tool_result` content block: the outcome of one tool call, sent back in
/// the user turn that follows the call.
///
/// Every `tool_use` block of an assistant turn needs exactly one, failures
/// included: [`MessagesResponse::tool_results_message`] builds that turn and
/// checks it.
///
/// [`MessagesResponse::tool_results_message`]: crate::MessagesResponse::tool_results_message
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ToolResultBlock {
    /// Id of the [`ToolUseBlock`] this result answers.
    pub tool_use_id: String,
    /// What the tool returned. `None` sends a result without content.
    pub content: Option<ToolResultContent>,
    /// `true` when the tool failed or the call was invalid. The content then
    /// tells the model what went wrong and what to try instead.
    pub is_error: bool,
    extra: Map<String, Value>,
}

impl ToolResultBlock {
    /// The result of a call that worked.
    pub fn success(tool_use_id: impl Into<String>, output: impl Into<String>) -> Self {
        Self {
            tool_use_id: tool_use_id.into(),
            content: Some(ToolResultContent::Text(output.into())),
            is_error: false,
            extra: Map::new(),
        }
    }

    /// The result of a call that failed or was refused.
    pub fn error(tool_use_id: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            is_error: true,
            ..Self::success(tool_use_id, message)
        }
    }

    /// The fields of the block other than `type`, `tool_use_id`, `content`
    /// and `is_error`, kept when the block was decoded from JSON.
    pub fn extra(&self) -> &Map<String, Value> {
        &self.extra
    }
}

#[derive(Serialize)]
struct ToolResultOut<'a> {
    #[serde(rename = "type")]
    block_type: &'static str,
    tool_use_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<&'a ToolResultContent>,
    #[serde(skip_serializing_if = "is_false")]
    is_error: bool,
    #[serde(flatten)]
    extra: &'a Map<String, Value>,
}

#[derive(Deserialize)]
struct ToolResultIn {
    tool_use_id: String,
    #[serde(default)]
    content: Option<ToolResultContent>,
    #[serde(default)]
    is_error: Option<bool>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Serialize for ToolResultBlock {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ToolResultOut {
            block_type: "tool_result",
            tool_use_id: &self.tool_use_id,
            content: self.content.as_ref(),
            is_error: self.is_error,
            extra: &self.extra,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ToolResultBlock {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ToolResultIn {
            tool_use_id,
            content,
            is_error,
            mut extra,
        } = ToolResultIn::deserialize(deserializer)?;
        extra.remove("type");
        Ok(Self {
            tool_use_id,
            content,
            is_error: is_error.unwrap_or(false),
            extra,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tool_definition_serializes_to_the_documented_json() {
        let schema = json!({
            "type": "object",
            "properties": {
                "location": {"type": "string", "description": "City name"}
            },
            "required": ["location"]
        });
        let tool = ToolDefinition::new(
            "get_weather",
            "Get current weather for a location",
            schema.clone(),
        );

        assert_eq!(
            serde_json::to_value(&tool).unwrap(),
            json!({
                "name": "get_weather",
                "description": "Get current weather for a location",
                "input_schema": schema
            })
        );
    }

    #[test]
    fn strict_is_sent_only_when_set() {
        let tool = ToolDefinition::new("pods", "Lists the pods.", json!({"type": "object"}));
        assert_eq!(tool.strict, None);
        assert!(serde_json::to_value(&tool).unwrap().get("strict").is_none());

        let strict = serde_json::to_value(tool.clone().strict(true)).unwrap();
        assert_eq!(strict["strict"], json!(true));

        let not_strict = serde_json::to_value(tool.strict(false)).unwrap();
        assert_eq!(not_strict["strict"], json!(false));
    }

    #[test]
    fn a_cache_breakpoint_is_sent_last_and_only_when_set() {
        let tool = ToolDefinition::new("pods", "Lists the pods.", json!({"type": "object"}));
        assert_eq!(tool.cache_control, None);
        assert!(serde_json::to_value(&tool)
            .unwrap()
            .get("cache_control")
            .is_none());

        let marked = tool.strict(true).cache_control(CacheControl::ephemeral());
        assert_eq!(marked.cache_control, Some(CacheControl::ephemeral()));
        assert_eq!(
            serde_json::to_string(&marked).unwrap(),
            concat!(
                r#"{"name":"pods","description":"Lists the pods.","#,
                r#""input_schema":{"type":"object"},"strict":true,"#,
                r#""cache_control":{"type":"ephemeral"}}"#
            )
        );
    }

    #[test]
    fn tool_choice_serializes_to_the_documented_json() {
        let cases = [
            (ToolChoice::auto(), json!({"type": "auto"})),
            (ToolChoice::any(), json!({"type": "any"})),
            (
                ToolChoice::tool("get_weather"),
                json!({"type": "tool", "name": "get_weather"}),
            ),
            (ToolChoice::none(), json!({"type": "none"})),
            (
                ToolChoice::auto().disable_parallel_tool_use(),
                json!({"type": "auto", "disable_parallel_tool_use": true}),
            ),
            (
                ToolChoice::any().disable_parallel_tool_use(),
                json!({"type": "any", "disable_parallel_tool_use": true}),
            ),
            (
                ToolChoice::tool("get_weather").disable_parallel_tool_use(),
                json!({"type": "tool", "name": "get_weather", "disable_parallel_tool_use": true}),
            ),
            (
                ToolChoice::none().disable_parallel_tool_use(),
                json!({"type": "none"}),
            ),
        ];
        for (choice, expected) in cases {
            assert_eq!(serde_json::to_value(&choice).unwrap(), expected);
        }
    }

    #[test]
    fn tool_use_block_round_trips_with_the_fields_it_does_not_model() {
        let raw = json!({
            "type": "tool_use",
            "id": "toolu_abc123",
            "caller": {"type": "direct"},
            "name": "get_weather",
            "input": {"location": "Paris"},
            "a_field_added_later": [1, 2]
        });

        let block: ToolUseBlock = serde_json::from_value(raw.clone()).unwrap();

        assert_eq!(block.id, "toolu_abc123");
        assert_eq!(block.name, "get_weather");
        assert_eq!(block.input, json!({"location": "Paris"}));
        assert_eq!(block.extra().len(), 2);
        assert_eq!(block.extra()["caller"], json!({"type": "direct"}));
        assert!(!block.extra().contains_key("type"));
        assert_eq!(serde_json::to_value(&block).unwrap(), raw);
    }

    #[test]
    fn new_tool_use_block_serializes_with_its_type_tag_only_once() {
        let block = ToolUseBlock::new("toolu_1", "pods", json!({}));

        assert!(block.extra().is_empty());
        assert_eq!(
            serde_json::to_string(&block).unwrap(),
            r#"{"type":"tool_use","id":"toolu_1","name":"pods","input":{}}"#
        );
    }

    #[test]
    fn any_json_is_accepted_as_tool_input() {
        let inputs = [
            json!({"nested": {"deep": [1, 2.5, null, true]}}),
            json!("not an object"),
            json!([1, 2, 3]),
            json!(42),
            json!(null),
        ];
        for input in inputs {
            let raw = json!({"type": "tool_use", "id": "toolu_1", "name": "scale", "input": input});
            let block: ToolUseBlock = serde_json::from_value(raw.clone()).unwrap();
            assert_eq!(block.input, input);
            assert_eq!(serde_json::to_value(&block).unwrap(), raw);
        }

        let missing: ToolUseBlock =
            serde_json::from_value(json!({"type": "tool_use", "id": "toolu_1", "name": "scale"}))
                .unwrap();
        assert_eq!(missing.input, Value::Null);
    }

    #[test]
    fn tool_use_block_without_an_id_or_a_name_is_an_error() {
        for raw in [
            json!({"type": "tool_use", "name": "scale", "input": {}}),
            json!({"type": "tool_use", "id": "toolu_1", "input": {}}),
            json!({"type": "tool_use", "id": 7, "name": "scale", "input": {}}),
        ] {
            assert!(serde_json::from_value::<ToolUseBlock>(raw).is_err());
        }
    }

    #[test]
    fn parse_input_decodes_a_valid_input_and_rejects_the_others() {
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Scale {
            deployment: String,
            replicas: u32,
        }

        let valid = ToolUseBlock::new(
            "toolu_1",
            "scale",
            json!({"deployment": "checkout", "replicas": 3}),
        );
        assert_eq!(
            valid.parse_input::<Scale>().unwrap(),
            Scale {
                deployment: "checkout".to_owned(),
                replicas: 3
            }
        );

        for surprising in [
            json!({"deployment": "checkout"}),
            json!({"deployment": "checkout", "replicas": "three"}),
            json!({"deployment": "checkout", "replicas": -1}),
            json!({"deployment": "checkout", "replicas": 3, "namespace": "kube-system"}),
            json!("scale checkout to 3"),
            json!(null),
        ] {
            let call = ToolUseBlock::new("toolu_1", "scale", surprising);
            assert!(call.parse_input::<Scale>().is_err(), "{:?}", call.input);
        }
    }

    #[test]
    fn success_result_serializes_to_the_documented_json() {
        let result = ToolResultBlock::success("toolu_abc123", "72°F and sunny");

        assert!(!result.is_error);
        assert!(result.extra().is_empty());
        assert_eq!(
            serde_json::to_string(&result).unwrap(),
            r#"{"type":"tool_result","tool_use_id":"toolu_abc123","content":"72°F and sunny"}"#
        );
    }

    #[test]
    fn error_result_carries_is_error() {
        let result = ToolResultBlock::error(
            "toolu_abc123",
            "ConnectionError: the weather service API is not available (HTTP 500)",
        );

        assert!(result.is_error);
        assert_eq!(
            serde_json::to_value(&result).unwrap(),
            json!({
                "type": "tool_result",
                "tool_use_id": "toolu_abc123",
                "content": "ConnectionError: the weather service API is not available (HTTP 500)",
                "is_error": true
            })
        );
    }

    #[test]
    fn result_without_content_omits_the_field() {
        let mut result = ToolResultBlock::success("toolu_1", "");
        result.content = None;

        assert_eq!(
            serde_json::to_value(&result).unwrap(),
            json!({"type": "tool_result", "tool_use_id": "toolu_1"})
        );
    }

    #[test]
    fn results_built_from_a_call_quote_its_id() {
        let call = ToolUseBlock::new("toolu_42", "logs", json!({"service": "checkout"}));

        assert_eq!(
            call.result("ok"),
            ToolResultBlock::success("toolu_42", "ok")
        );
        assert_eq!(
            call.error("no such service"),
            ToolResultBlock::error("toolu_42", "no such service")
        );
    }

    #[test]
    fn tool_result_block_round_trips_text_blocks_and_unknown_fields() {
        let text = json!({
            "type": "tool_result",
            "tool_use_id": "toolu_1",
            "content": "15 degrees",
            "is_error": true,
            "cache_control": {"type": "ephemeral"}
        });
        let block: ToolResultBlock = serde_json::from_value(text.clone()).unwrap();
        assert_eq!(block.content, Some("15 degrees".into()));
        assert!(block.is_error);
        assert_eq!(block.extra()["cache_control"], json!({"type": "ephemeral"}));
        assert_eq!(serde_json::to_value(&block).unwrap(), text);

        let blocks = json!({
            "type": "tool_result",
            "tool_use_id": "toolu_1",
            "content": [
                {"type": "text", "text": "15 degrees"},
                {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "/9j/4AAQ"}}
            ]
        });
        let block: ToolResultBlock = serde_json::from_value(blocks.clone()).unwrap();
        let Some(ToolResultContent::Blocks(content)) = &block.content else {
            panic!("expected content blocks, got {:?}", block.content);
        };
        assert_eq!(content[0], ContentBlock::text("15 degrees"));
        assert_eq!(content[1].block_type(), Some("image"));
        assert!(!block.is_error);
        assert_eq!(serde_json::to_value(&block).unwrap(), blocks);
    }

    #[test]
    fn tool_result_content_is_built_from_text_or_blocks() {
        assert_eq!(
            ToolResultContent::from("ok"),
            ToolResultContent::Text("ok".to_owned())
        );
        assert_eq!(
            ToolResultContent::from(String::from("ok")),
            ToolResultContent::Text("ok".to_owned())
        );
        assert_eq!(
            serde_json::to_value(ToolResultContent::from(vec![ContentBlock::text("ok")])).unwrap(),
            json!([{"type": "text", "text": "ok"}])
        );
    }
}
