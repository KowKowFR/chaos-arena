//! `OllamaLlm` against a local fake of `POST /api/chat`.
//!
//! **No real Ollama server was used.** The fixtures in
//! `tests/fixtures/ollama/` are transcribed from the examples of the Ollama
//! documentation (`docs/api.md`, `docs/api/errors.mdx`, `docs/api/usage.mdx`,
//! `docs/capabilities/tool-calling.mdx`, `docs/capabilities/thinking.mdx` and
//! `docs/openapi.yaml` of the `ollama/ollama` repository), and must be
//! replaced by captured responses once a server is at hand:
//!
//! | Fixture | Transcribed from | What was chosen |
//! | --- | --- | --- |
//! | `request_tool_step1.json` | "Chat request (Streaming with tools)", request | nothing |
//! | `chat_stream_tool_call.ndjson` | the same example, response | nothing |
//! | `request_tool_step2.json` | "Chat request (With history, with tools)", request | the city of step 1; `type` and `function.index` on the replayed call, as the tool calling page writes them; `stream: true` |
//! | `chat_stream_tool_final.ndjson` | the same example, response | the answer cut in two chunks, where the page shows one object |
//! | `chat_stream_thinking_text.ndjson` | the streaming and thinking pages, and the counters of the usage page | the texts |
//! | `chat_stream_parallel_tool_calls.ndjson` | "Parallel tool calling" | the calls spread over two chunks |
//! | `chat_stream_length.ndjson` | "Chat request (Streaming)" | `done_reason: "length"`, which no page shows: it is the value the server's source gives an answer cut by its output limit |
//! | `chat_stream_error_midway.ndjson` | "Errors that occur while streaming" | chat chunks, where the page shows generate chunks |
//! | `chat_not_streamed.json` | "Chat request (No streaming)", response | written on one line |
//! | `error_model_not_found.json` | "Error messages" | the wording |
//! | `chat_stream_malformed_tool_calls.ndjson` | nothing: synthetic on purpose | an unknown tool, arguments as a JSON string, arguments cut short, arguments of the wrong shape with an `id`, a call without a name, and no counters |

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use agents::llm::{
    select, Baseline, Conversation, LiveText, Llm, LlmConfig, LlmErrorKind, NoLiveText, OllamaLlm,
    OllamaOptions, Selected, Step, TextKind, TokenUsage, ToolDefinition, Truncation,
};
use common::read_api::TournamentConfig;
use common::Side;
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOOL_CALL: &str = include_str!("fixtures/ollama/chat_stream_tool_call.ndjson");
const TOOL_FINAL: &str = include_str!("fixtures/ollama/chat_stream_tool_final.ndjson");
const THINKING_TEXT: &str = include_str!("fixtures/ollama/chat_stream_thinking_text.ndjson");
const MALFORMED: &str = include_str!("fixtures/ollama/chat_stream_malformed_tool_calls.ndjson");
const LENGTH: &str = include_str!("fixtures/ollama/chat_stream_length.ndjson");
const ERROR_MIDWAY: &str = include_str!("fixtures/ollama/chat_stream_error_midway.ndjson");
const NOT_STREAMED: &str = include_str!("fixtures/ollama/chat_not_streamed.json");
const MODEL_NOT_FOUND: &str = include_str!("fixtures/ollama/error_model_not_found.json");
const REQUEST_STEP1: &str = include_str!("fixtures/ollama/request_tool_step1.json");
const REQUEST_STEP2: &str = include_str!("fixtures/ollama/request_tool_step2.json");

const QUESTION: &str = "what is the weather in tokyo?";

fn weather_tools() -> Vec<ToolDefinition> {
    vec![ToolDefinition::new(
        "get_weather",
        "Get the weather in a given city",
        json!({
            "type": "object",
            "properties": {
                "city": {
                    "type": "string",
                    "description": "The city to get the weather for"
                }
            },
            "required": ["city"]
        }),
    )]
}

fn ndjson(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body, "application/x-ndjson")
}

fn error(status: u16, body: &str, content_type: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_raw(body, content_type)
}

/// Serves `responses` in order, one request each.
async fn serve_in_order(server: &MockServer, responses: Vec<ResponseTemplate>) {
    for response in responses {
        Mock::given(method("POST"))
            .and(path("/api/chat"))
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
        .and(path("/api/chat"))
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
    serve_in_order(&server, vec![ndjson(TOOL_CALL), ndjson(TOOL_FINAL)]).await;
    let llm: Box<dyn Llm> = Box::new(OllamaLlm::new(&server.uri(), "llama3.2").unwrap());
    let mut conversation = Conversation::new("", weather_tools(), QUESTION);
    let mut live: Vec<LiveText> = Vec::new();

    // Step 1: the model asks for the tool.
    let first = conversation.turn(&llm, &mut live).await.unwrap();
    let Step::RunTools(calls) = &first.step else {
        panic!("expected tool calls, got {:?}", first.step);
    };
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].name, "get_weather");
    assert_eq!(calls[0].input, json!({"city": "Tokyo"}));
    // The documented calls have no id: the adapter names them.
    assert_eq!(calls[0].id, "call_1_0");
    assert!(live.is_empty());
    assert_eq!(first.usage.model, "llama3.2");
    assert_eq!(
        first.usage.tokens,
        Some(TokenUsage {
            input_tokens: 169,
            output_tokens: 15,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 0,
        })
    );

    // Step 2: the result goes back, named after its tool.
    conversation
        .answer_tools([calls[0].result("11 degrees celsius")])
        .unwrap();
    let second = conversation.turn(&llm, &mut live).await.unwrap();
    assert_eq!(
        second.step,
        Step::Finished {
            text: "The current temperature in Tokyo is 11°C.".to_owned()
        }
    );
    let pieces: Vec<_> = live.iter().map(|piece| piece.text.as_str()).collect();
    assert_eq!(pieces, ["The current temperature", " in Tokyo is 11°C."]);
    assert!(live.iter().all(|piece| piece.kind == TextKind::Answer));
    assert_eq!(
        second.usage.tokens.map(|tokens| tokens.input_tokens),
        Some(94)
    );

    // The two requests are the documented ones.
    let bodies = sent_bodies(&server).await;
    assert_eq!(
        bodies[0],
        serde_json::from_str::<Value>(REQUEST_STEP1).unwrap()
    );
    assert_eq!(
        bodies[1],
        serde_json::from_str::<Value>(REQUEST_STEP2).unwrap()
    );
    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        requests[0].headers.get("content-type").unwrap(),
        "application/json"
    );
}

#[tokio::test]
async fn reasoning_is_given_live_and_sent_back_with_the_answer() {
    let server = MockServer::start().await;
    serve_in_order(&server, vec![ndjson(THINKING_TEXT), ndjson(TOOL_FINAL)]).await;
    let options = OllamaOptions {
        think: Some(true),
        ..OllamaOptions::default()
    };
    let llm = OllamaLlm::with_options(&server.uri(), "qwen3", options).unwrap();
    let mut conversation = Conversation::new("Be brief.", [], "What is 17 × 23?");
    let mut live: Vec<LiveText> = Vec::new();

    let first = conversation.turn(&llm, &mut live).await.unwrap();

    assert_eq!(
        joined(&live, TextKind::Reasoning),
        "The user asks for 17 times 23. That is 391."
    );
    assert_eq!(joined(&live, TextKind::Answer), "17 × 23 = 391.");
    assert_eq!(
        first.step,
        Step::Finished {
            text: "17 × 23 = 391.".to_owned()
        }
    );
    // Tokens read from the cache are counted apart from the others.
    assert_eq!(
        first.usage.tokens,
        Some(TokenUsage {
            input_tokens: 18,
            output_tokens: 31,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 8,
        })
    );

    conversation.add_user_message("And 17 × 24?").unwrap();
    conversation.turn(&llm, &mut NoLiveText).await.unwrap();

    let bodies = sent_bodies(&server).await;
    assert_eq!(bodies[0]["think"], json!(true));
    assert_eq!(
        bodies[1]["messages"],
        json!([
            {"role": "system", "content": "Be brief."},
            {"role": "user", "content": "What is 17 × 23?"},
            {
                "role": "assistant",
                "content": "17 × 23 = 391.",
                "thinking": "The user asks for 17 times 23. That is 391."
            },
            {"role": "user", "content": "And 17 × 24?"}
        ])
    );
}

#[tokio::test]
async fn calls_a_local_model_got_wrong_are_answered_and_the_conversation_goes_on() {
    let server = MockServer::start().await;
    serve_in_order(&server, vec![ndjson(MALFORMED), ndjson(TOOL_FINAL)]).await;
    let llm = OllamaLlm::new(&server.uri(), "llama3.2").unwrap();
    let mut conversation = Conversation::new("", weather_tools(), QUESTION);

    let first = conversation.turn(&llm, &mut NoLiveText).await.unwrap();

    let Step::RunTools(calls) = &first.step else {
        panic!("expected tool calls, got {:?}", first.step);
    };
    assert_eq!(calls.len(), 5);
    // No counters in the last chunk: no token count, but a usage all the same.
    assert_eq!(first.usage.tokens, None);
    assert_eq!(first.usage.model, "llama3.2");

    // The tool runner refuses every call, as the referee would.
    let results = calls
        .iter()
        .map(|call| call.error(format!("`{}` was refused", call.name)));
    conversation.answer_tools(results).unwrap();
    let second = conversation.turn(&llm, &mut NoLiveText).await.unwrap();
    assert!(
        matches!(second.step, Step::Finished { .. }),
        "{:?}",
        second.step
    );

    let messages = &sent_bodies(&server).await[1]["messages"];
    let arguments: Vec<_> = messages[1]["tool_calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|call| call["function"]["arguments"].clone())
        .collect();
    // What is not an object goes back wrapped, since the server takes objects.
    assert_eq!(
        arguments,
        [
            json!({}),
            json!({"service": "tasks"}),
            json!({"invalid_arguments": "{\"service\": \"noti"}),
            json!({"replicas": "three"}),
            json!({}),
        ]
    );
    let answers: Vec<_> = messages.as_array().unwrap()[2..]
        .iter()
        .map(|message| {
            (
                message["role"].as_str().unwrap(),
                message["tool_name"].as_str().unwrap(),
                message["content"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        answers,
        [
            (
                "tool",
                "restart_everything",
                "Error: `restart_everything` was refused"
            ),
            ("tool", "logs", "Error: `logs` was refused"),
            ("tool", "logs", "Error: `logs` was refused"),
            ("tool", "scale", "Error: `scale` was refused"),
            ("tool", "", "Error: `` was refused"),
        ]
    );
}

#[tokio::test]
async fn an_answer_cut_by_the_output_limit_is_truncated_and_left_out() {
    let server = serving(ndjson(LENGTH)).await;
    let options = OllamaOptions {
        context_tokens: Some(8192),
        max_output_tokens: Some(64),
        ..OllamaOptions::default()
    };
    let llm = OllamaLlm::with_options(&server.uri(), "llama3.2", options).unwrap();
    let mut conversation = Conversation::new("", [], "Which service is failing?");
    let before = conversation.clone();
    let mut live: Vec<LiveText> = Vec::new();

    let turn = conversation.turn(&llm, &mut live).await.unwrap();

    assert_eq!(
        turn.step,
        Step::Truncated {
            limit: Truncation::MaxTokens,
            in_tool_call: false
        }
    );
    assert_eq!(turn.assistant, None);
    assert_eq!(joined(&live, TextKind::Answer), "The notifier drops");
    assert_eq!(conversation, before);
    assert_eq!(
        sent_bodies(&server).await[0]["options"],
        json!({"num_ctx": 8192, "num_predict": 64})
    );
}

#[tokio::test]
async fn an_error_in_the_stream_fails_the_turn_after_the_text_it_followed() {
    let server = serving(ndjson(ERROR_MIDWAY)).await;
    let llm = OllamaLlm::new(&server.uri(), "gemma4").unwrap();
    let mut conversation = Conversation::new("", [], "Which service is failing?");
    let before = conversation.clone();
    let mut live: Vec<LiveText> = Vec::new();

    let error = conversation.turn(&llm, &mut live).await.unwrap_err();

    assert_eq!(error.kind(), LlmErrorKind::Unavailable, "{error}");
    assert!(
        error
            .message()
            .contains("an error was encountered while running the model"),
        "{error}"
    );
    assert!(error.live_text_emitted());
    assert_eq!(joined(&live, TextKind::Answer), "The notifier");
    let usage = error.usage().expect("the call was made");
    assert_eq!(usage.model, "gemma4");
    assert_eq!(usage.tokens, None);
    assert_eq!(conversation, before);
}

#[tokio::test]
async fn a_body_that_ends_before_its_last_chunk_is_unavailable() {
    let last_line = THINKING_TEXT.trim_end().rfind('\n').unwrap() + 1;
    let server = serving(ndjson(&THINKING_TEXT[..last_line])).await;
    let llm = OllamaLlm::new(&server.uri(), "qwen3").unwrap();

    let error = Conversation::new("", [], "What is 17 × 23?")
        .turn(&llm, &mut NoLiveText)
        .await
        .unwrap_err();

    assert_eq!(error.kind(), LlmErrorKind::Unavailable, "{error}");
    assert!(error.live_text_emitted());
}

#[tokio::test]
async fn a_server_that_ignores_streaming_is_read_all_the_same() {
    let server = serving(
        ResponseTemplate::new(200).set_body_raw(NOT_STREAMED.trim_end(), "application/json"),
    )
    .await;
    let llm = OllamaLlm::new(&server.uri(), "llama3.2").unwrap();

    let turn = Conversation::new("", [], "why is the sky blue?")
        .turn(&llm, &mut NoLiveText)
        .await
        .unwrap();

    assert_eq!(
        turn.step,
        Step::Finished {
            text: "Hello! How are you today?".to_owned()
        }
    );
}

#[tokio::test]
async fn error_statuses_are_sorted_by_what_the_caller_can_do() {
    let cases = [
        (
            404,
            MODEL_NOT_FOUND,
            "application/json",
            LlmErrorKind::Rejected,
            "model 'no-such-model' not found",
        ),
        (
            400,
            r#"{"error": "invalid JSON"}"#,
            "application/json",
            LlmErrorKind::Rejected,
            "invalid JSON",
        ),
        (
            429,
            r#"{"error": "too many requests"}"#,
            "application/json",
            LlmErrorKind::Unavailable,
            "too many requests",
        ),
        (
            500,
            r#"{"error": "the model failed to generate a response"}"#,
            "application/json",
            LlmErrorKind::Unavailable,
            "the model failed to generate a response",
        ),
        (
            502,
            "<html>Bad Gateway</html>",
            "text/html",
            LlmErrorKind::Unavailable,
            "<html>Bad Gateway</html>",
        ),
    ];
    for (status, body, content_type, kind, message) in cases {
        let server = serving(error(status, body, content_type)).await;
        let llm = OllamaLlm::new(&server.uri(), "no-such-model").unwrap();

        let failure = Conversation::new("", [], "Hi.")
            .turn(&llm, &mut NoLiveText)
            .await
            .unwrap_err();

        assert_eq!(failure.kind(), kind, "{status}: {failure}");
        assert_eq!(failure.status(), Some(status));
        assert_eq!(failure.message(), message, "{status}");
        assert!(!failure.live_text_emitted());
        assert_eq!(failure.usage().map(|usage| usage.tokens), Some(None));
    }
}

#[tokio::test]
async fn an_unreachable_server_is_unavailable() {
    // A port that was free a moment ago and that nothing listens on.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let llm = OllamaLlm::new(&format!("http://127.0.0.1:{port}"), "llama3.2").unwrap();

    let error = Conversation::new("", [], "Hi.")
        .turn(&llm, &mut NoLiveText)
        .await
        .unwrap_err();

    assert_eq!(error.kind(), LlmErrorKind::Unavailable, "{error}");
    assert_eq!(error.status(), None);
}

#[tokio::test]
async fn a_server_that_stays_silent_is_given_up_on() {
    let server = serving(ndjson(TOOL_FINAL).set_delay(Duration::from_secs(5))).await;
    let options = OllamaOptions {
        idle_timeout: Duration::from_millis(100),
        ..OllamaOptions::default()
    };
    let llm = OllamaLlm::with_options(&server.uri(), "llama3.2", options).unwrap();

    let error = Conversation::new("", [], "Hi.")
        .turn(&llm, &mut NoLiveText)
        .await
        .unwrap_err();

    assert_eq!(error.kind(), LlmErrorKind::Unavailable, "{error}");
    assert!(error.usage().unwrap().duration < Duration::from_secs(5));
}

#[tokio::test]
async fn the_side_selected_from_the_tournament_configuration_talks_to_the_configured_server() {
    let server = serving(ndjson(TOOL_FINAL)).await;
    let config = LlmConfig::from_lookup(|name| (name == "OLLAMA_BASE_URL").then(|| server.uri()))
        .ollama_options(OllamaOptions {
            context_tokens: Some(16_384),
            ..OllamaOptions::default()
        });
    let tournament: TournamentConfig = serde_json::from_value(json!({
        "red": {"kind": "ai", "model": "llama3.3", "connection": "local_ollama"},
        "blue": {"kind": "runbook"}
    }))
    .unwrap();

    let blue = select(&tournament, Side::Blue, &config).unwrap();
    assert!(
        matches!(blue, Selected::Baseline(Baseline::Runbook)),
        "{blue:?}"
    );
    let Selected::Model(red) = select(&tournament, Side::Red, &config).unwrap() else {
        panic!("expected a model for Red");
    };
    let turn = Conversation::new("", [], "Choose an attack.")
        .turn(&red, &mut NoLiveText)
        .await
        .unwrap();

    assert!(
        matches!(turn.step, Step::Finished { .. }),
        "{:?}",
        turn.step
    );
    assert_eq!(turn.usage.model, "llama3.3");
    let body = &sent_bodies(&server).await[0];
    assert_eq!(body["model"], json!("llama3.3"));
    assert_eq!(body["options"], json!({"num_ctx": 16_384}));
}
