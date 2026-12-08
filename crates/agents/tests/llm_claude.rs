//! `ClaudeLlm` against a local fake of `POST /v1/messages`.
//!
//! The streams served here are the fixtures of the `claude` crate
//! (`crates/claude/tests/fixtures/*.sse`), which are transcribed from the API
//! documentation and are not recordings: the project has no API key yet.
//! Two streams are added in `tests/fixtures/claude/`, written in the same way
//! from the non-streamed fixtures of that crate: a refusal and a paused turn.
//! How the API streams a refusal is an assumption (`stop_details` in the
//! `message_delta` event).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use agents::llm::{
    select, Baseline, ClaudeLlm, ClaudeModel, ClaudeOptions, Conversation, Effort, LiveText, Llm,
    LlmConfig, LlmErrorKind, Message, NoLiveText, Selected, Step, TextKind, ThinkingDisplay,
    TokenUsage, ToolDefinition, Truncation, TurnRequest,
};
use agents::usage::PriceTable;
use claude::{Client, RetryPolicy};
use common::read_api::TournamentConfig;
use common::{RoundId, Side};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const API_KEY: &str = "sk-ant-test-0123456789";

const STREAM_TOOL_USE: &str = include_str!("../../claude/tests/fixtures/stream_tool_use.sse");
const STREAM_TOOL_FINAL: &str = include_str!("../../claude/tests/fixtures/stream_tool_final.sse");
const STREAM_UPDATES: &str =
    include_str!("../../claude/tests/fixtures/stream_thinking_updates.sse");
const STREAM_MAX_TOKENS: &str =
    include_str!("../../claude/tests/fixtures/stream_max_tokens_tool_use.sse");
const STREAM_ERROR_MIDWAY: &str =
    include_str!("../../claude/tests/fixtures/stream_error_midway.sse");
const STREAM_CUT: &str = include_str!("../../claude/tests/fixtures/stream_cut.sse");
const STREAM_REFUSAL: &str = include_str!("fixtures/claude/stream_refusal.sse");
const STREAM_PAUSE_TURN: &str = include_str!("fixtures/claude/stream_pause_turn.sse");

const MESSAGE_TOOL_USE: &str = include_str!("../../claude/tests/fixtures/message_tool_use.json");
const ERROR_AUTHENTICATION: &str =
    include_str!("../../claude/tests/fixtures/error_authentication.json");
const ERROR_INVALID_REQUEST: &str =
    include_str!("../../claude/tests/fixtures/error_invalid_request.json");
const ERROR_OVERLOADED: &str = include_str!("../../claude/tests/fixtures/error_overloaded.json");
const ERROR_RATE_LIMIT: &str = include_str!("../../claude/tests/fixtures/error_rate_limit.json");
const ERROR_SPEND_LIMIT: &str = include_str!("../../claude/tests/fixtures/error_spend_limit.json");

const SYSTEM: &str = "You answer questions about the weather with your tools.";
const QUESTION: &str = "What is the weather in Paris?";

/// A model on the fake server that never waits between attempts.
fn llm(server: &MockServer, model: ClaudeModel, max_attempts: u32) -> ClaudeLlm {
    let policy = RetryPolicy {
        max_attempts,
        initial_backoff: Duration::from_millis(1),
        max_backoff: Duration::from_millis(2),
        ..RetryPolicy::default()
    };
    let client = Client::builder(server.uri(), API_KEY)
        .retry_policy(policy)
        .build()
        .unwrap();
    ClaudeLlm::new(client, model)
}

fn weather_tools() -> Vec<ToolDefinition> {
    vec![ToolDefinition::new(
        "get_weather",
        "Get current weather for a location",
        json!({
            "type": "object",
            "properties": {
                "location": {"type": "string", "description": "City name"}
            },
            "required": ["location"]
        }),
    )]
}

fn conversation() -> Conversation {
    Conversation::new(SYSTEM, weather_tools(), QUESTION)
}

fn sse(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
}

fn error(status: u16, body: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_raw(body, "application/json")
}

/// Serves `responses` in order, one request each.
async fn serve_in_order(server: &MockServer, responses: Vec<ResponseTemplate>) {
    for response in responses {
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(response)
            .up_to_n_times(1)
            .expect(1)
            .mount(server)
            .await;
    }
}

/// A server that answers every request with `response`.
async fn serving(response: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(response)
        .mount(&server)
        .await;
    server
}

/// The JSON bodies the server received, in order.
async fn sent_bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

fn joined(live: &[LiveText], kind: TextKind) -> String {
    live.iter()
        .filter(|piece| piece.kind == kind)
        .map(|piece| piece.text.as_str())
        .collect()
}

#[tokio::test]
async fn a_streamed_two_step_tool_turn_goes_through_the_trait() {
    let server = MockServer::start().await;
    serve_in_order(&server, vec![sse(STREAM_TOOL_USE), sse(STREAM_TOOL_FINAL)]).await;
    let llm: Box<dyn Llm> = Box::new(llm(&server, ClaudeModel::Sonnet55, 1));
    let mut conversation = conversation();
    let mut live: Vec<LiveText> = Vec::new();

    // Step 1: the model asks for the tool.
    let first = conversation.turn(&llm, &mut live).await.unwrap();
    let Step::RunTools(calls) = &first.step else {
        panic!("expected tool calls, got {:?}", first.step);
    };
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].id, "toolu_abc123");
    assert_eq!(calls[0].name, "get_weather");
    assert_eq!(calls[0].input, json!({"location": "Paris"}));
    // The text was forwarded while it arrived, piece by piece.
    let pieces: Vec<_> = live.iter().map(|piece| piece.text.as_str()).collect();
    assert_eq!(pieces, ["Let", " me check", " the weather", "."]);
    assert!(live.iter().all(|piece| piece.kind == TextKind::Answer));
    // The usage is the one of the call, under the configured model id.
    assert_eq!(first.usage.model, "claude-sonnet-5-5");
    assert_eq!(
        first.usage.tokens,
        Some(TokenUsage {
            input_tokens: 412,
            output_tokens: 87,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 0,
        })
    );
    assert!(first.usage.duration > Duration::ZERO);

    // Step 2: the result goes back and the model answers.
    conversation
        .answer_tools([calls[0].result("72°F and sunny")])
        .unwrap();
    live.clear();
    let second = conversation.turn(&llm, &mut live).await.unwrap();
    assert_eq!(
        second.step,
        Step::Finished {
            text: "It is 72°F and sunny in Paris right now.".to_owned()
        }
    );
    assert_eq!(
        joined(&live, TextKind::Answer),
        "It is 72°F and sunny in Paris right now."
    );
    assert_eq!(
        second.usage.tokens.map(|tokens| tokens.input_tokens),
        Some(521)
    );
    assert_eq!(conversation.messages().len(), 4);

    let bodies = sent_bodies(&server).await;
    assert_eq!(bodies.len(), 2);
    // What the first request is, whole: the system prompt ends with a cache
    // breakpoint, and the request asks for the automatic one.
    assert_eq!(
        bodies[0],
        json!({
            "model": "claude-sonnet-5-5",
            "max_tokens": 16_000,
            "system": [{"type": "text", "text": SYSTEM, "cache_control": {"type": "ephemeral"}}],
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": QUESTION}]}
            ],
            "thinking": {"type": "adaptive", "display": "summarized"},
            "tools": [{
                "name": "get_weather",
                "description": "Get current weather for a location",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "location": {"type": "string", "description": "City name"}
                    },
                    "required": ["location"]
                }
            }],
            "cache_control": {"type": "ephemeral"},
            "stream": true
        })
    );
    // The second request repeats the first and appends two turns: the
    // assistant turn as the API sent it, signature and `caller` included,
    // then the result of the call.
    let received: Value = serde_json::from_str(MESSAGE_TOOL_USE).unwrap();
    let mut expected = bodies[0].clone();
    expected["messages"] = json!([
        {"role": "user", "content": [{"type": "text", "text": QUESTION}]},
        {"role": "assistant", "content": received["content"]},
        {
            "role": "user",
            "content": [
                {"type": "tool_result", "tool_use_id": "toolu_abc123", "content": "72°F and sunny"}
            ]
        }
    ]);
    assert_eq!(bodies[1], expected);
}

#[tokio::test]
async fn progress_notes_are_forwarded_as_reasoning_and_the_beta_is_requested() {
    let server = serving(sse(STREAM_UPDATES)).await;
    let options = ClaudeOptions {
        thinking_display: ThinkingDisplay::Updates,
        ..ClaudeOptions::default()
    };
    let llm = llm(&server, ClaudeModel::Opus55, 1).with_options(options);
    let mut conversation = conversation();
    let mut live: Vec<LiveText> = Vec::new();

    let turn = conversation.turn(&llm, &mut live).await.unwrap();

    assert!(matches!(turn.step, Step::RunTools(_)), "{:?}", turn.step);
    assert_eq!(
        joined(&live, TextKind::Reasoning),
        "Confirmed the retry path never refreshes the expired token. \
         Editing auth.py to add the refresh call."
    );
    assert_eq!(joined(&live, TextKind::Answer), "");
    // Cache counts are reported apart from the input tokens.
    assert_eq!(
        turn.usage.tokens,
        Some(TokenUsage {
            input_tokens: 1874,
            output_tokens: 212,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 1536,
        })
    );

    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        requests[0].headers.get("anthropic-beta").unwrap(),
        "thinking-display-updates-2026-08-18"
    );
    assert_eq!(requests[0].headers.get("x-api-key").unwrap(), API_KEY);
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(
        body["thinking"],
        json!({"type": "adaptive", "display": "updates"})
    );
}

#[tokio::test]
async fn the_system_prompt_and_the_tools_are_the_same_on_every_request() {
    let server = MockServer::start().await;
    serve_in_order(&server, vec![sse(STREAM_TOOL_USE), sse(STREAM_TOOL_FINAL)]).await;
    let llm = llm(&server, ClaudeModel::Sonnet55, 1);
    let mut conversation = conversation();

    let first = conversation.turn(&llm, &mut NoLiveText).await.unwrap();
    let Step::RunTools(calls) = first.step else {
        panic!("expected tool calls");
    };
    conversation
        .answer_tools([calls[0].error("the weather service is down")])
        .unwrap();
    conversation.turn(&llm, &mut NoLiveText).await.unwrap();

    let bodies = sent_bodies(&server).await;
    for field in [
        "model",
        "max_tokens",
        "system",
        "tools",
        "thinking",
        "cache_control",
    ] {
        assert_eq!(bodies[0][field], bodies[1][field], "{field}");
    }
    // The history only grew.
    let first_messages = bodies[0]["messages"].as_array().unwrap();
    let second_messages = bodies[1]["messages"].as_array().unwrap();
    assert_eq!(second_messages[..first_messages.len()], first_messages[..]);
    assert_eq!(
        second_messages[2]["content"][0],
        json!({
            "type": "tool_result",
            "tool_use_id": "toolu_abc123",
            "content": "the weather service is down",
            "is_error": true
        })
    );
    // No request forces a tool or sets a sampling parameter.
    for body in &bodies {
        let fields = body.as_object().unwrap();
        for absent in ["tool_choice", "temperature", "top_p", "top_k"] {
            assert!(!fields.contains_key(absent), "{absent} was sent");
        }
    }
}

/// Where the history of a request body ends: right after its last turn, at
/// the `]` that closes `messages`, which the thinking configuration follows.
fn end_of_history(body: &[u8]) -> usize {
    let after = br#"],"thinking":"#;
    body.windows(after.len())
        .position(|window| window == after)
        .expect("the history is followed by the thinking configuration")
}

/// `stream` with the input counts of its `message_start` replaced by those
/// the API reports when part of the prompt went through the cache.
fn with_cache_counts(stream: &str, uncached: u64, written: u64, read: u64) -> String {
    let counts = |input: u64, written: u64, read: u64| {
        format!(
            r#""input_tokens":{input},"cache_creation_input_tokens":{written},"cache_read_input_tokens":{read}"#
        )
    };
    let total = uncached + written + read;
    let original = counts(total, 0, 0);
    assert!(stream.contains(&original), "{original}");
    stream.replace(&original, &counts(uncached, written, read))
}

#[tokio::test]
async fn a_cached_conversation_sends_the_same_prefix_and_records_what_the_cache_did() {
    let server = MockServer::start().await;
    // The prompt of the first turn, 412 tokens, is written to the cache;
    // the second turn reads it and writes the 109 tokens added since.
    serve_in_order(
        &server,
        vec![
            sse(&with_cache_counts(STREAM_TOOL_USE, 3, 409, 0)),
            sse(&with_cache_counts(STREAM_TOOL_FINAL, 3, 109, 409)),
        ],
    )
    .await;
    let llm = llm(&server, ClaudeModel::Sonnet55, 1);
    let mut conversation = conversation();

    let first = conversation.turn(&llm, &mut NoLiveText).await.unwrap();
    let Step::RunTools(calls) = &first.step else {
        panic!("expected tool calls, got {:?}", first.step);
    };
    conversation
        .answer_tools([calls[0].result("72°F and sunny")])
        .unwrap();
    let second = conversation.turn(&llm, &mut NoLiveText).await.unwrap();

    // The request of the second turn starts with the bytes of the first one,
    // up to the end of its history: the breakpoints are where they were, and
    // nothing before them changed.
    let requests = server.received_requests().await.unwrap();
    let (earlier, later) = (&requests[0].body, &requests[1].body);
    assert!(later.starts_with(&earlier[..end_of_history(earlier)]));
    assert!(later.len() > earlier.len());
    for body in [earlier, later] {
        let body: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(
            body["system"][0]["cache_control"],
            json!({"type": "ephemeral"})
        );
        assert_eq!(body["cache_control"], json!({"type": "ephemeral"}));
        assert!(!body["messages"].to_string().contains("cache_control"));
        assert!(!body["tools"].to_string().contains("cache_control"));
    }

    // Each turn reports what it wrote to and read from the cache, apart
    // from the input tokens.
    let write = TokenUsage {
        input_tokens: 3,
        output_tokens: 87,
        cache_creation_input_tokens: 409,
        cache_read_input_tokens: 0,
    };
    let read = TokenUsage {
        input_tokens: 3,
        output_tokens: 39,
        cache_creation_input_tokens: 109,
        cache_read_input_tokens: 409,
    };
    assert_eq!(first.usage.tokens, Some(write));
    assert_eq!(second.usage.tokens, Some(read));

    // The usage records carry the cache counts, priced at Sonnet 5.5's rates:
    // $2 input, $10 output, $2.50 cache write, $0.10 cache read per million.
    let round: RoundId = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01".parse().unwrap();
    let prices = PriceTable::built_in();
    let records: Vec<_> = [&first.usage, &second.usage]
        .into_iter()
        .map(|usage| prices.price_call(round, Side::Blue, usage).usage)
        .collect();
    let counts: Vec<_> = records
        .iter()
        .map(|record| {
            (
                record.input_tokens,
                record.output_tokens,
                record.cache_creation_input_tokens,
                record.cache_read_input_tokens,
            )
        })
        .collect();
    assert_eq!(counts, [(3, 87, 409, 0), (3, 39, 109, 409)]);
    let costs: Vec<_> = records.iter().map(|record| record.cost_micro_usd).collect();
    // 6 + 870 + 1,022.5, and 6 + 390 + 272.5 + 40.9, each rounded up; without
    // the cache, 1,694 and 1,432.
    assert_eq!(costs, [1_899, 710]);
}

#[tokio::test]
async fn a_truncated_answer_is_reported_and_never_enters_the_history() {
    let server = serving(sse(STREAM_MAX_TOKENS)).await;
    let llm = llm(&server, ClaudeModel::Opus55, 1);
    let mut conversation = conversation();
    let before = conversation.clone();

    let turn = conversation.turn(&llm, &mut NoLiveText).await.unwrap();

    assert_eq!(
        turn.step,
        Step::Truncated {
            limit: Truncation::MaxTokens,
            in_tool_call: true
        }
    );
    assert_eq!(turn.assistant, None);
    assert_eq!(
        turn.usage.tokens.map(|tokens| tokens.output_tokens),
        Some(24)
    );
    assert_eq!(conversation, before);

    // Asking again sends the very same request.
    conversation.turn(&llm, &mut NoLiveText).await.unwrap();
    let bodies = sent_bodies(&server).await;
    assert_eq!(bodies[0], bodies[1]);
}

#[tokio::test]
async fn a_refusal_is_a_step_with_its_details_and_no_other_model_answers() {
    let server = serving(sse(STREAM_REFUSAL)).await;
    let llm = llm(&server, ClaudeModel::Fable52, 1);
    let mut conversation = conversation();
    let before = conversation.clone();

    let turn = conversation.turn(&llm, &mut NoLiveText).await.unwrap();

    let Step::Refused(refusal) = &turn.step else {
        panic!("expected a refusal, got {:?}", turn.step);
    };
    assert_eq!(refusal.category.as_deref(), Some("cyber"));
    assert!(refusal.explanation.as_deref().unwrap().contains("declined"));
    assert_eq!(turn.assistant, None);
    assert_eq!(turn.usage.model, "claude-fable-5-2");
    assert_eq!(turn.usage.tokens.map(|tokens| tokens.total()), Some(412));
    assert_eq!(conversation, before);

    let body = &sent_bodies(&server).await[0];
    assert!(!body.as_object().unwrap().contains_key("fallbacks"));
}

#[tokio::test]
async fn a_paused_turn_is_an_invalid_response_that_still_has_a_cost() {
    let server = serving(sse(STREAM_PAUSE_TURN)).await;
    let llm = llm(&server, ClaudeModel::Opus55, 1);
    let mut conversation = conversation();
    let before = conversation.clone();
    let mut live: Vec<LiveText> = Vec::new();

    let error = conversation.turn(&llm, &mut live).await.unwrap_err();

    assert_eq!(error.kind(), LlmErrorKind::InvalidResponse, "{error}");
    assert!(error.to_string().contains("pause_turn"), "{error}");
    assert!(error.live_text_emitted());
    assert_eq!(
        error
            .usage()
            .and_then(|usage| usage.tokens)
            .map(|tokens| tokens.total()),
        Some(421)
    );
    assert_eq!(conversation, before);
}

#[tokio::test]
async fn a_stream_that_fails_midway_tells_what_was_shown_and_what_it_cost() {
    for (name, stream) in [("error event", STREAM_ERROR_MIDWAY), ("cut", STREAM_CUT)] {
        let server = serving(sse(stream)).await;
        // Three attempts allowed: a stream that started is never retried.
        let llm = llm(&server, ClaudeModel::Opus55, 3);
        let mut conversation = conversation();
        let before = conversation.clone();
        let mut live: Vec<LiveText> = Vec::new();

        let error = conversation.turn(&llm, &mut live).await.unwrap_err();

        assert_eq!(error.kind(), LlmErrorKind::Unavailable, "{name}: {error}");
        assert!(error.is_transient(), "{name}");
        assert!(error.live_text_emitted(), "{name}");
        assert!(!joined(&live, TextKind::Answer).is_empty(), "{name}");
        let usage = error.usage().expect("the call was made");
        assert_eq!(usage.model, "claude-opus-5-5", "{name}");
        assert_eq!(
            usage.tokens.map(|tokens| tokens.input_tokens),
            Some(412),
            "{name}"
        );
        assert_eq!(conversation, before, "{name}");
        assert_eq!(server.received_requests().await.unwrap().len(), 1, "{name}");
    }
}

#[tokio::test]
async fn errors_before_the_answer_are_sorted_by_what_the_caller_can_do() {
    let cases = [
        ("bad key", 401, ERROR_AUTHENTICATION, LlmErrorKind::Rejected),
        (
            "bad request",
            400,
            ERROR_INVALID_REQUEST,
            LlmErrorKind::Rejected,
        ),
        (
            "rate limit",
            429,
            ERROR_RATE_LIMIT,
            LlmErrorKind::Unavailable,
        ),
        (
            "spend limit",
            429,
            ERROR_SPEND_LIMIT,
            LlmErrorKind::QuotaExhausted,
        ),
        (
            "overloaded",
            529,
            ERROR_OVERLOADED,
            LlmErrorKind::Unavailable,
        ),
    ];
    for (name, status, body, kind) in cases {
        let server = serving(error(status, body)).await;
        let llm = llm(&server, ClaudeModel::Haiku55, 1);
        let mut conversation = conversation();
        let before = conversation.clone();

        let failure = conversation.turn(&llm, &mut NoLiveText).await.unwrap_err();

        assert_eq!(failure.kind(), kind, "{name}: {failure}");
        assert_eq!(failure.status(), Some(status), "{name}");
        assert_eq!(
            failure.is_transient(),
            kind == LlmErrorKind::Unavailable,
            "{name}"
        );
        assert!(!failure.live_text_emitted(), "{name}");
        // The call was made: it has a duration, and no token count.
        let usage = failure.usage().expect("the call was made");
        assert_eq!(usage.model, "claude-haiku-5-5", "{name}");
        assert_eq!(usage.tokens, None, "{name}");
        assert!(
            !format!("{failure} {failure:?}").contains(API_KEY),
            "{name}"
        );
        assert_eq!(conversation, before, "{name}");
    }
}

#[tokio::test]
async fn an_overload_before_the_answer_is_retried_inside_one_call() {
    let server = MockServer::start().await;
    serve_in_order(
        &server,
        vec![error(529, ERROR_OVERLOADED), sse(STREAM_TOOL_FINAL)],
    )
    .await;
    let llm = llm(&server, ClaudeModel::Sonnet55, 3);
    let messages = [Message::user(QUESTION)];
    let request = TurnRequest {
        system: SYSTEM,
        tools: &[],
        messages: &messages,
    };

    // The trait called directly, as a single-shot caller would.
    let turn = llm.turn(request, &mut NoLiveText).await.unwrap();

    assert!(
        matches!(turn.step, Step::Finished { .. }),
        "{:?}",
        turn.step
    );
    // Two HTTP attempts, one call, one usage.
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
    assert_eq!(
        turn.usage.tokens.map(|tokens| tokens.output_tokens),
        Some(39)
    );
}

#[tokio::test]
async fn an_unreachable_api_is_unavailable() {
    // A port that was free a moment ago and that nothing listens on.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let client = Client::builder(format!("http://127.0.0.1:{port}"), API_KEY)
        .retry_policy(RetryPolicy {
            max_attempts: 1,
            ..RetryPolicy::default()
        })
        .build()
        .unwrap();
    let llm = ClaudeLlm::new(client, ClaudeModel::Haiku55);

    let failure = conversation()
        .turn(&llm, &mut NoLiveText)
        .await
        .unwrap_err();

    assert_eq!(failure.kind(), LlmErrorKind::Unavailable, "{failure}");
    assert_eq!(failure.status(), None);
    assert!(failure.usage().is_some());
}

#[tokio::test]
async fn the_side_selected_from_the_tournament_configuration_talks_to_the_configured_api() {
    let server = serving(sse(STREAM_TOOL_FINAL)).await;
    let config = LlmConfig::from_lookup(|name| match name {
        "ANTHROPIC_API_KEY" => Some(API_KEY.to_owned()),
        "ANTHROPIC_BASE_URL" => Some(server.uri()),
        _ => None,
    })
    .claude_options(ClaudeOptions {
        effort: Some(Effort::Low),
        ..ClaudeOptions::default()
    });
    let tournament: TournamentConfig = serde_json::from_value(json!({
        "red": {"kind": "random", "seed": 42},
        "blue": {"kind": "ai", "model": "claude-opus-5-5"}
    }))
    .unwrap();

    let red = select(&tournament, Side::Red, &config).unwrap();
    assert!(
        matches!(red, Selected::Baseline(Baseline::Random { seed: Some(42) })),
        "{red:?}"
    );
    let Selected::Model(blue) = select(&tournament, Side::Blue, &config).unwrap() else {
        panic!("expected a model for Blue");
    };
    let turn = conversation().turn(&blue, &mut NoLiveText).await.unwrap();

    assert!(
        matches!(turn.step, Step::Finished { .. }),
        "{:?}",
        turn.step
    );
    assert_eq!(turn.usage.model, "claude-opus-5-5");
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests[0].headers.get("x-api-key").unwrap(), API_KEY);
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(body["model"], json!("claude-opus-5-5"));
    assert_eq!(body["output_config"], json!({"effort": "low"}));
}
