//! One request against the real Claude API. Ignored by default: it needs a
//! key and spends tokens.
//!
//! ```text
//! ANTHROPIC_API_KEY=... cargo nextest run -p claude --run-ignored only
//! ```
//!
//! `CLAUDE_LIVE_TEST_MODEL` overrides the model (default `claude-haiku-5-5`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use claude::{Client, Message, MessagesRequest, Role, DEFAULT_BASE_URL};

#[tokio::test]
#[ignore = "calls the real Claude API: set ANTHROPIC_API_KEY and run the ignored tests"]
async fn real_api_answers_a_minimal_request() {
    let api_key = std::env::var("ANTHROPIC_API_KEY").expect("ANTHROPIC_API_KEY must be set");
    let model =
        std::env::var("CLAUDE_LIVE_TEST_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".to_owned());
    let client = Client::new(DEFAULT_BASE_URL, api_key).unwrap();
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
