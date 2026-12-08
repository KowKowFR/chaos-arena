//! Conversations with real models through the `Llm` trait. Ignored by
//! default: they need a key or a server, and the Claude one spends tokens.
//!
//! ```text
//! ANTHROPIC_API_KEY=... cargo nextest run -p agents --run-ignored only -E 'test(claude)'
//! OLLAMA_LIVE_TEST_MODEL=llama3.3 cargo nextest run -p agents --run-ignored only -E 'test(ollama)'
//! ```
//!
//! `CLAUDE_LIVE_TEST_MODEL` picks the Claude model (default
//! `claude-haiku-5-5`). `ANTHROPIC_BASE_URL` and `OLLAMA_BASE_URL` (default
//! `http://localhost:11434`) say where the providers are. The Ollama model
//! must be pulled on that server and able to call tools.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use agents::llm::{
    select, CallUsage, Conversation, LiveText, LlmConfig, Selected, Step, TextKind, ToolDefinition,
};
use common::read_api::{AiPlayer, BluePlayer, Connection, RedPlayer, TournamentConfig};
use common::Side;
use serde_json::json;

/// The value only the tool knows: the final answer can only hold it if the
/// tool result reached the model.
const ROLLOUT_CODE: &str = "RC-4471-KESTREL";

fn rollout_tool() -> ToolDefinition {
    ToolDefinition::new(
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
    )
}

/// Selects Blue's model from a tournament configuration and the
/// environment, plays a conversation that needs the tool to its answer, and
/// returns the usage of every turn.
async fn play(player: AiPlayer) -> Vec<CallUsage> {
    let model = player.model.clone();
    let tournament =
        TournamentConfig::new(RedPlayer::Random { seed: None }, BluePlayer::Ai(player));
    let Selected::Model(llm) = select(&tournament, Side::Blue, &LlmConfig::from_env()).unwrap()
    else {
        panic!("expected a model for Blue");
    };
    let mut conversation = Conversation::new(
        "You are the on-call engineer. Look facts up with your tools, never guess them.",
        [rollout_tool()],
        "What is the rollout code of the `checkout` deployment? \
         Use the get_rollout_code tool, then answer with the code.",
    );

    let mut usage = Vec::new();
    let mut called = false;
    for _ in 0..4 {
        let mut live: Vec<LiveText> = Vec::new();
        let turn = conversation.turn(&llm, &mut live).await.unwrap();
        assert_eq!(turn.usage.model, model);
        usage.push(turn.usage);
        match turn.step {
            Step::RunTools(calls) => {
                let results: Vec<_> = calls
                    .iter()
                    .map(|call| {
                        assert_eq!(call.name, "get_rollout_code", "{call:?}");
                        assert_eq!(call.input["deployment"], json!("checkout"), "{call:?}");
                        call.result(ROLLOUT_CODE)
                    })
                    .collect();
                conversation.answer_tools(results).unwrap();
                called = true;
            }
            Step::Finished { text } => {
                assert!(called, "the model answered without the tool: {text}");
                assert!(text.contains(ROLLOUT_CODE), "{text}");
                // The answer given live is the answer.
                let answer: String = live
                    .iter()
                    .filter(|piece| piece.kind == TextKind::Answer)
                    .map(|piece| piece.text.as_str())
                    .collect();
                assert_eq!(answer, text);
                return usage;
            }
            other => panic!("unexpected step {other:?}"),
        }
    }
    panic!("no answer after four turns");
}

#[tokio::test]
#[ignore = "calls the real Claude API: set ANTHROPIC_API_KEY and run the ignored tests"]
async fn real_claude_model_completes_a_tool_conversation_through_the_trait() {
    let model =
        std::env::var("CLAUDE_LIVE_TEST_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".to_owned());

    let usage = play(AiPlayer::new(model)).await;

    for call in &usage {
        let tokens = call
            .tokens
            .expect("the Claude API reports its token counts");
        assert!(
            tokens.input_tokens + tokens.cache_read_input_tokens > 0,
            "{call:?}"
        );
        assert!(tokens.output_tokens > 0, "{call:?}");
    }
}

#[tokio::test]
#[ignore = "needs a running Ollama: set OLLAMA_LIVE_TEST_MODEL and run the ignored tests"]
async fn real_ollama_model_completes_a_tool_conversation_through_the_trait() {
    let model = std::env::var("OLLAMA_LIVE_TEST_MODEL")
        .expect("OLLAMA_LIVE_TEST_MODEL must name a model the Ollama server has");

    let usage = play(AiPlayer {
        model,
        connection: Connection::LocalOllama,
    })
    .await;

    // The documentation says the last chunk carries the counters.
    for call in &usage {
        let tokens = call.tokens.expect("Ollama reports its token counts");
        assert!(tokens.output_tokens > 0, "{call:?}");
    }
}
