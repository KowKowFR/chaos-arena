//! [`Llm`] over the Claude Messages API, for the four models of the roadmap.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use ::claude::{
    CacheControl, Client, Effort, Error as ClaudeError, MessagesRequest, MessagesResponse,
    NextStep, StopReason, StreamError, StreamErrorKind, StreamUpdate, TextBlock, ThinkingConfig,
    ThinkingDisplay, Usage,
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
    /// Another Claude model, by its identifier: one the API offers that is
    /// not in this list, such as a model released after this build. The
    /// referee adds such models to its catalogue when the agents discover
    /// them (`model_discovery`), so a tournament can name one.
    Discovered(&'static str),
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
            Self::Discovered(id) => id,
        }
    }

    /// The model with this identifier: one of the list when it matches one
    /// exactly, else [`ClaudeModel::Discovered`] for an identifier shaped
    /// like a Claude model's ([`is_claude_model_id`]), else `None`.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|model| model.id() == id)
            .or_else(|| is_claude_model_id(id).then(|| Self::Discovered(intern(id))))
    }

    /// Whether the model writes progress updates that
    /// [`ThinkingDisplay::Updates`] can return. The API documentation lists
    /// `claude-opus-5-5`, `claude-sonnet-5-5` and `claude-fable-5-2`, and
    /// not `claude-haiku-5-5`.
    #[must_use]
    pub fn supports_progress_updates(self) -> bool {
        match self {
            Self::Haiku55 => false,
            // A newer model of the Haiku family is assumed to be like this
            // one; any other is assumed to write them.
            Self::Discovered(id) => !id.contains("haiku"),
            _ => true,
        }
    }
}

/// The longest identifier [`ClaudeModel::from_id`] takes for a model not
/// in the list.
const MAX_DISCOVERED_ID: usize = 200;

/// Whether `id` is shaped like the identifier of a Claude model: `claude-`
/// then lowercase letters, digits, `-` and `.`, at most
/// [`MAX_DISCOVERED_ID`] bytes.
#[must_use]
pub fn is_claude_model_id(id: &str) -> bool {
    id.len() <= MAX_DISCOVERED_ID
        && id.strip_prefix("claude-").is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        })
}

/// The identifier of a discovered model, kept for the life of the process:
/// each distinct identifier is stored once, so a model played round after
/// round costs nothing more. Identifiers are bounded by the catalogue the
/// referee accepts.
fn intern(id: &str) -> &'static str {
    static IDS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut ids = IDS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = ids.get(id) {
        return known;
    }
    let leaked: &'static str = Box::leak(id.to_owned().into_boxed_str());
    ids.insert(leaked);
    leaked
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
    /// Whether the requests use the prompt cache. Default: `true`.
    ///
    /// Each request then carries two cache breakpoints with the five-minute
    /// duration ([`CacheControl::ephemeral`]):
    ///
    /// - one on the system prompt, or on the last tool when there is no
    ///   system prompt. The tools come first in what the API caches, then the
    ///   system prompt. When both are the same bytes from one conversation to
    ///   the next, as Blue's are in every round, the first request of a
    ///   conversation reads them if the side's previous request started less
    ///   than five minutes earlier. Red's tool is bounded by the briefing of
    ///   the round, so its prefix is new in every round.
    /// - the automatic one of the API, on the last block of the request. The
    ///   history only grows, so each request reads what the previous one of
    ///   the conversation wrote and writes the turns added since.
    ///
    /// A cache write costs 1.25 times the input price and a read 0.025 to
    /// 0.1 times, which the price table of the agents
    /// ([`PriceTable`](crate::usage::PriceTable)) holds. The one-hour
    /// duration, whose writes cost twice the input price, is never used.
    pub prompt_cache: bool,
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
            prompt_cache: true,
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
/// | The prompt cache reads a prefix only if it is byte for byte the same | The request is built from the [`TurnRequest`] and the options alone, deterministically; the cache breakpoints sit at the end of the system prompt and at the end of the request, never inside the history ([`ClaudeOptions::prompt_cache`]) |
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
    ///
    /// The same turn always gives the same request, and the request of the
    /// next turn of a conversation starts with the same bytes: the tools,
    /// the system prompt and the history are copied as they are, and the
    /// cache breakpoints of [`ClaudeOptions::prompt_cache`] are on the system
    /// prompt (or the last tool) and on the request itself, never on a turn.
    #[must_use]
    pub fn messages_request(&self, turn: TurnRequest<'_>) -> MessagesRequest {
        let display = match self.options.thinking_display {
            ThinkingDisplay::Updates if !self.model.supports_progress_updates() => {
                ThinkingDisplay::Summarized
            }
            display => display,
        };
        let breakpoint = self.options.prompt_cache.then(CacheControl::ephemeral);
        let mut tools = turn.tools.to_vec();
        let mut request = MessagesRequest::new(
            self.model.id(),
            self.options.max_tokens,
            turn.messages.to_vec(),
        )
        .thinking(ThinkingConfig::adaptive().display(display));
        match breakpoint {
            // The end of what is the same in every round: the tools, then
            // the system prompt.
            Some(breakpoint) if !turn.system.is_empty() => {
                request =
                    request.system(vec![TextBlock::new(turn.system).cache_control(breakpoint)]);
            }
            Some(breakpoint) => {
                if let Some(last) = tools.last_mut() {
                    last.cache_control = Some(breakpoint);
                }
            }
            None if !turn.system.is_empty() => request = request.system(turn.system),
            None => {}
        }
        request = request.tools(tools);
        if let Some(effort) = self.options.effort {
            request = request.effort(effort);
        }
        if let Some(breakpoint) = breakpoint {
            // The API puts it on the last block of the request, so that it
            // follows the conversation as it grows.
            request = request.cache_control(breakpoint);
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

    #[test]
    fn a_claude_model_not_in_the_list_is_discovered() {
        let model = ClaudeModel::from_id("claude-opus-6-0").unwrap();
        assert_eq!(model, ClaudeModel::Discovered("claude-opus-6-0"));
        assert_eq!(model.id(), "claude-opus-6-0");
        assert_eq!(model.to_string(), "claude-opus-6-0");
        // The same identifier is stored once.
        let again = ClaudeModel::from_id("claude-opus-6-0").unwrap();
        assert!(std::ptr::eq(model.id(), again.id()));
        // A known identifier stays the known model.
        assert_eq!(
            ClaudeModel::from_id("claude-haiku-5-5"),
            Some(ClaudeModel::Haiku55)
        );
    }

    #[test]
    fn only_identifiers_shaped_like_a_claude_model_are_taken() {
        assert!(is_claude_model_id("claude-sonnet-6-1"));
        assert!(is_claude_model_id("claude-haiku-5-5.1"));
        for id in [
            "llama3.3",
            "claude-",
            "CLAUDE-OPUS-6",
            "claude-opus 6",
            "claude-opus-6\n",
        ] {
            assert!(!is_claude_model_id(id), "{id}");
            assert_eq!(ClaudeModel::from_id(id), None, "{id}");
        }
        assert!(!is_claude_model_id(&format!("claude-{}", "a".repeat(200))));
    }

    #[test]
    fn a_discovered_haiku_is_assumed_to_write_no_progress_updates() {
        assert!(!ClaudeModel::from_id("claude-haiku-6-0")
            .unwrap()
            .supports_progress_updates());
        assert!(ClaudeModel::from_id("claude-opus-6-0")
            .unwrap()
            .supports_progress_updates());
    }

    use ::claude::{ContentBlock, Message, Role, ToolDefinition, ToolUseBlock, DEFAULT_BASE_URL};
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
        assert_eq!(
            ClaudeModel::from_id("claude-opus-5"),
            Some(ClaudeModel::Discovered("claude-opus-5"))
        );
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
                    "system": [{
                        "type": "text",
                        "text": "You are on call.",
                        "cache_control": {"type": "ephemeral"}
                    }],
                    "messages": [{
                        "role": "user",
                        "content": [{"type": "text", "text": "The error rate is rising."}]
                    }],
                    "thinking": {"type": "adaptive", "display": "summarized"},
                    "tools": [{
                        "name": "logs",
                        "description": "Returns the last log lines of a service.",
                        "input_schema": {"type": "object"}
                    }],
                    "cache_control": {"type": "ephemeral"}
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
    fn the_options_set_the_output_limit_the_effort_the_display_and_the_cache() {
        let options = ClaudeOptions {
            max_tokens: 4096,
            effort: Some(Effort::Low),
            thinking_display: ThinkingDisplay::Updates,
            prompt_cache: false,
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
        assert!(breakpoints(&body).is_empty(), "{body}");
    }

    /// Where the request has cache breakpoints, as JSON pointers, the keys
    /// of an object in sorted order.
    fn breakpoints(body: &Value) -> Vec<String> {
        fn walk(value: &Value, at: &str, found: &mut Vec<String>) {
            match value {
                Value::Object(fields) => {
                    for (key, value) in fields {
                        let path = format!("{at}/{key}");
                        if key == "cache_control" {
                            found.push(path.clone());
                        }
                        walk(value, &path, found);
                    }
                }
                Value::Array(items) => {
                    for (index, item) in items.iter().enumerate() {
                        walk(item, &format!("{at}/{index}"), found);
                    }
                }
                _ => {}
            }
        }
        let mut found = Vec::new();
        walk(body, "", &mut found);
        found
    }

    /// The requests of a conversation that called `logs` twice: the first
    /// request, then each later one with the turns the model and the tools
    /// added.
    fn conversation(
        llm: &ClaudeLlm,
        system: &str,
        tools: &[ToolDefinition],
    ) -> Vec<MessagesRequest> {
        let reasoning = |signature: &str| {
            ContentBlock::Other(json!({"type": "thinking", "thinking": "", "signature": signature}))
        };
        let mut messages = vec![Message::user("The error rate is rising.")];
        let mut requests = Vec::new();
        for (id, output) in [("toolu_1", "timeout x14"), ("toolu_2", "packet loss 30%")] {
            requests.push(llm.messages_request(TurnRequest {
                system,
                tools,
                messages: &messages,
            }));
            let call = ToolUseBlock::new(id, "logs", json!({"service": "notifier", "lines": 20}));
            messages.push(Message::new(
                Role::Assistant,
                vec![reasoning(id), call.clone().into()],
            ));
            messages.push(Message::new(Role::User, vec![call.result(output).into()]));
        }
        requests.push(llm.messages_request(TurnRequest {
            system,
            tools,
            messages: &messages,
        }));
        requests
    }

    #[test]
    fn the_breakpoints_end_the_system_prompt_and_the_request_and_nothing_else() {
        for model in ClaudeModel::ALL {
            for request in conversation(&llm(model), "You are on call.", &tools()) {
                let body = serde_json::to_value(&request).unwrap();
                // The system prompt closes what is the same in every round,
                // the tools before it included; the automatic breakpoint is
                // the API's, on the last block of the request.
                assert_eq!(
                    breakpoints(&body),
                    ["/cache_control", "/system/0/cache_control"],
                    "{model}"
                );
                assert_eq!(body["cache_control"], json!({"type": "ephemeral"}));
                assert_eq!(
                    body["system"][0]["cache_control"],
                    json!({"type": "ephemeral"})
                );
            }
        }
    }

    #[test]
    fn without_a_system_prompt_the_breakpoint_ends_the_tools() {
        let llm = llm(ClaudeModel::Sonnet55);
        let mut tools = tools();
        tools.push(ToolDefinition::new(
            "pods",
            "Lists the pods.",
            json!({"type": "object"}),
        ));

        let with_tools = body(&llm, "", &tools);
        assert_eq!(
            breakpoints(&with_tools),
            ["/cache_control", "/tools/1/cache_control"]
        );
        assert!(!with_tools.as_object().unwrap().contains_key("system"));

        // Neither a system prompt nor tools: the automatic breakpoint alone.
        assert_eq!(breakpoints(&body(&llm, "", &[])), ["/cache_control"]);
    }

    #[test]
    fn without_the_cache_the_request_has_no_breakpoint() {
        let llm = llm(ClaudeModel::Opus55).with_options(ClaudeOptions {
            prompt_cache: false,
            ..ClaudeOptions::default()
        });

        for request in conversation(&llm, "You are on call.", &tools()) {
            let body = serde_json::to_value(&request).unwrap();
            assert!(breakpoints(&body).is_empty(), "{body}");
            assert_eq!(body["system"], json!("You are on call."));
        }
        assert!(breakpoints(&body(&llm, "", &tools())).is_empty());
    }

    #[test]
    fn each_request_starts_with_the_bytes_of_the_one_before() {
        for prompt_cache in [true, false] {
            let llm = llm(ClaudeModel::Opus55).with_options(ClaudeOptions {
                effort: Some(Effort::High),
                prompt_cache,
                ..ClaudeOptions::default()
            });
            let requests = conversation(&llm, "You are on call.", &tools());
            assert_eq!(requests.len(), 3);

            for pair in requests.windows(2) {
                let (before, after) = (&pair[0], &pair[1]);
                // Everything but the history is the same bytes: the tools,
                // the system prompt and every setting the cache keys on.
                let settings = |request: &MessagesRequest| {
                    let mut request = request.clone();
                    request.messages.clear();
                    serde_json::to_string(&request).unwrap()
                };
                assert_eq!(settings(before), settings(after));
                // The body of the earlier request, up to the end of its
                // history, opens the later one byte for byte: nothing was
                // rewritten, and no breakpoint moved inside the history.
                let body = serde_json::to_string(before).unwrap();
                let history = serde_json::to_string(&before.messages).unwrap();
                let open = format!("\"messages\":{}", history.strip_suffix(']').unwrap());
                let cut = body.find(&open).unwrap() + open.len();
                let next = serde_json::to_string(after).unwrap();
                assert!(next.starts_with(&body[..cut]), "{body}\n{next}");
                assert!(next.len() > body.len());
            }
        }
    }

    #[test]
    fn the_cache_counts_of_a_response_are_those_of_the_call() {
        let usage: Usage = serde_json::from_value(json!({
            "input_tokens": 3,
            "output_tokens": 240,
            "cache_creation_input_tokens": 816,
            "cache_read_input_tokens": 12_480,
            "cache_creation": {"ephemeral_5m_input_tokens": 816, "ephemeral_1h_input_tokens": 0}
        }))
        .unwrap();

        assert_eq!(
            token_usage(usage),
            TokenUsage {
                input_tokens: 3,
                output_tokens: 240,
                cache_creation_input_tokens: 816,
                cache_read_input_tokens: 12_480,
            }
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
