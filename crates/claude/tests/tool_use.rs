//! Tool-using conversations against a local fake of `POST /v1/messages`.
//!
//! Like the other fixtures, the bodies in `tests/fixtures/` are not
//! recordings: the project has no API key yet. They are transcribed from the
//! shapes and examples of the API documentation (Define tools, Handle tool
//! calls, Parallel tool use, Stop reasons and fallback, Refusals and
//! fallback, and the Messages reference) and must be replaced by real
//! recordings once the key is available. The `thinking` signatures are made
//! up, and so is the cut tool call of `message_max_tokens_tool_use.json`,
//! which the documentation describes without showing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use claude::{
    Client, ContentBlock, Message, MessagesRequest, MessagesResponse, NextStep, RetryPolicy,
    StopReason, ToolChoice, ToolDefinition, ToolResultsError, Truncation,
};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const API_KEY: &str = "sk-ant-test-0123456789";

const MESSAGE_TOOL_USE: &str = include_str!("fixtures/message_tool_use.json");
const MESSAGE_TOOL_USE_PARALLEL: &str = include_str!("fixtures/message_tool_use_parallel.json");
const MESSAGE_TOOL_FINAL: &str = include_str!("fixtures/message_tool_final.json");
const MESSAGE_MAX_TOKENS_TOOL_USE: &str = include_str!("fixtures/message_max_tokens_tool_use.json");
const MESSAGE_PAUSE_TURN: &str = include_str!("fixtures/message_pause_turn.json");
const MESSAGE_REFUSAL: &str = include_str!("fixtures/message_refusal.json");
const MESSAGE_SUCCESS: &str = include_str!("fixtures/message_success.json");
const MESSAGE_MINIMAL_USAGE: &str = include_str!("fixtures/message_minimal_usage.json");
const MESSAGE_FUTURE_FIELDS: &str = include_str!("fixtures/message_future_fields.json");
const REQUEST_TOOL_STEP1: &str = include_str!("fixtures/request_tool_step1.json");
const REQUEST_TOOL_STEP2: &str = include_str!("fixtures/request_tool_step2.json");

fn client(server: &MockServer) -> Client {
    Client::builder(server.uri(), API_KEY)
        .retry_policy(RetryPolicy::none())
        .build()
        .unwrap()
}

fn parse(json: &str) -> Value {
    serde_json::from_str(json).unwrap()
}

/// Serves `bodies` in order, one request each.
async fn serve_in_order(server: &MockServer, bodies: &[&str]) {
    for body in bodies {
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(*body, "application/json"))
            .up_to_n_times(1)
            .expect(1)
            .mount(server)
            .await;
    }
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

fn weather_tool() -> ToolDefinition {
    ToolDefinition::new(
        "get_weather",
        "Get current weather for a location",
        json!({
            "type": "object",
            "properties": {
                "location": {"type": "string", "description": "City name"}
            },
            "required": ["location"]
        }),
    )
}

fn weather_request() -> MessagesRequest {
    MessagesRequest::new(
        "claude-sonnet-5-5",
        1024,
        vec![Message::user("What is the weather in Paris?")],
    )
    .tools([weather_tool()])
    .tool_choice(ToolChoice::auto())
}

/// Sends one request and returns the decoded response to `body`.
async fn respond_with(body: &str) -> MessagesResponse {
    let server = MockServer::start().await;
    serve_in_order(&server, &[body]).await;
    client(&server)
        .create_message(&weather_request())
        .await
        .unwrap()
}

#[tokio::test]
async fn two_step_tool_conversation_sends_the_documented_bodies() {
    let server = MockServer::start().await;
    serve_in_order(&server, &[MESSAGE_TOOL_USE, MESSAGE_TOOL_FINAL]).await;
    let client = client(&server);
    let mut request = weather_request();

    // Step 1: the model asks for the tool.
    let first = client.create_message(&request).await.unwrap();
    assert_eq!(first.stop_reason, Some(StopReason::ToolUse));
    let NextStep::RunTools(calls) = first.next_step() else {
        panic!("expected RunTools, got {:?}", first.next_step());
    };
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].name, "get_weather");
    assert_eq!(calls[0].input, json!({"location": "Paris"}));

    // Step 2: the assistant turn and the tool result go back.
    let results = first
        .tool_results_message([calls[0].result("72°F and sunny")])
        .unwrap();
    request.messages.push(first.assistant_message());
    request.messages.push(results);
    let second = client.create_message(&request).await.unwrap();

    assert_eq!(
        second.next_step(),
        NextStep::Finished {
            stop_sequence: None
        }
    );
    assert_eq!(second.text(), "It is 72°F and sunny in Paris right now.");

    let sent = sent_bodies(&server).await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], parse(REQUEST_TOOL_STEP1));
    assert_eq!(sent[1], parse(REQUEST_TOOL_STEP2));
    // The second request is the first one plus two turns: nothing that was
    // already sent has changed.
    assert_eq!(sent[1]["tools"], sent[0]["tools"]);
    assert_eq!(sent[1]["tool_choice"], sent[0]["tool_choice"]);
    assert_eq!(sent[1]["messages"][0], sent[0]["messages"][0]);
    assert_eq!(
        sent[1]["messages"][1]["content"],
        parse(MESSAGE_TOOL_USE)["content"]
    );
}

#[tokio::test]
async fn parallel_tool_calls_are_answered_in_one_user_turn_in_call_order() {
    let server = MockServer::start().await;
    serve_in_order(&server, &[MESSAGE_TOOL_USE_PARALLEL, MESSAGE_TOOL_FINAL]).await;
    let client = client(&server);
    let mut request = weather_request();

    let first = client.create_message(&request).await.unwrap();
    let NextStep::RunTools(calls) = first.next_step() else {
        panic!("expected RunTools, got {:?}", first.next_step());
    };
    assert_eq!(calls.len(), 3);

    // The tools finish out of order and the last weather lookup fails.
    let results = first
        .tool_results_message([
            calls[1].result("14:02"),
            calls[2].error("ConnectionError: the weather service API is not available (HTTP 500)"),
            calls[0].result("15 degrees"),
        ])
        .unwrap();
    request.messages.push(first.assistant_message());
    request.messages.push(results);
    client.create_message(&request).await.unwrap();

    let sent = sent_bodies(&server).await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["messages"].as_array().unwrap().len(), 3);
    assert_eq!(
        sent[1]["messages"][1],
        json!({"role": "assistant", "content": parse(MESSAGE_TOOL_USE_PARALLEL)["content"]})
    );
    assert_eq!(
        sent[1]["messages"][2],
        json!({
            "role": "user",
            "content": [
                {
                    "type": "tool_result",
                    "tool_use_id": "toolu_01A09q90qw90lq917835lq9",
                    "content": "15 degrees"
                },
                {
                    "type": "tool_result",
                    "tool_use_id": "toolu_01B7xk3mVq2fL8nP4tR6sYwZ",
                    "content": "14:02"
                },
                {
                    "type": "tool_result",
                    "tool_use_id": "toolu_01C4hd8sNe5gT1jK9uW2vXyA",
                    "content": "ConnectionError: the weather service API is not available (HTTP 500)",
                    "is_error": true
                }
            ]
        })
    );
}

#[tokio::test]
async fn error_result_is_sent_with_is_error() {
    let server = MockServer::start().await;
    serve_in_order(&server, &[MESSAGE_TOOL_USE, MESSAGE_TOOL_FINAL]).await;
    let client = client(&server);
    let mut request = weather_request();

    let first = client.create_message(&request).await.unwrap();
    let call = first.tool_calls().next().unwrap();
    // The caller rejects an input it does not accept: here the tool wants a
    // number where the model sent a city name.
    let rejected = call.parse_input::<u32>().unwrap_err();
    let results = first
        .tool_results_message([call.error(format!("Error: invalid input: {rejected}"))])
        .unwrap();
    request.messages.push(first.assistant_message());
    request.messages.push(results);
    client.create_message(&request).await.unwrap();

    let sent = sent_bodies(&server).await;
    let result = &sent[1]["messages"][2]["content"][0];
    assert_eq!(result["type"], "tool_result");
    assert_eq!(result["tool_use_id"], "toolu_abc123");
    assert_eq!(result["is_error"], true);
    assert!(result["content"]
        .as_str()
        .unwrap()
        .starts_with("Error: invalid input: "));
    assert_eq!(result.as_object().unwrap().len(), 4);
}

#[tokio::test]
async fn thinking_and_unknown_blocks_survive_the_replay_unchanged() {
    // Synthetic on purpose: more kinds of blocks, in a more tangled order,
    // than a real response holds.
    let content = json!([
        {
            "type": "thinking",
            "thinking": "",
            "signature": "EqQBCgIYAhIM1gbcDa9GJwZA2b3hGgxBdjrkzLoky3dl1pkiMOYds"
        },
        {
            "type": "redacted_thinking",
            "data": "EmwKAhgBEgy3va3pzix/LafPsn4aDFIT2Xlxh0L5L8rLVyIwxtE3rAFBa8cr3qpP"
        },
        {"type": "text", "text": "Checking."},
        {
            "type": "hologram",
            "frames": [1, 2.5, null],
            "nested": {"type": "tool_use", "id": "not_a_call"}
        },
        {
            "type": "tool_use",
            "id": "toolu_01A",
            "caller": {"type": "direct"},
            "name": "get_weather",
            "input": {"location": "Paris", "days": 2, "units": {"temperature": "celsius"}},
            "a_field_added_later": true
        },
        {
            "type": "thinking",
            "thinking": "A summary of the reasoning between two calls.",
            "signature": "ErUBCkYIBxgCIkDf0Jm4h3rTqk2H5sM1pXc9vWn8yLb6ZaQeRt7uYiOo"
        },
        {
            "type": "tool_use",
            "id": "toolu_01B",
            "caller": {"type": "direct"},
            "name": "get_weather",
            "input": {"location": "Lyon"}
        }
    ]);
    let body = json!({
        "id": "msg_01ReplayExample",
        "type": "message",
        "role": "assistant",
        "model": "claude-sonnet-5-5",
        "content": content,
        "stop_details": null,
        "stop_reason": "tool_use",
        "stop_sequence": null,
        "usage": {"input_tokens": 400, "output_tokens": 120}
    })
    .to_string();
    let server = MockServer::start().await;
    serve_in_order(&server, &[&body, MESSAGE_TOOL_FINAL]).await;
    let client = client(&server);
    let mut request = weather_request();

    let first = client.create_message(&request).await.unwrap();
    // Only the two top-level tool calls are calls to run.
    let NextStep::RunTools(calls) = first.next_step() else {
        panic!("expected RunTools, got {:?}", first.next_step());
    };
    let ids: Vec<_> = calls.iter().map(|call| call.id.as_str()).collect();
    assert_eq!(ids, ["toolu_01A", "toolu_01B"]);

    let results = first
        .tool_results_message(calls.iter().map(|call| call.result("sunny")))
        .unwrap();
    request.messages.push(first.assistant_message());
    request.messages.push(results);
    client.create_message(&request).await.unwrap();

    let sent = sent_bodies(&server).await;
    // Every block comes back, in the order and with the fields received.
    assert_eq!(
        sent[1]["messages"][1],
        json!({"role": "assistant", "content": content})
    );
    let raw = String::from_utf8(server.received_requests().await.unwrap()[1].body.clone()).unwrap();
    for opaque in [
        "EqQBCgIYAhIM1gbcDa9GJwZA2b3hGgxBdjrkzLoky3dl1pkiMOYds",
        "EmwKAhgBEgy3va3pzix/LafPsn4aDFIT2Xlxh0L5L8rLVyIwxtE3rAFBa8cr3qpP",
        "ErUBCkYIBxgCIkDf0Jm4h3rTqk2H5sM1pXc9vWn8yLb6ZaQeRt7uYiOo",
    ] {
        assert_eq!(raw.matches(opaque).count(), 1, "{opaque}");
    }
}

#[tokio::test]
async fn paused_turn_is_resumed_by_sending_the_assistant_turn_alone() {
    let server = MockServer::start().await;
    serve_in_order(&server, &[MESSAGE_PAUSE_TURN, MESSAGE_TOOL_FINAL]).await;
    let client = client(&server);
    let mut request = weather_request();

    let paused = client.create_message(&request).await.unwrap();
    assert_eq!(paused.next_step(), NextStep::Resume);
    request.messages.push(paused.assistant_message());
    let resumed = client.create_message(&request).await.unwrap();

    assert!(matches!(resumed.next_step(), NextStep::Finished { .. }));
    let sent = sent_bodies(&server).await;
    let messages = sent[1]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(
        messages[1],
        json!({"role": "assistant", "content": parse(MESSAGE_PAUSE_TURN)["content"]})
    );
}

#[tokio::test]
async fn every_stop_reason_maps_to_a_next_step() {
    let tool_use = respond_with(MESSAGE_TOOL_USE).await;
    assert!(matches!(tool_use.next_step(), NextStep::RunTools(calls) if calls.len() == 1));

    let end_turn = respond_with(MESSAGE_SUCCESS).await;
    assert_eq!(end_turn.stop_reason, Some(StopReason::EndTurn));
    assert_eq!(
        end_turn.next_step(),
        NextStep::Finished {
            stop_sequence: None
        }
    );

    let stop_sequence = respond_with(MESSAGE_MINIMAL_USAGE).await;
    assert_eq!(stop_sequence.stop_reason, Some(StopReason::StopSequence));
    assert_eq!(
        stop_sequence.next_step(),
        NextStep::Finished {
            stop_sequence: Some("\n\n")
        }
    );

    let max_tokens = respond_with(MESSAGE_MAX_TOKENS_TOOL_USE).await;
    assert_eq!(max_tokens.stop_reason, Some(StopReason::MaxTokens));
    assert_eq!(
        max_tokens.next_step(),
        NextStep::Truncated {
            limit: Truncation::MaxTokens,
            in_tool_call: true
        }
    );

    let context_window = MESSAGE_SUCCESS.replace("end_turn", "model_context_window_exceeded");
    let context_window = respond_with(&context_window).await;
    assert_eq!(
        context_window.stop_reason,
        Some(StopReason::ModelContextWindowExceeded)
    );
    assert_eq!(
        context_window.next_step(),
        NextStep::Truncated {
            limit: Truncation::ContextWindow,
            in_tool_call: false
        }
    );

    let pause_turn = respond_with(MESSAGE_PAUSE_TURN).await;
    assert_eq!(pause_turn.stop_reason, Some(StopReason::PauseTurn));
    assert_eq!(pause_turn.next_step(), NextStep::Resume);

    let refusal = respond_with(MESSAGE_REFUSAL).await;
    assert_eq!(refusal.stop_reason, Some(StopReason::Refusal));
    let NextStep::Refused { details } = refusal.next_step() else {
        panic!("expected Refused, got {:?}", refusal.next_step());
    };
    assert_eq!(details.unwrap().category.as_deref(), Some("cyber"));

    let unknown = respond_with(MESSAGE_FUTURE_FIELDS).await;
    assert_eq!(
        unknown.next_step(),
        NextStep::Unsupported {
            stop_reason: Some(&StopReason::Unknown("quantum_decoherence".to_owned()))
        }
    );
}

#[tokio::test]
async fn truncated_and_refused_responses_cannot_be_answered_with_tool_results() {
    let cut = respond_with(MESSAGE_MAX_TOKENS_TOOL_USE).await;
    let call = cut.tool_calls().next().unwrap();
    assert_eq!(
        cut.tool_results_message([call.result("72°F and sunny")]),
        Err(ToolResultsError::NotWaitingForTools {
            stop_reason: Some(StopReason::MaxTokens)
        })
    );

    let refused = respond_with(MESSAGE_REFUSAL).await;
    assert_eq!(refused.tool_calls().count(), 0);
    assert_eq!(
        refused.tool_results_message([]),
        Err(ToolResultsError::NotWaitingForTools {
            stop_reason: Some(StopReason::Refusal)
        })
    );
}

#[tokio::test]
async fn surprising_tool_input_reaches_the_caller_instead_of_failing_the_call() {
    let body = json!({
        "id": "msg_01SurprisingInput",
        "type": "message",
        "role": "assistant",
        "model": "claude-sonnet-5-5",
        "content": [
            {"type": "tool_use", "id": "toolu_01A", "name": "get_weather", "input": "Paris"},
            {"type": "tool_use", "id": "toolu_01B", "name": "rm_rf", "input": {"path": ["/", 1]}},
            {"type": "tool_use", "id": "toolu_01C", "name": "get_weather", "input": null}
        ],
        "stop_reason": "tool_use",
        "stop_sequence": null,
        "usage": {"input_tokens": 10, "output_tokens": 10}
    })
    .to_string();

    let response = respond_with(&body).await;

    let NextStep::RunTools(calls) = response.next_step() else {
        panic!("expected RunTools, got {:?}", response.next_step());
    };
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].input, json!("Paris"));
    assert_eq!(calls[1].name, "rm_rf");
    assert_eq!(calls[2].input, Value::Null);
    // Each call can still be answered, with an error.
    let turn = response
        .tool_results_message(calls.iter().map(|call| call.error("Error: invalid call")))
        .unwrap();
    assert_eq!(turn.content.len(), 3);
    assert!(turn
        .content
        .iter()
        .all(|block| matches!(block, ContentBlock::ToolResult(result) if result.is_error)));
}
