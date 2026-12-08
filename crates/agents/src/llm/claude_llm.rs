//! [`Llm`] over the Claude Messages API, for the four models of the roadmap.

use std::fmt;
use std::time::Instant;

use ::claude::{
    Client, Effort, Error as ClaudeError, MessagesRequest, MessagesResponse, NextStep, StopReason,
    StreamError, StreamErrorKind, StreamUpdate, ThinkingConfig, ThinkingDisplay, Usage,
};
use async_trait::async_trait;

use super::error::{LlmError, LlmErrorKind};
use super::turn::{CallUsage, LiveSink, Refusal, Step, TextKind, TokenUsage, Turn, TurnRequest};
use super::Llm;

/// A Claude model a side can be played with.
///
/// The list is the roadmap's. A model is added here once someone has read
/// what its API accepts: the adapter relies on every model of the list
/// taking adaptive thinking with a summarized display, and tools with the
/// default (`auto`) tool choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClaudeModel {
    /// `claude-opus-5-5`.
    Opus55,
    /// `claude-sonnet-5-5`.
    Sonnet55,
    /// `claude-haiku-5-5`.
    Haiku55,
    /// `claude-fable-5-2`.
    Fable52,
}

impl ClaudeModel {
    /// Every model, in the order of the roadmap.
    pub const ALL: [Self; 4] = [Self::Opus55, Self::Sonnet55, Self::Haiku55, Self::Fable52];

    /// The identifier the API knows the model by.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Opus55 => "claude-opus-5-5",
            Self::Sonnet55 => "claude-sonnet-5-5",
            Self::Haiku55 => "claude-haiku-5-5",
            Self::Fable52 => "claude-fable-5-2",
        }
    }

    /// The model with this identifier, `None` when it is not one of the
    /// list. The identifier must match exactly.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|model| model.id() == id)
    }

    /// Whether the model writes progress updates that
    /// [`ThinkingDisplay::Updates`] can return. The API documentation lists
    /// `claude-opus-5-5`, `claude-sonnet-5-5` and `claude-fable-5-2`, and
    /// not `claude-haiku-5-5`.
    #[must_use]
    pub const fn supports_progress_updates(self) -> bool {
        !matches!(self, Self::Haiku55)
    }
}

impl fmt::Display for ClaudeModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// What the adapter sets on every request of a model.
///
/// They are fixed when the side is set up and hold for every request:
/// changing the effort in the middle of a conversation would invalidate the
/// prompt cache of its messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaudeOptions {
    /// Upper bound on the tokens of one answer, thinking included. Default:
    /// [`ClaudeOptions::DEFAULT_MAX_TOKENS`].
    pub max_tokens: u32,
    /// How much the model works on an answer. `None` leaves the model's
    /// default, which is not the same on every model: set it to compare
    /// models on equal terms.
    pub effort: Option<Effort>,
    /// What spectators can read of the model's thinking. Default:
    /// [`ThinkingDisplay::Summarized`], which every model of the list
    /// accepts. [`ThinkingDisplay::Updates`] is a beta that only the models
    /// of [`ClaudeModel::supports_progress_updates`] take: on the others the
    /// adapter sends `Summarized` instead. [`ThinkingDisplay::Omitted`]
    /// leaves spectators with nothing to read between two tool calls.
    pub thinking_display: ThinkingDisplay,
}

impl ClaudeOptions {
    /// Default of [`ClaudeOptions::max_tokens`]. An agent turn is some
    /// thinking and a tool call or a short answer: the bound is far above
    /// what such a turn needs, and caps what one runaway answer costs in
    /// credits and in time on the round's clock. An answer cut by it comes
    /// back as [`Step::Truncated`]; the reliability check (M4-14) tells
    /// whether a model needs more.
    pub const DEFAULT_MAX_TOKENS: u32 = 16_000;
}

impl Default for ClaudeOptions {
    fn default() -> Self {
        Self {
            max_tokens: Self::DEFAULT_MAX_TOKENS,
            effort: None,
            thinking_display: ThinkingDisplay::Summarized,
        }
    }
}

/// A Claude model behind the [`Llm`] trait.
///
/// Every turn is one streamed request to the Messages API. What the API
/// requires of a conversation and a loop could get wrong is decided here,
/// once:
///
/// | Rule of the API | How the adapter follows it |
/// | --- | --- |
/// | The history is replayed as it was received, signed `thinking` blocks and unknown blocks included | The messages of the request are sent as they are; the assistant turn it returns is the content of the response, untouched |
/// | A truncated or refused response is never sent back | [`Turn::new`] returns no assistant turn for them |
/// | `system` and `tools` are the same on every request | They come from the [`TurnRequest`], which a [`Conversation`](super::Conversation) never changes |
/// | A forced tool choice is rejected by three of the four models | The request never carries a `tool_choice`: the API then lets the model decide |
/// | Sampling parameters are rejected | The trait has none; [`ClaudeOptions::effort`] is the setting that exists |
/// | Thinking cannot be turned off on these models | Adaptive thinking is always requested, with a display |
/// | Text between two tool calls arrives as `thinking` | It is forwarded as [`TextKind::Reasoning`] |
///
/// No fallback model is configured: a side is played by the model it was
/// given, so that results and costs are those of that model. A refusal is
/// returned as [`Step::Refused`].
///
/// Failures before the model starts to answer are retried by the client, as
/// its retry policy says. Once text may have been shown, nothing is retried
/// here: the error tells whether text was emitted.
#[derive(Debug, Clone)]
pub struct ClaudeLlm {
    client: Client,
    model: ClaudeModel,
    options: ClaudeOptions,
}

impl ClaudeLlm {
    /// The model behind `client`, with the default options.
    #[must_use]
    pub fn new(client: Client, model: ClaudeModel) -> Self {
        Self {
            client,
            model,
            options: ClaudeOptions::default(),
        }
    }

    /// Replaces the options.
    #[must_use]
    pub fn with_options(mut self, options: ClaudeOptions) -> Self {
        self.options = options;
        self
    }

    /// The model.
    #[must_use]
    pub fn claude_model(&self) -> ClaudeModel {
        self.model
    }

    /// The options.
    #[must_use]
    pub fn options(&self) -> ClaudeOptions {
        self.options
    }

    /// The request the adapter sends for a turn.
    #[must_use]
    pub fn messages_request(&self, turn: TurnRequest<'_>) -> MessagesRequest {
        let display = match self.options.thinking_display {
            ThinkingDisplay::Updates if !self.model.supports_progress_updates() => {
                ThinkingDisplay::Summarized
            }
            display => display,
        };
        let mut request = MessagesRequest::new(
            self.model.id(),
            self.options.max_tokens,
            turn.messages.to_vec(),
        )
        .thinking(ThinkingConfig::adaptive().display(display))
        .tools(turn.tools.iter().cloned());
        if !turn.system.is_empty() {
            request = request.system(turn.system);
        }
        if let Some(effort) = self.options.effort {
            request = request.effort(effort);
        }
        request
    }

    fn usage(&self, tokens: Option<Usage>, started: Instant) -> CallUsage {
        CallUsage {
            model: self.model.id().to_owned(),
            tokens: tokens.map(token_usage),
            duration: started.elapsed(),
        }
    }
}

#[async_trait]
impl Llm for ClaudeLlm {
    fn model(&self) -> &str {
        self.model.id()
    }

    async fn turn(
        &self,
        request: TurnRequest<'_>,
        live: &mut dyn LiveSink,
    ) -> Result<Turn, LlmError> {
        let started = Instant::now();
        let request = self.messages_request(request);

        let mut stream = match self.client.stream_message(&request).await {
            Ok(stream) => stream,
            Err(error) => {
                let sent = error.attempts() > 0;
                let failure = request_error(error);
                return Err(if sent {
                    failure.with_usage(self.usage(None, started))
                } else {
                    failure
                });
            }
        };

        let mut emitted = false;
        loop {
            match stream.next().await {
                Ok(Some(StreamUpdate::Text { text, .. })) => {
                    emitted = true;
                    live.text(TextKind::Answer, &text);
                }
                Ok(Some(StreamUpdate::Thinking { text, .. })) => {
                    emitted = true;
                    live.text(TextKind::Reasoning, &text);
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(error) => {
                    let tokens = error.partial().usage;
                    return Err(stream_error(error)
                        .with_usage(self.usage(tokens, started))
                        .with_live_text_emitted(emitted));
                }
            }
        }
        let response = match stream.finish().await {
            Ok(response) => response,
            Err(error) => {
                let tokens = error.partial().usage;
                return Err(stream_error(error)
                    .with_usage(self.usage(tokens, started))
                    .with_live_text_emitted(emitted));
            }
        };

        let usage = self.usage(Some(response.usage), started);
        match step(&response) {
            Ok(step) => Ok(Turn::new(step, response.content, usage)),
            Err(message) => Err(LlmError::new(LlmErrorKind::InvalidResponse, message)
                .with_usage(usage)
                .with_live_text_emitted(emitted)),
        }
    }
}

/// What a response asks of the caller, or why it cannot be used as a turn.
fn step(response: &MessagesResponse) -> Result<Step, String> {
    let stop_reason = || {
        response
            .stop_reason
            .as_ref()
            .map_or("none", StopReason::as_str)
            .to_owned()
    };
    match response.next_step() {
        NextStep::RunTools(calls) => Ok(Step::RunTools(calls.into_iter().cloned().collect())),
        NextStep::Finished { .. } => Ok(Step::Finished {
            text: response.text(),
        }),
        NextStep::Truncated {
            limit,
            in_tool_call,
        } => Ok(Step::Truncated {
            limit,
            in_tool_call,
        }),
        NextStep::Refused { details } => Ok(Step::Refused(Refusal {
            category: details.and_then(|details| details.category.clone()),
            explanation: details.and_then(|details| details.explanation.clone()),
        })),
        // Only server-side tools pause a turn, and the agents declare none.
        NextStep::Resume => Err(
            "the response paused its turn (`pause_turn`), which the agents never ask for"
                .to_owned(),
        ),
        _ => Err(format!(
            "the response cannot be used as a turn (stop reason: {})",
            stop_reason()
        )),
    }
}

fn token_usage(usage: Usage) -> TokenUsage {
    TokenUsage {
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        cache_creation_input_tokens: usage.cache_creation_input_tokens,
        cache_read_input_tokens: usage.cache_read_input_tokens,
    }
}

/// Whether the error code of a 429 says that the account cannot spend more.
fn is_spend_limit(error_code: Option<&str>) -> bool {
    error_code.is_some_and(|code| code.contains("spend_limit"))
}

/// A request that failed before the model started to answer.
fn request_error(error: ClaudeError) -> LlmError {
    let status = error.status();
    let kind = match &error {
        ClaudeError::Config(_) | ClaudeError::Encode(_) => LlmErrorKind::Config,
        ClaudeError::RateLimited { error_code, .. } if is_spend_limit(error_code.as_deref()) => {
            LlmErrorKind::QuotaExhausted
        }
        ClaudeError::RateLimited { .. } | ClaudeError::Transport { .. } => {
            LlmErrorKind::Unavailable
        }
        ClaudeError::Api { status, .. } if *status >= 500 => LlmErrorKind::Unavailable,
        ClaudeError::Api { .. } => LlmErrorKind::Rejected,
        ClaudeError::Stream { source, .. } => stream_kind(source.kind()),
        _ => LlmErrorKind::InvalidResponse,
    };
    let message = match &error {
        ClaudeError::Stream { source, .. } => source.to_string(),
        other => other.to_string(),
    };
    let failure = LlmError::new(kind, message).with_source(error);
    match status {
        Some(status) => failure.with_status(status),
        None => failure,
    }
}

/// A stream that failed after the model started to answer.
fn stream_error(error: StreamError) -> LlmError {
    LlmError::new(stream_kind(error.kind()), error.to_string()).with_source(error)
}

fn stream_kind(kind: &StreamErrorKind) -> LlmErrorKind {
    match kind {
        StreamErrorKind::Api { .. } if kind.is_transient() => LlmErrorKind::Unavailable,
        StreamErrorKind::Api { .. } => LlmErrorKind::Rejected,
        _ if kind.is_transient() => LlmErrorKind::Unavailable,
        _ => LlmErrorKind::InvalidResponse,
    }
}

#[cfg(test)]
mod tests {
    use ::claude::{Message, ToolDefinition, DEFAULT_BASE_URL};
    use serde_json::{json, Value};

    use super::*;

    fn llm(model: ClaudeModel) -> ClaudeLlm {
        let client = Client::new(DEFAULT_BASE_URL, "sk-ant-test-0123456789").unwrap();
        ClaudeLlm::new(client, model)
    }

    fn tools() -> Vec<ToolDefinition> {
        vec![ToolDefinition::new(
            "logs",
            "Returns the last log lines of a service.",
            json!({"type": "object"}),
        )]
    }

    fn body(llm: &ClaudeLlm, system: &str, tools: &[ToolDefinition]) -> Value {
        let messages = [Message::user("The error rate is rising.")];
        serde_json::to_value(llm.messages_request(TurnRequest {
            system,
            tools,
            messages: &messages,
        }))
        .unwrap()
    }

    #[test]
    fn the_four_models_of_the_roadmap_have_their_identifiers() {
        let ids: Vec<_> = ClaudeModel::ALL.iter().map(|model| model.id()).collect();
        assert_eq!(
            ids,
            [
                "claude-opus-5-5",
                "claude-sonnet-5-5",
                "claude-haiku-5-5",
                "claude-fable-5-2"
            ]
        );
        for model in ClaudeModel::ALL {
            assert_eq!(ClaudeModel::from_id(model.id()), Some(model));
            assert_eq!(model.to_string(), model.id());
        }
        assert_eq!(ClaudeModel::from_id("claude-opus-5"), None);
        assert_eq!(ClaudeModel::from_id("Claude-Opus-5-5"), None);
        assert_eq!(ClaudeModel::from_id(""), None);
    }

    #[test]
    fn only_haiku_writes_no_progress_updates() {
        let without: Vec<_> = ClaudeModel::ALL
            .into_iter()
            .filter(|model| !model.supports_progress_updates())
            .collect();
        assert_eq!(without, [ClaudeModel::Haiku55]);
    }

    #[test]
    fn a_request_carries_what_every_model_accepts_and_nothing_else() {
        for model in ClaudeModel::ALL {
            let llm = llm(model);
            assert_eq!(llm.model(), model.id());
            assert_eq!(llm.claude_model(), model);

            assert_eq!(
                body(&llm, "You are on call.", &tools()),
                json!({
                    "model": model.id(),
                    "max_tokens": 16_000,
                    "system": "You are on call.",
                    "messages": [{
                        "role": "user",
                        "content": [{"type": "text", "text": "The error rate is rising."}]
                    }],
                    "thinking": {"type": "adaptive", "display": "summarized"},
                    "tools": [{
                        "name": "logs",
                        "description": "Returns the last log lines of a service.",
                        "input_schema": {"type": "object"}
                    }]
                }),
                "{model}"
            );
        }
    }

    #[test]
    fn a_request_never_forces_a_tool_or_sets_sampling() {
        for model in ClaudeModel::ALL {
            let body = body(&llm(model), "", &tools());
            let fields = body.as_object().unwrap();
            for absent in [
                "tool_choice",
                "temperature",
                "top_p",
                "top_k",
                "stop_sequences",
                "system",
                "output_config",
            ] {
                assert!(!fields.contains_key(absent), "{model}: {absent} was sent");
            }
        }
    }

    #[test]
    fn a_model_without_tools_sends_no_tools_field() {
        let body = body(&llm(ClaudeModel::Sonnet55), "You are Red.", &[]);
        assert!(!body.as_object().unwrap().contains_key("tools"));
    }

    #[test]
    fn the_options_set_the_output_limit_the_effort_and_the_display() {
        let options = ClaudeOptions {
            max_tokens: 4096,
            effort: Some(Effort::Low),
            thinking_display: ThinkingDisplay::Updates,
        };
        let llm = llm(ClaudeModel::Opus55).with_options(options);
        assert_eq!(llm.options(), options);

        let body = body(&llm, "", &[]);
        assert_eq!(body["max_tokens"], json!(4096));
        assert_eq!(body["output_config"], json!({"effort": "low"}));
        assert_eq!(
            body["thinking"],
            json!({"type": "adaptive", "display": "updates"})
        );
    }

    #[test]
    fn progress_updates_fall_back_to_a_summary_where_the_model_has_none() {
        let options = ClaudeOptions {
            thinking_display: ThinkingDisplay::Updates,
            ..ClaudeOptions::default()
        };
        for model in ClaudeModel::ALL {
            let body = body(&llm(model).with_options(options), "", &[]);
            let expected = if model.supports_progress_updates() {
                "updates"
            } else {
                "summarized"
            };
            assert_eq!(body["thinking"]["display"], json!(expected), "{model}");
        }
    }

    #[test]
    fn spend_limits_are_told_apart_from_rate_limits() {
        assert!(is_spend_limit(Some("enforced_spend_limit_reached")));
        assert!(is_spend_limit(Some("contract_spend_limit_reached")));
        assert!(!is_spend_limit(Some("ramp_limit_exceeded")));
        assert!(!is_spend_limit(None));
    }

    #[test]
    fn a_configuration_error_is_not_a_call() {
        let error = Client::new("ftp://example.invalid", "key").unwrap_err();
        let failure = request_error(error);

        assert_eq!(failure.kind(), LlmErrorKind::Config);
        assert_eq!(failure.usage(), None);
        assert_eq!(failure.status(), None);
    }
}
