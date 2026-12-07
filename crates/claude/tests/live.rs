//! Requests against the real Claude API. Ignored by default: they need a key
//! and spend tokens.
//!
//! ```text
//! ANTHROPIC_API_KEY=... cargo nextest run -p claude --run-ignored only
//! ```
//!
//! `CLAUDE_LIVE_TEST_MODEL` overrides the model (default `claude-haiku-5-5`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use claude::{
    Client, ContentBlock, Message, MessagesRequest, MessagesResponse, NextStep, Role, StreamUpdate,
    ThinkingConfig, ThinkingDisplay, ToolChoice, ToolDefinition, DEFAULT_BASE_URL,
};
use serde::Deserialize;
use serde_json::json;

/// The client and the model the live tests use.
fn live() -> (Client, String) {
    let api_key = std::env::var("ANTHROPIC_API_KEY").expect("ANTHROPIC_API_KEY must be set");
    let model =
        std::env::var("CLAUDE_LIVE_TEST_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".to_owned());
    (Client::new(DEFAULT_BASE_URL, api_key).unwrap(), model)
}

#[tokio::test]
#[ignore = "calls the real Claude API: set ANTHROPIC_API_KEY and run the ignored tests"]
async fn real_api_answers_a_minimal_request() {
    let (client, model) = live();
    let request = MessagesRequest::new(
        model,
        1024,
        vec![Message::user("Reply with the single word: pong")],
    )
    .system("You answer in one word.");

    let response = client.create_message(&request).await.unwrap();

    assert!(response.id.starts_with("msg_"), "{response:?}");
    assert_eq!(response.role, Role::Assistant);
    assert!(response.stop_reason.is_some(), "{response:?}");
    assert!(response.usage.input_tokens > 0, "{response:?}");
    assert!(response.usage.output_tokens > 0, "{response:?}");
    assert!(!response.text().is_empty(), "{response:?}");
}

/// Input of the tool of the two-step conversation.
#[derive(Debug, Deserialize)]
struct RolloutCodeInput {
    deployment: String,
}

/// The value only the tool knows: the final answer can only hold it if the
/// tool result reached the model.
const ROLLOUT_CODE: &str = "RC-4471-KESTREL";

#[tokio::test]
#[ignore = "calls the real Claude API: set ANTHROPIC_API_KEY and run the ignored tests"]
async fn real_api_completes_a_two_step_tool_conversation() {
    let (client, model) = live();
    // `tool_choice` stays `auto`: several models reject a forced tool call.
    let mut request = MessagesRequest::new(
        model,
        2048,
        vec![Message::user(
            "What is the rollout code of the `checkout` deployment? \
             Use the get_rollout_code tool, then answer with the code.",
        )],
    )
    .system("You are the on-call engineer. Look facts up with your tools, never guess them.")
    .tools([ToolDefinition::new(
        "get_rollout_code",
        "Returns the rollout code of a deployment. Call it whenever a rollout code is asked \
         for: the codes are random and cannot be guessed.",
        json!({
            "type": "object",
            "properties": {
                "deployment": {
                    "type": "string",
                    "description": "Name of the deployment, for example `checkout`"
                }
            },
            "required": ["deployment"]
        }),
    )])
    .tool_choice(ToolChoice::auto());

    // Step 1: the model asks for the tool.
    let first = client.create_message(&request).await.unwrap();
    let NextStep::RunTools(calls) = first.next_step() else {
        panic!("expected a tool call, got {first:?}");
    };
    assert!(!calls.is_empty(), "{first:?}");
    let results = calls.iter().map(|call| {
        assert!(call.id.starts_with("toolu_"), "{call:?}");
        assert_eq!(call.name, "get_rollout_code", "{call:?}");
        let input: RolloutCodeInput = call.parse_input().expect("input matches the schema");
        assert_eq!(input.deployment, "checkout", "{call:?}");
        call.result(ROLLOUT_CODE)
    });
    let results = first.tool_results_message(results).unwrap();

    // Step 2: the assistant turn goes back as received, thinking blocks
    // included, followed by the tool results.
    request.messages.push(first.assistant_message());
    request.messages.push(results);
    let second = client.create_message(&request).await.unwrap();

    assert!(
        matches!(second.next_step(), NextStep::Finished { .. }),
        "{second:?}"
    );
    assert!(second.text().contains(ROLLOUT_CODE), "{second:?}");
    assert!(second.usage.input_tokens > first.usage.input_tokens);
}

/// Streams one request to its end and checks that what was given along the
/// way is what the final response holds.
async fn stream_and_check(client: &Client, request: &MessagesRequest) -> MessagesResponse {
    let mut stream = client.stream_message(request).await.unwrap();
    let mut text = String::new();
    let mut thinking = String::new();
    let mut blocks: Vec<ContentBlock> = Vec::new();
    while let Some(update) = stream.next().await.unwrap() {
        match update {
            StreamUpdate::Text { text: piece, .. } => text.push_str(&piece),
            StreamUpdate::Thinking { text: piece, .. } => thinking.push_str(&piece),
            StreamUpdate::Block { index, block } => {
                assert_eq!(index, blocks.len(), "{block:?}");
                blocks.push(block);
            }
            other => panic!("unexpected update {other:?}"),
        }
    }
    let response = stream.finish().await.unwrap();

    assert!(response.id.starts_with("msg_"), "{response:?}");
    assert_eq!(text, response.text(), "{response:?}");
    assert_eq!(blocks, response.content, "{response:?}");
    // The thinking text given live is the text of the thinking blocks.
    let thinking_blocks: String = response
        .content
        .iter()
        .filter(|block| block.block_type() == Some("thinking"))
        .filter_map(|block| serde_json::to_value(block).ok())
        .filter_map(|block| block["thinking"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(thinking, thinking_blocks, "{response:?}");
    assert!(response.usage.input_tokens > 0, "{response:?}");
    assert!(response.usage.output_tokens > 0, "{response:?}");
    response
}

#[tokio::test]
#[ignore = "calls the real Claude API: set ANTHROPIC_API_KEY and run the ignored tests"]
async fn real_api_streams_a_two_step_tool_conversation() {
    let (client, model) = live();
    // `tool_choice` stays `auto`: several models reject a forced tool call.
    // `Summarized` is the display every model with adaptive thinking takes
    // without a beta.
    let mut request = MessagesRequest::new(
        model,
        2048,
        vec![Message::user(
            "What is the rollout code of the `checkout` deployment? \
             Use the get_rollout_code tool, then answer with the code.",
        )],
    )
    .system("You are the on-call engineer. Look facts up with your tools, never guess them.")
    .thinking(ThinkingConfig::adaptive().display(ThinkingDisplay::Summarized))
    .tools([ToolDefinition::new(
        "get_rollout_code",
        "Returns the rollout code of a deployment. Call it whenever a rollout code is asked \
         for: the codes are random and cannot be guessed.",
        json!({
            "type": "object",
            "properties": {
                "deployment": {
                    "type": "string",
                    "description": "Name of the deployment, for example `checkout`"
                }
            },
            "required": ["deployment"]
        }),
    )])
    .tool_choice(ToolChoice::auto());

    // Step 1: the streamed response asks for the tool, with a parsed input.
    let first = stream_and_check(&client, &request).await;
    let NextStep::RunTools(calls) = first.next_step() else {
        panic!("expected a tool call, got {first:?}");
    };
    let results = calls.iter().map(|call| {
        assert_eq!(call.name, "get_rollout_code", "{call:?}");
        let input: RolloutCodeInput = call.parse_input().expect("input matches the schema");
        assert_eq!(input.deployment, "checkout", "{call:?}");
        call.result(ROLLOUT_CODE)
    });
    let results = first.tool_results_message(results).unwrap();

    // Step 2: the assistant turn rebuilt from the stream is accepted back,
    // thinking blocks and signatures included, and the answer is streamed.
    request.messages.push(first.assistant_message());
    request.messages.push(results);
    let second = stream_and_check(&client, &request).await;

    assert!(
        matches!(second.next_step(), NextStep::Finished { .. }),
        "{second:?}"
    );
    assert!(second.text().contains(ROLLOUT_CODE), "{second:?}");
    assert!(second.usage.input_tokens > first.usage.input_tokens);
}
