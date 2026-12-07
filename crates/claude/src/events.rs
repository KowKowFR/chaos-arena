//! Typed events of a streamed `POST /v1/messages` response.
//!
//! A streamed response is a sequence of server-sent events: one
//! `message_start`, then for each content block a `content_block_start`, any
//! number of `content_block_delta` and a `content_block_stop`, then one or
//! more `message_delta` and a final `message_stop`. `ping` events can come at
//! any point, and an `error` event can end the stream at any point.
//!
//! The API adds event types and delta types without a new version: both are
//! kept, as [`StreamEvent::Unknown`] and [`ContentDelta::Other`], instead of
//! failing the decode.

use serde::de::Error as _;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::error::StreamErrorKind;
use crate::sse::SseEvent;

/// One event of a message stream.
///
/// The objects the API sends whole are kept as raw JSON, so that nothing of
/// them is lost when [`MessageAccumulator`](crate::MessageAccumulator) builds
/// the final response.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum StreamEvent {
    /// `message_start`: the stream begins.
    MessageStart {
        /// The message object, with an empty `content`, a `null`
        /// `stop_reason` and the `usage` known so far (the input and cache
        /// token counts).
        message: Value,
    },
    /// `content_block_start`: a content block begins.
    ContentBlockStart {
        /// Position of the block in the `content` of the final message.
        index: usize,
        /// The block as it starts: a `text` block with an empty text, a
        /// `tool_use` block with an empty input, a `thinking` block with an
        /// empty text and signature. Blocks that have no deltas (server tool
        /// results, `redacted_thinking`) are whole here.
        content_block: Value,
    },
    /// `content_block_delta`: more of a content block.
    ContentBlockDelta {
        /// Position of the block the delta belongs to.
        index: usize,
        /// What to add to the block.
        delta: ContentDelta,
    },
    /// `content_block_stop`: a content block is complete.
    ContentBlockStop {
        /// Position of the block.
        index: usize,
    },
    /// `message_delta`: top-level changes of the message.
    MessageDelta {
        /// The fields that change: `stop_reason`, `stop_sequence`,
        /// `stop_details`, and others such as `container`.
        delta: Map<String, Value>,
        /// Cumulative token counts: each count present and not `null`
        /// replaces the one known so far. Empty when the event has no
        /// `usage`.
        usage: Map<String, Value>,
    },
    /// `message_stop`: the message is complete.
    MessageStop,
    /// `ping`: a keep-alive, to ignore.
    Ping,
    /// `error`: the API failed after it answered 200, for example with an
    /// `overloaded_error` that would be an HTTP 529 outside streaming. The
    /// stream ends here.
    Error {
        /// The API's `error.type`, `None` when the event does not have the
        /// documented shape.
        error_type: Option<String>,
        /// The API's `error.message`, or the raw data of the event when it
        /// does not have the documented shape.
        message: String,
        /// Id of the request, when the event carries one.
        request_id: Option<String>,
    },
    /// An event type this crate does not know: to ignore.
    Unknown {
        /// The `type` of the event, or the name of the server-sent event
        /// when its data has none.
        event: String,
        /// The data of the event: the decoded JSON, or the raw text as a
        /// JSON string when it is not JSON.
        data: Value,
    },
}

/// What a `content_block_delta` event adds to its content block.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ContentDelta {
    /// `text_delta`: text to append to a `text` block.
    Text(String),
    /// `input_json_delta`: the next fragment of the JSON text of a tool
    /// input. A fragment is not valid JSON by itself: the input can only be
    /// parsed once the block stops.
    InputJson(String),
    /// `thinking_delta`: text to append to a `thinking` block. Empty unless
    /// the request asks for thinking to be displayed; see
    /// [`ThinkingDisplay`](crate::ThinkingDisplay).
    Thinking(String),
    /// `signature_delta`: the signature of a `thinking` block, sent once just
    /// before the block stops.
    Signature(String),
    /// `citations_delta`: a citation to append to the `citations` of a `text`
    /// block, as raw JSON.
    Citation(Value),
    /// A delta type this crate does not know, as the raw JSON object.
    Other(Value),
}

#[derive(Deserialize)]
struct MessageStartData {
    message: Value,
}

#[derive(Deserialize)]
struct ContentBlockStartData {
    index: usize,
    content_block: Value,
}

#[derive(Deserialize)]
struct ContentBlockDeltaData {
    index: usize,
    delta: Value,
}

#[derive(Deserialize)]
struct ContentBlockStopData {
    index: usize,
}

#[derive(Deserialize)]
struct MessageDeltaData {
    #[serde(default)]
    delta: Option<Map<String, Value>>,
    #[serde(default)]
    usage: Option<Map<String, Value>>,
}

/// The delta types this crate knows, with their documented fields.
#[derive(Deserialize)]
#[serde(tag = "type")]
enum KnownDelta {
    #[serde(rename = "text_delta")]
    Text { text: String },
    #[serde(rename = "input_json_delta")]
    InputJson { partial_json: String },
    #[serde(rename = "thinking_delta")]
    Thinking { thinking: String },
    #[serde(rename = "signature_delta")]
    Signature { signature: String },
    #[serde(rename = "citations_delta")]
    Citation { citation: Value },
}

const KNOWN_DELTAS: [&str; 5] = [
    "text_delta",
    "input_json_delta",
    "thinking_delta",
    "signature_delta",
    "citations_delta",
];

impl ContentDelta {
    /// Decodes the `delta` object of a `content_block_delta` event.
    ///
    /// Fails when a known delta type lacks its documented field; an unknown
    /// type is kept as [`ContentDelta::Other`].
    fn from_value(delta: Value) -> Result<Self, serde_json::Error> {
        let known = delta
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|delta_type| KNOWN_DELTAS.contains(&delta_type));
        if !known {
            return Ok(Self::Other(delta));
        }
        Ok(match KnownDelta::deserialize(delta)? {
            KnownDelta::Text { text } => Self::Text(text),
            KnownDelta::InputJson { partial_json } => Self::InputJson(partial_json),
            KnownDelta::Thinking { thinking } => Self::Thinking(thinking),
            KnownDelta::Signature { signature } => Self::Signature(signature),
            KnownDelta::Citation { citation } => Self::Citation(citation),
        })
    }
}

impl StreamEvent {
    /// Decodes a server-sent event of a message stream.
    ///
    /// The event type is the `type` of the JSON data, which the API sets to
    /// the name of the server-sent event; the name is used when the data has
    /// no `type`.
    ///
    /// Fails with [`StreamErrorKind::Decode`] when an event of a known type
    /// does not have its documented shape. An event of an unknown type never
    /// fails: it is returned as [`StreamEvent::Unknown`], whatever its data.
    pub fn parse(event: &SseEvent) -> Result<Self, StreamErrorKind> {
        let parsed: Result<Value, serde_json::Error> = serde_json::from_str(&event.data);
        let event_type = parsed
            .as_ref()
            .ok()
            .and_then(|data| data.get("type"))
            .and_then(Value::as_str)
            .or(event.event.as_deref())
            .unwrap_or("message")
            .to_owned();

        let decode_error = |source: serde_json::Error| StreamErrorKind::Decode {
            what: format!("`{event_type}` event"),
            source,
        };
        let known = matches!(
            event_type.as_str(),
            "message_start"
                | "content_block_start"
                | "content_block_delta"
                | "content_block_stop"
                | "message_delta"
                | "message_stop"
                | "ping"
                | "error"
        );
        let data = match parsed {
            Ok(data) => data,
            // The API reports a failure: whatever the data looks like, the
            // stream is over.
            Err(_) if event_type == "error" => Value::String(event.data.clone()),
            Err(source) if known => return Err(decode_error(source)),
            Err(_) => Value::String(event.data.clone()),
        };

        Ok(match event_type.as_str() {
            "message_start" => {
                let MessageStartData { message } =
                    Deserialize::deserialize(data).map_err(decode_error)?;
                if !message.is_object() {
                    return Err(decode_error(serde_json::Error::custom(
                        "`message` is not an object",
                    )));
                }
                Self::MessageStart { message }
            }
            "content_block_start" => {
                let ContentBlockStartData {
                    index,
                    content_block,
                } = Deserialize::deserialize(data).map_err(decode_error)?;
                if !content_block.is_object() {
                    return Err(decode_error(serde_json::Error::custom(
                        "`content_block` is not an object",
                    )));
                }
                Self::ContentBlockStart {
                    index,
                    content_block,
                }
            }
            "content_block_delta" => {
                let ContentBlockDeltaData { index, delta } =
                    Deserialize::deserialize(data).map_err(decode_error)?;
                Self::ContentBlockDelta {
                    index,
                    delta: ContentDelta::from_value(delta).map_err(decode_error)?,
                }
            }
            "content_block_stop" => {
                let ContentBlockStopData { index } =
                    Deserialize::deserialize(data).map_err(decode_error)?;
                Self::ContentBlockStop { index }
            }
            "message_delta" => {
                let MessageDeltaData { delta, usage } =
                    Deserialize::deserialize(data).map_err(decode_error)?;
                Self::MessageDelta {
                    delta: delta.unwrap_or_default(),
                    usage: usage.unwrap_or_default(),
                }
            }
            "message_stop" => Self::MessageStop,
            "ping" => Self::Ping,
            "error" => Self::error(&data, &event.data),
            _ => Self::Unknown {
                event: event_type,
                data,
            },
        })
    }

    /// Reads the documented shape of an `error` event,
    /// `{"type": "error", "error": {"type", "message"}, "request_id"}`.
    /// Anything else is kept as a plain message.
    fn error(data: &Value, raw: &str) -> Self {
        let text = |value: &Value, key: &str| value.get(key)?.as_str().map(str::to_owned);
        let request_id = text(data, "request_id");

        if let Some(error) = data.get("error") {
            if let (Some(error_type), Some(message)) = (text(error, "type"), text(error, "message"))
            {
                return Self::Error {
                    error_type: Some(error_type),
                    message,
                    request_id,
                };
            }
        }
        Self::Error {
            error_type: None,
            message: raw.trim().to_owned(),
            request_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sse(event: &str, data: &str) -> SseEvent {
        SseEvent {
            event: Some(event.to_owned()),
            data: data.to_owned(),
        }
    }

    fn parse(event: &str, data: &str) -> StreamEvent {
        StreamEvent::parse(&sse(event, data)).unwrap()
    }

    fn decode_error(event: &str, data: &str) -> String {
        match StreamEvent::parse(&sse(event, data)) {
            Err(StreamErrorKind::Decode { what, .. }) => what,
            other => panic!("expected a decode error, got {other:?}"),
        }
    }

    fn delta(delta: Value) -> ContentDelta {
        let data = json!({"type": "content_block_delta", "index": 3, "delta": delta});
        match parse("content_block_delta", &data.to_string()) {
            StreamEvent::ContentBlockDelta { index: 3, delta } => delta,
            other => panic!("expected a delta of block 3, got {other:?}"),
        }
    }

    #[test]
    fn message_start_keeps_the_message_as_it_is() {
        let message = json!({
            "id": "msg_1", "type": "message", "role": "assistant", "content": [],
            "model": "claude-opus-5-5", "stop_reason": null, "stop_sequence": null,
            "usage": {"input_tokens": 25, "output_tokens": 1},
            "a_field_added_later": true
        });
        let data = json!({"type": "message_start", "message": message});

        assert_eq!(
            parse("message_start", &data.to_string()),
            StreamEvent::MessageStart { message }
        );
    }

    #[test]
    fn content_block_events_carry_their_index() {
        assert_eq!(
            parse(
                "content_block_start",
                r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"pods","input":{}}}"#
            ),
            StreamEvent::ContentBlockStart {
                index: 1,
                content_block: json!({"type": "tool_use", "id": "toolu_1", "name": "pods", "input": {}}),
            }
        );
        assert_eq!(
            parse(
                "content_block_stop",
                r#"{"type":"content_block_stop","index":1 }"#
            ),
            StreamEvent::ContentBlockStop { index: 1 }
        );
    }

    #[test]
    fn documented_delta_types_are_typed() {
        assert_eq!(
            delta(json!({"type": "text_delta", "text": "ello frien"})),
            ContentDelta::Text("ello frien".to_owned())
        );
        assert_eq!(
            delta(json!({"type": "input_json_delta", "partial_json": "{\"location\": \"San Fra"})),
            ContentDelta::InputJson("{\"location\": \"San Fra".to_owned())
        );
        assert_eq!(
            delta(json!({"type": "thinking_delta", "thinking": ""})),
            ContentDelta::Thinking(String::new())
        );
        assert_eq!(
            delta(json!({"type": "signature_delta", "signature": "EqQBCgIYAhIM"})),
            ContentDelta::Signature("EqQBCgIYAhIM".to_owned())
        );
        assert_eq!(
            delta(json!({"type": "citations_delta", "citation": {"type": "char_location"}})),
            ContentDelta::Citation(json!({"type": "char_location"}))
        );
    }

    #[test]
    fn unknown_delta_types_are_kept_raw() {
        let raw = json!({"type": "hologram_delta", "frames": [4]});
        assert_eq!(delta(raw.clone()), ContentDelta::Other(raw));

        let untyped = json!({"text": "no type"});
        assert_eq!(delta(untyped.clone()), ContentDelta::Other(untyped));
    }

    #[test]
    fn message_delta_carries_the_changes_and_the_cumulative_usage() {
        let event = parse(
            "message_delta",
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},"usage":{"output_tokens":15}}"#,
        );

        let StreamEvent::MessageDelta { delta, usage } = event else {
            panic!("expected a message delta, got {event:?}");
        };
        assert_eq!(delta["stop_reason"], json!("end_turn"));
        assert_eq!(delta["stop_sequence"], json!(null));
        assert_eq!(usage["output_tokens"], json!(15));
    }

    #[test]
    fn message_delta_without_usage_or_delta_is_accepted() {
        let no_usage = parse(
            "message_delta",
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#,
        );
        assert!(
            matches!(&no_usage, StreamEvent::MessageDelta { usage, .. } if usage.is_empty()),
            "{no_usage:?}"
        );

        let null_usage = parse("message_delta", r#"{"type":"message_delta","usage":null}"#);
        assert_eq!(
            null_usage,
            StreamEvent::MessageDelta {
                delta: Map::new(),
                usage: Map::new()
            }
        );
    }

    #[test]
    fn message_stop_and_ping_have_no_payload() {
        assert_eq!(
            parse("message_stop", r#"{"type":"message_stop"}"#),
            StreamEvent::MessageStop
        );
        assert_eq!(parse("ping", r#"{"type": "ping"}"#), StreamEvent::Ping);
    }

    #[test]
    fn error_event_is_read_in_its_documented_shape() {
        assert_eq!(
            parse(
                "error",
                r#"{"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}"#
            ),
            StreamEvent::Error {
                error_type: Some("overloaded_error".to_owned()),
                message: "Overloaded".to_owned(),
                request_id: None,
            }
        );
        assert_eq!(
            parse(
                "error",
                r#"{"type":"error","error":{"type":"api_error","message":"Internal server error"},"request_id":"req_1"}"#
            ),
            StreamEvent::Error {
                error_type: Some("api_error".to_owned()),
                message: "Internal server error".to_owned(),
                request_id: Some("req_1".to_owned()),
            }
        );
    }

    #[test]
    fn error_event_of_any_other_shape_is_still_an_error() {
        for data in [
            " upstream connect error ",
            r#"{"type": "error", "error": "nope"}"#,
        ] {
            assert_eq!(
                parse("error", data),
                StreamEvent::Error {
                    error_type: None,
                    message: data.trim().to_owned(),
                    request_id: None,
                }
            );
        }
    }

    #[test]
    fn type_of_the_data_wins_over_the_event_name() {
        let named_only = SseEvent {
            event: Some("ping".to_owned()),
            data: "{}".to_owned(),
        };
        assert_eq!(StreamEvent::parse(&named_only).unwrap(), StreamEvent::Ping);

        let typed_only = SseEvent {
            event: None,
            data: r#"{"type": "message_stop"}"#.to_owned(),
        };
        assert_eq!(
            StreamEvent::parse(&typed_only).unwrap(),
            StreamEvent::MessageStop
        );

        assert_eq!(
            parse("message_start", r#"{"type": "ping"}"#),
            StreamEvent::Ping
        );
    }

    #[test]
    fn unknown_event_types_never_fail() {
        assert_eq!(
            parse("quantum_state", r#"{"type": "quantum_state", "qubits": 3}"#),
            StreamEvent::Unknown {
                event: "quantum_state".to_owned(),
                data: json!({"type": "quantum_state", "qubits": 3}),
            }
        );
        assert_eq!(
            parse("quantum_state", "not json"),
            StreamEvent::Unknown {
                event: "quantum_state".to_owned(),
                data: json!("not json"),
            }
        );

        let unnamed = SseEvent {
            event: None,
            data: "[1, 2]".to_owned(),
        };
        assert_eq!(
            StreamEvent::parse(&unnamed).unwrap(),
            StreamEvent::Unknown {
                event: "message".to_owned(),
                data: json!([1, 2]),
            }
        );
    }

    #[test]
    fn known_events_with_a_broken_shape_are_decode_errors() {
        assert_eq!(
            decode_error("content_block_delta", r#"{"type":"content_block_del"#),
            "`content_block_delta` event"
        );
        assert_eq!(
            decode_error(
                "content_block_delta",
                r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"x"}}"#
            ),
            "`content_block_delta` event"
        );
        assert_eq!(
            decode_error(
                "content_block_delta",
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta"}}"#
            ),
            "`content_block_delta` event"
        );
        assert_eq!(
            decode_error(
                "content_block_start",
                r#"{"type":"content_block_start","index":0,"content_block":"text"}"#
            ),
            "`content_block_start` event"
        );
        assert_eq!(
            decode_error("message_start", r#"{"type":"message_start","message":[]}"#),
            "`message_start` event"
        );
        assert_eq!(
            decode_error("content_block_stop", r#"{"type":"content_block_stop"}"#),
            "`content_block_stop` event"
        );
    }
}
