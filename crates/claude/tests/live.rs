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
    Client, Message, MessagesRequest, NextStep, Role, ToolChoice, ToolDefinition, DEFAULT_BASE_URL,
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
