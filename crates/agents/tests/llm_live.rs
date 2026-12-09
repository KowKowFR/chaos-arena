//! Conversations with real models through the `Llm` trait. Ignored by
//! default: they need a key or a server, and the Claude ones spend tokens.
//!
//! ```text
//! ANTHROPIC_API_KEY=... cargo nextest run -p agents --run-ignored only -E 'test(claude)'
//! ANTHROPIC_API_KEY=... cargo nextest run -p agents --run-ignored only -E 'test(prompt_cache)' --no-capture
//! OLLAMA_LIVE_TEST_MODEL=llama3.3 cargo nextest run -p agents --run-ignored only -E 'test(ollama)'
//! ```
//!
//! `CLAUDE_LIVE_TEST_MODEL` picks the Claude model (default
//! `claude-haiku-5-5`). `ANTHROPIC_BASE_URL` and `OLLAMA_BASE_URL` (default
//! `http://localhost:11434`) say where the providers are. The Ollama model
//! must be pulled on that server and able to call tools.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use agents::blue_loop::blue_tools;
use agents::blue_prompt::{BluePromptInput, BluePromptVersion};
use agents::llm::{
    select, CallUsage, Conversation, LiveText, LlmConfig, NoLiveText, Selected, Step, TextKind,
    TokenUsage, ToolDefinition,
};
use agents::process::config::DEFAULT_SCORING_TABLE;
use agents::referee_client::fake::FakeReferee;
use agents::usage::{PriceTable, ReporterOptions, UsageReporter};
use common::read_api::{AiPlayer, BluePlayer, Connection, RedPlayer, TournamentConfig};
use common::{Attack, FaultKind, Service, Side};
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
        // With the prompt cache, most of the input is counted as written to
        // or read from it, not as input tokens.
        assert!(
            tokens.input_tokens
                + tokens.cache_creation_input_tokens
                + tokens.cache_read_input_tokens
                > 0,
            "{call:?}"
        );
        assert!(tokens.output_tokens > 0, "{call:?}");
    }
}

/// The prompt input of a Blue pod with the defaults of its configuration
/// (`agents::process::config`), so that the prefix is the one a round sends.
fn blue_prompt_input() -> BluePromptInput {
    BluePromptInput {
        round_time_limit: Duration::from_secs(300),
        error_rate_threshold: 0.01,
        latency_p95_threshold: Duration::from_millis(150),
        service_latency_series: "slo:service_latency_p95:30s".to_owned(),
        scoring_table: DEFAULT_SCORING_TABLE.to_owned(),
    }
}

/// Two turns of Blue's conversation, with its real system prompt and tools:
/// the second request reads from the prompt cache what the first one wrote,
/// and the usage records say so.
#[tokio::test]
#[ignore = "calls the real Claude API: set ANTHROPIC_API_KEY and run the ignored tests"]
async fn real_claude_model_reads_the_prompt_cache_on_its_second_turn() {
    let model =
        std::env::var("CLAUDE_LIVE_TEST_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".to_owned());
    let tournament = TournamentConfig::new(
        RedPlayer::Random { seed: None },
        BluePlayer::Ai(AiPlayer::new(model.clone())),
    );
    let Selected::Model(llm) = select(&tournament, Side::Blue, &LlmConfig::from_env()).unwrap()
    else {
        panic!("expected a model for Blue");
    };
    let referee = FakeReferee::new();
    let round = referee.start_round_with_fault(Attack {
        kind: FaultKind::ScaleToZero,
        target: Service::Notifier,
        intensity: None,
        justification: "Scripted for the live test.".to_owned(),
        second: None,
    });
    let usage = UsageReporter::start(
        referee.client(Side::Blue),
        PriceTable::from_env().unwrap(),
        ReporterOptions::default(),
    )
    .unwrap();
    let system = BluePromptVersion::DEFAULT
        .render(&blue_prompt_input())
        .unwrap();
    let mut conversation = Conversation::new(
        system,
        blue_tools(),
        "Round 1 has started: Red's fault is active now, and the referee is ready to run your \
         tool calls.\n\nBudget left: 30 of 30 calls, 4 of 4 actions, 3 of 3 declarations, \
         about 5 min.",
    );

    // The first turn writes the prefix: the tools, the system prompt and the
    // opening message.
    let first = conversation.turn(&llm, &mut NoLiveText).await;
    usage.record_turn(round, Side::Blue, &first);
    let first = first.unwrap();
    match &first.step {
        Step::RunTools(calls) => {
            let results: Vec<_> = calls
                .iter()
                .map(|call| {
                    call.result(
                        "NAME                        READY  STATUS   RESTARTS  AGE\n\
                         gateway-6d5f9c8b7-x2kqp     1/1    Running  0         2h\n\
                         tasks-7c8d4f6a5-m9rtw       1/1    Running  0         2h",
                    )
                })
                .collect();
            conversation.answer_tools(results).unwrap();
        }
        Step::Finished { .. } => conversation
            .add_user_message("The round is still on: use your tools.")
            .unwrap(),
        other => panic!("unexpected step {other:?}"),
    }

    // The second turn reads it, and writes what the first turn added.
    let second = conversation.turn(&llm, &mut NoLiveText).await;
    usage.record_turn(round, Side::Blue, &second);
    let second = second.unwrap();
    assert!(usage.flush(Duration::from_secs(30)).await);

    let tokens = |usage: &CallUsage| -> TokenUsage {
        usage
            .tokens
            .expect("the Claude API reports its token counts")
    };
    let (first, second) = (tokens(&first.usage), tokens(&second.usage));
    println!("first turn: {first:?}\nsecond turn: {second:?}");
    // The first request went through the cache: it wrote its prefix, or read
    // it when this test ran less than five minutes ago.
    assert!(
        first.cache_creation_input_tokens + first.cache_read_input_tokens > 0,
        "{first:?}"
    );
    // The acceptance: the second request read from the cache, at least the
    // whole prompt of the first one.
    assert!(second.cache_read_input_tokens > 0, "{second:?}");
    assert!(
        second.cache_read_input_tokens
            >= first.cache_creation_input_tokens + first.cache_read_input_tokens,
        "the second request did not read everything the first one cached: \
         {first:?} then {second:?}"
    );
    // The usage records carry the cache counts as the API reported them.
    let records = referee.usages();
    assert_eq!(records.len(), 2);
    assert_eq!(
        records[1].cache_read_input_tokens,
        second.cache_read_input_tokens
    );
    assert_eq!(
        records[0].cache_creation_input_tokens,
        first.cache_creation_input_tokens
    );
    assert!(records.iter().all(|record| record.model == model));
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
