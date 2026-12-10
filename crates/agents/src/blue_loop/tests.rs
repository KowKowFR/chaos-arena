//! End-to-end tests of the Blue agent: a scripted model against the fake
//! referee, which both check the rules of their side.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use common::agent_api::{
    AttackResponse, CatalogueEntry, CurrentRound, Cursor, IdempotencyKey, PodsArgs, RedBriefing,
    TextAck, TextChunk, ToolArgs, ToolRequest, ToolResponse,
};
use common::{
    Attack, Diagnosis, DiagnosisOutcome, FaultKind, LlmUsage, Phase, RefusalReason, RoundId,
    Service, Side, ToolName,
};
use serde_json::{json, Value};

use super::*;
use crate::blue_prompt::{BluePromptInput, BluePromptVersion};
use crate::llm::fake::{FakeLlm, RecordedRequest, ScriptedTurn};
use crate::llm::{
    CallUsage, ClaudeLlm, ClaudeModel, ContentBlock, LiveSink, LlmErrorKind, Message, Role,
    TextKind, TokenUsage, Truncation, Turn, TurnRequest,
};
use crate::referee_client::fake::{FakeClient, FakeReferee, Request, Rule, Rules};
use crate::referee_client::new_idempotency_key;
use crate::usage::{PriceTable, ReporterOptions};

const MODEL: &str = "claude-opus-5-5";
const MINUTE: Duration = Duration::from_secs(60);

fn input() -> BluePromptInput {
    BluePromptInput {
        round_time_limit: Duration::from_secs(300),
        error_rate_threshold: 0.01,
        latency_p95_threshold: Duration::from_millis(150),
        service_latency_series: "slo:service_latency_p95:30s".to_owned(),
        scoring_table: "The referee scores detection, diagnosis and recovery.".to_owned(),
    }
}

fn config() -> BlueConfig {
    BlueConfig::new(input())
}

fn fault(kind: FaultKind, target: Service) -> Attack {
    Attack {
        kind,
        target,
        intensity: None,
        justification: "Scripted.".to_owned(),
        second: None,
    }
}

/// A model call that declares `service` and `kind`.
fn declare(service: &str, kind: &str) -> ScriptedTurn {
    ScriptedTurn::tool_call("declare", json!({"service": service, "kind": kind}))
}

/// A referee, a scripted model, and a usage reporter that reports to that
/// referee with Blue's key.
struct Table {
    referee: FakeReferee,
    model: FakeLlm,
    usage: UsageReporter,
}

impl Table {
    fn new(rules: Rules) -> Self {
        let referee = FakeReferee::with_rules(rules);
        let usage = UsageReporter::start(
            referee.client(Side::Blue),
            PriceTable::built_in(),
            ReporterOptions::default(),
        )
        .unwrap();
        Self {
            referee,
            model: FakeLlm::new(MODEL),
            usage,
        }
    }

    fn blue(&self, config: BlueConfig) -> BlueAgent<FakeLlm, FakeClient> {
        self.blue_with(self.model.clone(), self.referee.client(Side::Blue), config)
    }

    fn blue_with<L: Llm, R: Referee>(
        &self,
        llm: L,
        referee: R,
        config: BlueConfig,
    ) -> BlueAgent<L, R> {
        BlueAgent::new(llm, referee, self.usage.clone(), config).unwrap()
    }

    /// Plays the next round, then waits until its usage records are
    /// delivered.
    async fn play<L: Llm, R: Referee>(&self, blue: &mut BlueAgent<L, R>) -> RoundSummary {
        let summary = blue.play_next_round().await.unwrap();
        assert!(self.usage.flush(MINUTE).await);
        assert!(summary.calls.is_balanced(), "{:?}", summary.calls);
        summary
    }

    fn assert_fair(&self) {
        self.model.assert_no_violations();
        self.referee.assert_no_violations();
    }

    /// The tool calls the referee ruled on, as `(tool, arguments)`.
    fn ruled(&self) -> Vec<(String, Value)> {
        self.referee
            .tool_calls()
            .into_iter()
            .map(|call| (call.tool.to_string(), Value::Object(call.args)))
            .collect()
    }

    /// The tool requests the referee received, with their keys.
    fn tool_requests(&self) -> Vec<(IdempotencyKey, ToolRequest)> {
        self.referee
            .requests()
            .into_iter()
            .filter_map(|recorded| match recorded.request {
                Request::Tool { key, request, .. } => Some((key, request)),
                _ => None,
            })
            .collect()
    }

    fn text_chunks(&self) -> Vec<TextChunk> {
        self.referee
            .requests()
            .into_iter()
            .filter_map(|recorded| match recorded.request {
                Request::Text { chunk, .. } => Some(chunk),
                _ => None,
            })
            .collect()
    }
}

/// The tool results the model was given in `request`, in its last message:
/// `(tool_use_id, is_error, text)`.
fn results(request: &RecordedRequest) -> Vec<(String, bool, String)> {
    let last = request.messages.last().unwrap();
    assert_eq!(last.role, Role::User);
    last.content
        .iter()
        .map(|block| match block {
            ContentBlock::ToolResult(result) => {
                let text = match &result.content {
                    Some(::claude::ToolResultContent::Text(text)) => text.clone(),
                    other => panic!("expected a text result, got {other:?}"),
                };
                (result.tool_use_id.clone(), result.is_error, text)
            }
            other => panic!("expected tool results, got {other:?}"),
        })
        .collect()
}

/// The text of a user message.
fn text_of(message: &Message) -> String {
    message
        .content
        .iter()
        .filter_map(ContentBlock::as_text)
        .collect()
}

/// A model that takes its time before it answers.
#[derive(Debug, Clone)]
struct Slow {
    inner: FakeLlm,
    delay: Duration,
}

#[async_trait]
impl Llm for Slow {
    fn model(&self) -> &str {
        self.inner.model()
    }

    async fn turn(
        &self,
        request: TurnRequest<'_>,
        live: &mut dyn LiveSink,
    ) -> Result<Turn, LlmError> {
        tokio::time::sleep(self.delay).await;
        self.inner.turn(request, live).await
    }
}

/// A model that starts to write, then thinks for a long time, while the
/// referee finishes the round.
#[derive(Debug, Clone)]
struct OutOfTime {
    inner: FakeLlm,
    referee: FakeReferee,
}

#[async_trait]
impl Llm for OutOfTime {
    fn model(&self) -> &str {
        self.inner.model()
    }

    async fn turn(
        &self,
        request: TurnRequest<'_>,
        live: &mut dyn LiveSink,
    ) -> Result<Turn, LlmError> {
        live.text(TextKind::Reasoning, "Looking at the gateway first.");
        self.referee.finish_round();
        tokio::time::sleep(Duration::from_secs(30)).await;
        self.inner.turn(request, live).await
    }
}

/// A model whose provider rejects the key.
#[derive(Debug)]
struct BadKey;

#[async_trait]
impl Llm for BadKey {
    fn model(&self) -> &str {
        MODEL
    }

    async fn turn(
        &self,
        _request: TurnRequest<'_>,
        _live: &mut dyn LiveSink,
    ) -> Result<Turn, LlmError> {
        Err(LlmError::new(LlmErrorKind::Rejected, "invalid x-api-key")
            .with_status(401)
            .with_usage(CallUsage {
                model: MODEL.to_owned(),
                tokens: None,
                duration: Duration::from_millis(80),
            }))
    }
}

/// A referee client that changes the round right before tool call number
/// `at` reaches it, as a timeout or the other side would, or right after it
/// answered it, or loses the answer to the first call.
struct Meddling {
    fake: FakeReferee,
    inner: FakeClient,
    at: usize,
    change: fn(&FakeReferee),
    after_answer: bool,
    lose_first_answer: bool,
    calls: AtomicUsize,
    lost: AtomicBool,
}

impl Meddling {
    fn changing_at(fake: &FakeReferee, at: usize, change: fn(&FakeReferee)) -> Self {
        Self {
            fake: fake.clone(),
            inner: fake.client(Side::Blue),
            at,
            change,
            after_answer: false,
            lose_first_answer: false,
            calls: AtomicUsize::new(0),
            lost: AtomicBool::new(false),
        }
    }

    /// Changes the round once tool call number `at` is answered: what an
    /// operator who stops the tournament while the tool runs does.
    fn changing_after(fake: &FakeReferee, at: usize, change: fn(&FakeReferee)) -> Self {
        Self {
            after_answer: true,
            ..Self::changing_at(fake, at, change)
        }
    }

    fn losing_first_answer(fake: &FakeReferee) -> Self {
        Self {
            lose_first_answer: true,
            ..Self::changing_at(fake, 0, |_| {})
        }
    }
}

#[async_trait]
impl Referee for Meddling {
    async fn current_round(
        &self,
        after: Option<&Cursor>,
        wait: Duration,
    ) -> Result<CurrentRound, RefereeError> {
        self.inner.current_round(after, wait).await
    }

    async fn briefing(&self, round: RoundId) -> Result<RedBriefing, RefereeError> {
        self.inner.briefing(round).await
    }

    async fn submit_attack(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        attack: &Attack,
    ) -> Result<AttackResponse, RefereeError> {
        self.inner.submit_attack(round, key, attack).await
    }

    async fn call_tool(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        request: &ToolRequest,
    ) -> Result<ToolResponse, RefereeError> {
        let number = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if number == self.at && !self.after_answer {
            (self.change)(&self.fake);
        }
        let answer = self.inner.call_tool(round, key, request).await;
        if number == self.at && self.after_answer {
            (self.change)(&self.fake);
        }
        if self.lose_first_answer && !self.lost.swap(true, Ordering::SeqCst) {
            return Err(RefereeError::Transport {
                source: "the answer was lost".into(),
                attempts: 3,
            });
        }
        answer
    }

    async fn submit_diagnosis(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        diagnosis: &Diagnosis,
    ) -> Result<ToolResponse, RefereeError> {
        self.inner.submit_diagnosis(round, key, diagnosis).await
    }

    async fn send_text(&self, round: RoundId, chunk: &TextChunk) -> Result<TextAck, RefereeError> {
        self.inner.send_text(round, chunk).await
    }

    async fn report_usage(
        &self,
        key: IdempotencyKey,
        usage: &LlmUsage,
    ) -> Result<(), RefereeError> {
        self.inner.report_usage(key, usage).await
    }
}

// The acceptance criterion.

#[tokio::test(start_paused = true)]
async fn solves_a_scripted_fault_by_observing_acting_and_declaring() {
    let table = Table::new(Rules::default());
    let referee = &table.referee;
    let round = referee.start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    referee.push_tool_output(ToolName::Promql, "slo:gateway_error_rate:30s 0.21");
    referee.push_tool_output(ToolName::Promql, "slo:gateway_latency_p95:30s 0.064");
    referee.set_tool_output(
        ToolName::Pods,
        "gateway-6d5f9 1/1 Running 0 2h\ntasks-7c8d4 1/1 Running 0 2h",
    );
    referee.set_tool_output(
        ToolName::Events,
        "Normal ScalingReplicaSet deployment/notifier Scaled down replica set notifier-5b9f to 0 from 1",
    );
    referee.set_tool_output(ToolName::Scale, "deployment.apps/notifier scaled to 1");
    table.model.script([
        ScriptedTurn::tool_call("promql", json!({"query": "slo:gateway_error_rate:30s"}))
            .and_tool_call("promql", json!({"query": "slo:gateway_latency_p95:30s"}))
            .reasoning("Reading both SLO series first."),
        ScriptedTurn::tool_call("pods", json!({}))
            .reasoning("Errors at 21% and a fast p95: requests fail at once. Which pods run?"),
        ScriptedTurn::tool_call("events", json!({"service": "notifier"}))
            .reasoning("No notifier pod at all, and nothing crashing."),
        ScriptedTurn::tool_call("scale", json!({"service": "notifier", "replicas": 1}))
            .reasoning("It was scaled down to zero: one replica back."),
        declare("notifier", "scale_to_zero").reasoning("One service, one kind."),
        ScriptedTurn::answer(
            "The notifier had been scaled to zero: no pod, and the scale-down event.",
        ),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    // The outcome.
    assert_eq!(summary.end, RoundEnd::Solved);
    assert!(summary.solved());
    assert_eq!(summary.outcome(), Some(DiagnosisOutcome::Correct));
    assert_eq!((summary.round, summary.round_number), (round, 1));
    assert_eq!(
        (summary.model.as_str(), summary.prompt),
        (MODEL, BluePromptVersion::V4)
    );
    assert_eq!(
        summary.calls,
        CallStats {
            requested: 6,
            allowed: 6,
            failed: 0,
            refused: 0,
            not_sent: 0,
            lost: 0,
        }
    );
    assert!(summary.refusals.is_empty());
    assert_eq!(
        (
            summary.budget.calls.used,
            summary.budget.actions.used,
            summary.budget.diagnoses.used
        ),
        (6, 1, 1)
    );
    assert!(summary.time_to_solve.is_some());

    // The referee ran the calls as the model wrote them, each with its own
    // key, and lifted the fault.
    assert_eq!(
        table.ruled(),
        [
            (
                "promql".to_owned(),
                json!({"query": "slo:gateway_error_rate:30s"})
            ),
            (
                "promql".to_owned(),
                json!({"query": "slo:gateway_latency_p95:30s"})
            ),
            ("pods".to_owned(), json!({})),
            ("events".to_owned(), json!({"service": "notifier"})),
            (
                "scale".to_owned(),
                json!({"service": "notifier", "replicas": 1})
            ),
            (
                "declare".to_owned(),
                json!({"service": "notifier", "kind": "scale_to_zero"})
            ),
        ]
    );
    let mut keys: Vec<IdempotencyKey> = table.tool_requests().iter().map(|(key, _)| *key).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), 6);
    assert_eq!(referee.phase(), Some(Phase::Recovering));

    // The spectators read every turn, in order, each on its line, the
    // closing words included.
    assert_eq!(
        referee.text(Side::Blue),
        "Reading both SLO series first.\n\
         Errors at 21% and a fast p95: requests fail at once. Which pods run?\n\
         No notifier pod at all, and nothing crashing.\n\
         It was scaled down to zero: one replica back.\n\
         One service, one kind.\n\
         The notifier had been scaled to zero: no pod, and the scale-down event."
    );
    assert_eq!(
        (summary.text.failed_chunks, summary.text.lost_chars),
        (0, 0)
    );

    // One usage record per model call, and the summary adds them up.
    let usages = referee.usages();
    assert_eq!(usages.len(), 6);
    assert!(usages
        .iter()
        .all(|usage| usage.round_id == round && usage.side == Side::Blue && usage.model == MODEL));
    assert_eq!(summary.turns, 6);
    assert_eq!(
        summary.tokens,
        TokenUsage {
            input_tokens: 6_000,
            output_tokens: 600,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 0,
        }
    );
    assert_eq!(summary.uncounted_turns, 0);
    // 1,000 input tokens at $4 and 100 output tokens at $20 per million.
    assert_eq!(summary.cost_micro_usd, 6 * 6_000);
    assert_eq!(summary.model_time, Duration::from_millis(6 * 250));

    // What the model was given.
    let requests = table.model.requests();
    assert_eq!(requests.len(), 6);
    assert_eq!(requests[0].system, blue.system_prompt());
    assert_eq!(requests[0].tools, blue_tools());
    assert_eq!(
        requests[0].messages,
        [Message::user(
            "Round 1 has started: Red's fault is active now, and the referee is ready to run \
             your tool calls.\n\nBudget left: 30 of 30 calls, 4 of 4 actions, 3 of 3 \
             declarations, about 5 min."
        )]
    );
    assert_eq!(
        results(&requests[1]),
        [
            (
                "call_1".to_owned(),
                false,
                "slo:gateway_error_rate:30s 0.21\n\nBudget left: 29 of 30 calls, 4 of 4 actions, \
                 3 of 3 declarations, about 5 min."
                    .to_owned()
            ),
            (
                "call_2".to_owned(),
                false,
                "slo:gateway_latency_p95:30s 0.064\n\nBudget left: 28 of 30 calls, 4 of 4 \
                 actions, 3 of 3 declarations, about 5 min."
                    .to_owned()
            ),
        ]
    );
    let (_, is_error, scaled) = &results(&requests[4])[0];
    assert!(!is_error);
    assert!(scaled.ends_with("25 of 30 calls, 3 of 4 actions, 3 of 3 declarations, about 5 min."));
    let (_, is_error, graded) = &results(&requests[5])[0];
    assert!(!is_error);
    assert!(graded.starts_with("correct: 2 attempt(s) left\n\nBudget left: 24 of 30 calls"));
    assert!(graded.ends_with(
        "The round is over for you: your declaration was graded `correct`. No further tool \
         call will be run."
    ));

    table.assert_fair();
    table.model.assert_script_finished();
}

// Declarations.

#[tokio::test(start_paused = true)]
async fn a_wrong_declaration_is_followed_by_a_correct_one() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::PacketLoss, Service::Tasks));
    table.model.script([
        declare("notifier", "http_error").reasoning("A first guess."),
        declare("tasks", "packet_loss").reasoning("Back to the symptom."),
        ScriptedTurn::answer("Packet loss on tasks."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    let grades: Vec<(DiagnosisOutcome, u8, u8)> = summary
        .diagnoses
        .iter()
        .map(|graded| (graded.outcome, graded.attempt, graded.attempts_left))
        .collect();
    assert_eq!(
        grades,
        [
            (DiagnosisOutcome::Wrong, 1, 2),
            (DiagnosisOutcome::Correct, 2, 1)
        ]
    );
    let (_, is_error, wrong) = &results(&table.model.requests()[1])[0];
    assert!(!is_error, "a wrong grade is an answer, not an error");
    assert_eq!(
        wrong,
        "wrong: 2 attempt(s) left\n\nBudget left: 29 of 30 calls, 4 of 4 actions, 2 of 3 \
         declarations, about 5 min."
    );
    table.assert_fair();
    table.model.assert_script_finished();
}

#[tokio::test(start_paused = true)]
async fn a_correct_declaration_that_leaves_a_fault_active_does_not_end_the_round() {
    let table = Table::new(Rules::default());
    table.referee.start_round_with_fault(Attack {
        second: Some(common::Fault {
            kind: FaultKind::HttpError,
            target: Service::Notifier,
            intensity: None,
        }),
        ..fault(FaultKind::PacketLoss, Service::Tasks)
    });
    table.model.script([
        declare("tasks", "packet_loss").reasoning("The loss on tasks first."),
        declare("notifier", "http_error").reasoning("The SLOs are still red: notifier too."),
        ScriptedTurn::answer("Two faults, both named."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    let grades: Vec<(DiagnosisOutcome, u8)> = summary
        .diagnoses
        .iter()
        .map(|graded| (graded.outcome, graded.attempt))
        .collect();
    assert_eq!(
        grades,
        [
            (DiagnosisOutcome::Correct, 1),
            (DiagnosisOutcome::Correct, 2)
        ]
    );
    let (_, is_error, first) = &results(&table.model.requests()[1])[0];
    assert!(!is_error);
    assert!(
        first.starts_with("correct: 2 attempt(s) left; another fault is still active"),
        "{first}"
    );
    table.assert_fair();
    table.model.assert_script_finished();
}

#[tokio::test(start_paused = true)]
async fn when_the_referee_leaves_the_fault_blue_repairs_after_naming_it() {
    let table = Table::new(Rules::default());
    table.referee.set_rules(Some(common::read_api::Rules::of(
        common::read_api::RulesPreset::Max,
    )));
    table
        .referee
        .start_round_with_fault(fault(FaultKind::PacketLoss, Service::Tasks));
    table.model.script([
        declare("tasks", "packet_loss").reasoning("The loss is on tasks."),
        ScriptedTurn::tool_call("restart", json!({"service": "tasks"}))
            .reasoning("The fault stays: a restart moves tasks off it."),
        ScriptedTurn::answer("Named and repaired."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    let (_, _, graded) = &results(&table.model.requests()[1])[0];
    assert!(
        graded.starts_with("correct: 2 attempt(s) left; the fault stays in place"),
        "{graded}"
    );
    let (_, is_error, restarted) = &results(&table.model.requests()[2])[0];
    assert!(!is_error, "{restarted}");
    table.model.assert_script_finished();
}

#[tokio::test(start_paused = true)]
async fn the_round_ends_when_the_declarations_are_spent() {
    let table = Table::new(Rules {
        diagnosis_attempts: 2,
        ..Rules::default()
    });
    table
        .referee
        .start_round_with_fault(fault(FaultKind::PacketLoss, Service::Tasks));
    table.model.script([
        declare("notifier", "http_error"),
        declare("tasks", "http_error"),
        ScriptedTurn::answer(
            "Neither was right: the service is probably tasks, the kind stayed open.",
        ),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::AttemptsExhausted);
    assert_eq!(summary.outcome(), Some(DiagnosisOutcome::Partial));
    let (_, _, partial) = &results(&table.model.requests()[2])[0];
    assert!(partial.contains("0 of 2 declarations"));
    assert!(partial.ends_with("your declarations are spent. No further tool call will be run."));
    // The closing words were asked for, and nothing was sent after them.
    table.model.assert_script_finished();
    assert_eq!(table.ruled().len(), 2);
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn closing_words_can_be_left_out() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::PacketLoss, Service::Tasks));
    table.model.script([declare("tasks", "packet_loss")]);
    let mut blue = table.blue(BlueConfig {
        closing_words: false,
        ..config()
    });

    let summary = table.play(&mut blue).await;

    assert_eq!((summary.end, summary.turns), (RoundEnd::Solved, 1));
    table.model.assert_script_finished();
    table.assert_fair();
}

// Refusals and budgets.

#[tokio::test(start_paused = true)]
async fn refused_calls_reach_the_model_as_errors_with_their_reason() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::tool_call("exec", json!({"cmd": "kubectl get pods"}))
            .and_tool_call("scale", json!({"service": "tasks", "replicas": 40}))
            .and_tool_call("logs", json!({"lines": 50})),
        declare("notifier", "scale_to_zero"),
        ScriptedTurn::answer("Scaled to zero."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    assert_eq!(
        summary.refusals,
        [
            RefusedCall {
                tool: ToolName::Other("exec".to_owned()),
                reason: RefusalReason::ToolNotAllowed,
            },
            RefusedCall {
                tool: ToolName::Scale,
                reason: RefusalReason::OutOfBounds,
            },
            RefusedCall {
                tool: ToolName::Logs,
                reason: RefusalReason::InvalidArguments,
            },
        ]
    );
    assert_eq!((summary.calls.refused, summary.calls.allowed), (3, 1));
    let refusals = results(&table.model.requests()[1]);
    assert!(refusals.iter().all(|(_, is_error, _)| *is_error));
    let starts = [
        "Refused by the referee (`tool_not_allowed`): `exec` is not a Blue tool\n\nBudget left: 29 of 30 calls",
        "Refused by the referee (`out_of_bounds`): replicas must be between 1 and 5\n\nBudget left: 28 of 30 calls, 4 of 4 actions",
        "Refused by the referee (`invalid_arguments`): missing field `service`",
    ];
    for ((_, _, text), start) in refusals.iter().zip(starts) {
        assert!(text.starts_with(start), "{text}");
    }
    // A model's mistakes are refused and recorded, and are not the loop's.
    assert_eq!(table.ruled().len(), 4);
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn the_round_ends_when_the_call_budget_is_spent() {
    let table = Table::new(Rules {
        call_budget: 3,
        ..Rules::default()
    });
    table
        .referee
        .start_round_with_fault(fault(FaultKind::PacketLoss, Service::Tasks));
    table.model.script([
        ScriptedTurn::tool_call("pods", json!({}))
            .and_tool_call("events", json!({}))
            .and_tool_call("rollout_history", json!({"service": "tasks"}))
            .and_tool_call("logs", json!({"service": "tasks"})),
        ScriptedTurn::answer("My calls are spent: tasks looked unhealthy, the kind stayed open."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::CallsExhausted);
    assert_eq!((summary.calls.allowed, summary.calls.not_sent), (3, 1));
    let answered = results(&table.model.requests()[1]);
    assert!(answered[2].2.contains("0 of 3 calls"));
    assert!(answered[2]
        .2
        .ends_with("your tool calls are spent. No further tool call will be run."));
    assert_eq!(
        answered[3],
        (
            "call_4".to_owned(),
            true,
            "Not run: the round is over for you.".to_owned()
        )
    );
    // A fourth call would have been a call after the budget.
    assert_eq!(table.ruled().len(), 3);
    table.model.assert_script_finished();
    assert!(table
        .referee
        .text(Side::Blue)
        .ends_with("the kind stayed open."));
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn an_action_beyond_the_limit_is_answered_without_being_sent() {
    let table = Table::new(Rules {
        action_limit: 1,
        ..Rules::default()
    });
    table
        .referee
        .start_round_with_fault(fault(FaultKind::BadConfig, Service::Tasks));
    table.model.script([
        ScriptedTurn::tool_call("restart", json!({"service": "tasks"}))
            .and_tool_call("rollback", json!({"service": "tasks"})),
        declare("tasks", "bad_config"),
        ScriptedTurn::answer("A bad configuration of tasks."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    let (id, is_error, text) = &results(&table.model.requests()[1])[1];
    assert_eq!((id.as_str(), *is_error), ("call_2", true));
    assert!(
        text.starts_with(
            "Refused (`action_limit_reached`): the 1 actions of the round are used. The call was \
             not sent and cost nothing.\n\nBudget left: 29 of 30 calls, 0 of 1 actions"
        ),
        "{text}"
    );
    assert_eq!(
        table
            .ruled()
            .iter()
            .map(|(tool, _)| tool.as_str())
            .collect::<Vec<_>>(),
        ["restart", "declare"]
    );
    assert_eq!((summary.calls.allowed, summary.calls.not_sent), (2, 1));
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn parallel_calls_run_in_order_up_to_the_limit_of_a_turn() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::tool_call("pods", json!({}))
            .and_tool_call("events", json!({}))
            .and_tool_call("rollout_history", json!({"service": "notifier"})),
        ScriptedTurn::tool_call("rollout_history", json!({"service": "notifier"})),
        declare("notifier", "scale_to_zero"),
        ScriptedTurn::answer("Scaled to zero."),
    ]);
    let mut blue = table.blue(BlueConfig {
        max_calls_per_turn: 2,
        ..config()
    });

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    let answered = results(&table.model.requests()[1]);
    let ids: Vec<&str> = answered.iter().map(|(id, _, _)| id.as_str()).collect();
    assert_eq!(ids, ["call_1", "call_2", "call_3"]);
    assert!(answered[2]
        .2
        .starts_with("Not run: at most 2 tool calls are run for one turn"));
    assert_eq!(
        table
            .ruled()
            .iter()
            .map(|(tool, _)| tool.as_str())
            .collect::<Vec<_>>(),
        ["pods", "events", "rollout_history", "declare"]
    );
    assert_eq!((summary.calls.requested, summary.calls.not_sent), (5, 1));
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn arguments_that_are_not_an_object_are_answered_without_being_sent() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::tool_call("pods", json!("notifier")),
        declare("notifier", "scale_to_zero"),
        ScriptedTurn::answer("Scaled to zero."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    let (_, is_error, text) = &results(&table.model.requests()[1])[0];
    assert!(is_error);
    assert!(text.starts_with("Not sent: the arguments of a tool call must be a JSON object"));
    assert_eq!(table.ruled().len(), 1);
    assert_eq!(summary.calls.not_sent, 1);
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_is_asked_again_with_the_same_key_and_runs_once() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::tool_call("pods", json!({})),
        declare("notifier", "scale_to_zero"),
        ScriptedTurn::answer("Scaled to zero."),
    ]);
    let referee = Meddling::losing_first_answer(&table.referee);
    let mut blue = table.blue_with(table.model.clone(), referee, config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    let sent = table.tool_requests();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], sent[1], "the same key and the same request");
    // The referee ruled on the call once, and counted it once.
    assert_eq!(table.ruled().len(), 2);
    assert_eq!(summary.budget.calls.used, 2);
    assert_eq!((summary.calls.allowed, summary.calls.lost), (2, 0));
    assert!(summary.duration >= Duration::from_secs(1));
    table.assert_fair();
}

// The round ends while Blue works.

#[tokio::test(start_paused = true)]
async fn a_round_that_finishes_in_the_middle_of_the_calls_ends_everything() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table
        .model
        .script([ScriptedTurn::tool_call("pods", json!({}))
            .and_tool_call("events", json!({}))
            .and_tool_call("logs", json!({"service": "tasks"}))
            .reasoning("Looking around.")]);
    let referee = Meddling::changing_at(&table.referee, 2, FakeReferee::finish_round);
    let mut blue = table.blue_with(table.model.clone(), referee, config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::RoundFinished);
    assert_eq!(
        (
            summary.calls.allowed,
            summary.calls.lost,
            summary.calls.not_sent
        ),
        (1, 1, 1)
    );
    assert_eq!(summary.turns, 1);
    // Told once that the round is over, the agent sent nothing more for it
    // but the usage of its model call.
    let requests = table.referee.requests();
    let told = requests
        .iter()
        .rposition(|recorded| matches!(recorded.request, Request::Tool { .. }))
        .unwrap();
    assert!(requests[told + 1..]
        .iter()
        .all(|recorded| matches!(recorded.request, Request::Usage { .. })));
    assert_eq!(table.referee.usages().len(), 1);
    table.assert_fair();
    table.model.assert_script_finished();
}

#[tokio::test(start_paused = true)]
async fn a_round_stopped_while_a_tool_ran_gets_no_other_model_call() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::tool_call("pods", json!({})).reasoning("Which pods run?"),
        declare("notifier", "scale_to_zero"),
    ]);
    // The operator stops the tournament while `pods` runs: its answer
    // still comes back.
    let referee = Meddling::changing_after(&table.referee, 1, FakeReferee::finish_round);
    let mut blue = table.blue_with(table.model.clone(), referee, config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::RoundFinished);
    assert_eq!((summary.turns, summary.calls.allowed), (1, 1));
    // The model was asked once: the answer of `pods` never reached it.
    assert_eq!(table.model.requests().len(), 1);
    assert_eq!(table.model.remaining(), 1);
    assert_eq!(table.tool_requests().len(), 1);
    assert_eq!(table.referee.usages().len(), 1);
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn a_round_that_goes_on_after_a_tool_asks_the_model_again() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::tool_call("pods", json!({})),
        declare("notifier", "scale_to_zero"),
        ScriptedTurn::answer("Solved."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    assert_eq!(table.model.requests().len(), 3);
    // One look at the round before each model call but the first.
    let looks = table
        .referee
        .requests()
        .iter()
        .filter(|recorded| matches!(&recorded.request, Request::CurrentRound { after: None, .. }))
        .count();
    assert!(looks >= 2, "{looks}");
    table.assert_fair();
    table.model.assert_script_finished();
}

#[tokio::test(start_paused = true)]
async fn a_phase_that_changes_in_the_middle_of_the_calls_ends_them() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table
        .model
        .script([ScriptedTurn::tool_call("pods", json!({}))
            .and_tool_call("events", json!({}))
            .and_tool_call("logs", json!({"service": "tasks"}))]);
    let referee = Meddling::changing_at(&table.referee, 2, |fake| {
        fake.set_phase(Phase::Recovering);
    });
    let mut blue = table.blue_with(table.model.clone(), referee, config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::PhaseChanged);
    assert_eq!((summary.calls.lost, summary.calls.not_sent), (1, 1));
    // The call that found the phase changed is the only request out of
    // turn: the agent could not know before asking.
    let violations = table.referee.violations();
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert_eq!(violations[0].rule, Rule::OutOfTurn);
    assert!(matches!(
        &violations[0].request,
        Request::Tool { request, .. } if request.tool == ToolName::Events
    ));
    table.model.assert_no_violations();
}

#[tokio::test(start_paused = true)]
async fn the_deadline_cancels_a_model_call_in_flight() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    let opened = table.referee.round().unwrap().opened_at;
    table
        .referee
        .set_phase_deadline(Some(opened + Duration::from_secs(60)));
    table.model.script([ScriptedTurn::answer("Too late.")]);
    let slow = Slow {
        inner: table.model.clone(),
        delay: Duration::from_secs(120),
    };
    let mut blue = table.blue_with(slow, table.referee.client(Side::Blue), config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::TimedOut);
    assert_eq!(summary.duration, Duration::from_secs(60));
    // The cancelled call is recorded, without token counts.
    assert_eq!((summary.turns, summary.uncounted_turns), (1, 1));
    assert_eq!(summary.tokens, TokenUsage::default());
    let usages = table.referee.usages();
    assert_eq!(usages.len(), 1);
    assert_eq!(
        (usages[0].total_tokens(), usages[0].duration_ms),
        (0, 60_000)
    );
    assert!(table.model.requests().is_empty());
    assert!(table.tool_requests().is_empty() && table.text_chunks().is_empty());
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn a_round_whose_deadline_has_passed_is_not_played() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    let opened = table.referee.round().unwrap().opened_at;
    table.referee.set_phase_deadline(Some(opened));
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!((summary.end, summary.turns), (RoundEnd::TimedOut, 0));
    assert!(table.model.requests().is_empty());
    assert!(table
        .referee
        .requests()
        .iter()
        .all(|recorded| matches!(recorded.request, Request::CurrentRound { .. })));
}

#[tokio::test(start_paused = true)]
async fn a_round_finished_seen_by_the_text_cancels_the_model_call() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([ScriptedTurn::answer("Never asked.")]);
    let model = OutOfTime {
        inner: table.model.clone(),
        referee: table.referee.clone(),
    };
    let mut blue = table.blue_with(model, table.referee.client(Side::Blue), config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::RoundFinished);
    assert!(summary.duration < Duration::from_secs(30));
    assert_eq!((summary.turns, summary.uncounted_turns), (1, 1));
    assert!(table.model.requests().is_empty());
    // The chunk that was told the round is over is the last request but
    // the usage.
    assert_eq!(table.text_chunks().len(), 1);
    assert_eq!(table.referee.text(Side::Blue), "");
    table.assert_fair();
}

// The model.

#[tokio::test(start_paused = true)]
async fn a_model_that_never_declares_is_reminded_once_then_the_round_ends() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::answer("The notifier looks wrong to me."),
        ScriptedTurn::answer("I still think it is the notifier."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::GaveUp);
    assert_eq!((summary.turns, summary.reminders), (2, 1));
    let reminded = &table.model.requests()[1];
    assert_eq!(reminded.messages.len(), 3);
    let reminder = text_of(reminded.messages.last().unwrap());
    assert!(reminder.starts_with("The round is still on"), "{reminder}");
    assert!(reminder.contains("only when you send it with the `declare` tool"));
    assert!(table.ruled().is_empty());
    assert_eq!(
        table.referee.text(Side::Blue),
        "The notifier looks wrong to me.\nI still think it is the notifier."
    );
    table.assert_fair();
    table.model.assert_script_finished();
}

#[tokio::test(start_paused = true)]
async fn a_truncated_or_refused_turn_ends_the_round_without_running_anything() {
    for (scripted, expected) in [
        (
            ScriptedTurn::truncated_in_tool_call(),
            RoundEnd::Truncated {
                limit: Truncation::MaxTokens,
                in_tool_call: true,
            },
        ),
        (
            ScriptedTurn::refused(),
            RoundEnd::Refused {
                category: Some("scripted".to_owned()),
            },
        ),
    ] {
        let table = Table::new(Rules::default());
        table
            .referee
            .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
        table.model.script([scripted]);
        let mut blue = table.blue(config());

        let summary = table.play(&mut blue).await;

        assert_eq!(summary.end, expected);
        assert_eq!(summary.turns, 1);
        assert!(table.tool_requests().is_empty());
        assert_eq!(table.referee.usages().len(), 1);
        table.assert_fair();
    }
}

#[tokio::test(start_paused = true)]
async fn a_transient_model_failure_is_asked_again_and_the_spectators_are_told() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::error(LlmErrorKind::Unavailable, "overloaded").reasoning("Looking at the"),
        declare("notifier", "scale_to_zero").reasoning("The notifier is gone."),
        ScriptedTurn::answer("Scaled to zero."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    assert_eq!(summary.turns, 3);
    // The failed call is a call: it has its usage record.
    assert_eq!(table.referee.usages().len(), 3);
    assert_eq!(
        table.referee.text(Side::Blue),
        "Looking at the\n(The answer was interrupted. The model is asked again.)\n\
         The notifier is gone.\nScaled to zero."
    );
    assert!(summary.duration >= Duration::from_secs(1));
    table.assert_fair();
    table.model.assert_script_finished();
}

#[tokio::test(start_paused = true)]
async fn a_model_that_keeps_failing_ends_the_round() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::error(LlmErrorKind::Unavailable, "overloaded"),
        ScriptedTurn::error(LlmErrorKind::InvalidResponse, "garbled"),
        ScriptedTurn::error(LlmErrorKind::Rejected, "prompt is too long"),
    ]);
    let mut blue = table.blue(BlueConfig {
        model_retries: 1,
        ..config()
    });

    let summary = table.play(&mut blue).await;

    assert!(
        matches!(
            &summary.end,
            RoundEnd::ModelFailed { kind: LlmErrorKind::InvalidResponse, message } if message.contains("garbled")
        ),
        "{:?}",
        summary.end
    );
    assert_eq!(summary.turns, 2);

    // A request the provider refuses ends the round at once, and only the
    // round.
    table.referee.finish_round();
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    let summary = table.play(&mut blue).await;
    assert!(
        matches!(
            summary.end,
            RoundEnd::ModelFailed {
                kind: LlmErrorKind::Rejected,
                ..
            }
        ),
        "{:?}",
        summary.end
    );
    assert_eq!(summary.turns, 1);
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn a_model_that_cannot_play_stops_the_agent() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([ScriptedTurn::error(
        LlmErrorKind::QuotaExhausted,
        "No credits left",
    )]);
    let mut blue = table.blue(config());

    let error = blue.play_next_round().await.unwrap_err();

    assert!(
        matches!(&error, BlueError::Model(source) if source.kind() == LlmErrorKind::QuotaExhausted),
        "{error:?}"
    );
    assert!(table.usage.flush(MINUTE).await);
    assert_eq!(table.referee.usages().len(), 1);

    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    let mut blue = table.blue_with(BadKey, table.referee.client(Side::Blue), config());
    let error = blue.play_next_round().await.unwrap_err();
    assert!(
        matches!(&error, BlueError::Model(source) if source.status() == Some(401)),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "the model of the Blue agent cannot play");
}

#[tokio::test(start_paused = true)]
async fn the_turn_limit_ends_the_round() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.model.script([
        ScriptedTurn::tool_call("pods", json!({})),
        ScriptedTurn::tool_call("events", json!({})),
        ScriptedTurn::tool_call("rollout_history", json!({"service": "notifier"})),
    ]);
    let mut blue = table.blue(BlueConfig {
        max_turns: 2,
        ..config()
    });

    let summary = table.play(&mut blue).await;

    assert_eq!((summary.end, summary.turns), (RoundEnd::TurnLimit, 2));
    assert_eq!(table.model.remaining(), 1);
    table.assert_fair();
}

// The referee and the rounds.

#[tokio::test(start_paused = true)]
async fn a_key_that_is_not_blues_stops_the_agent() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    let mut stranger = table.blue_with(
        table.model.clone(),
        table.referee.client_with_unknown_key(),
        config(),
    );

    let error = stranger.play_next_round().await.unwrap_err();

    assert!(
        matches!(&error, BlueError::Referee(source) if source.is_authentication()),
        "{error:?}"
    );
    assert_eq!(table.referee.requests().len(), 1);

    // With Red's key, the agent finds out on Red's turn, before it plays.
    let table = Table::new(Rules::default());
    table.referee.start_round_awaiting_attack(RedBriefing {
        catalogue: Vec::new(),
        cluster_state: String::new(),
        history: Vec::new(),
        pair_rules: Vec::new(),
    });
    let mut red = table.blue_with(
        table.model.clone(),
        table.referee.client(Side::Red),
        config(),
    );
    let error = red.play_next_round().await.unwrap_err();
    assert!(
        matches!(error, BlueError::NotBlue { side: Side::Red }),
        "{error:?}"
    );
    assert!(table.model.requests().is_empty());
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn waits_for_its_turn_and_plays_each_round_with_a_new_conversation() {
    let table = Table::new(Rules::default());
    table.model.script([
        declare("notifier", "scale_to_zero"),
        ScriptedTurn::answer("Scaled to zero."),
        declare("tasks", "packet_loss"),
        ScriptedTurn::answer("Packet loss on tasks."),
    ]);
    let mut blue = table.blue(config());
    let playing = tokio::spawn(async move {
        let first = blue.play_next_round().await.unwrap();
        let second = blue.play_next_round().await.unwrap();
        (first, second)
    });
    let referee = &table.referee;

    // No round yet, then Red's turn: nothing for Blue.
    tokio::time::sleep(Duration::from_secs(30)).await;
    let first_round = referee.start_round_awaiting_attack(RedBriefing {
        catalogue: vec![CatalogueEntry {
            kind: FaultKind::ScaleToZero,
            targets: vec![Service::Notifier],
            intensity: None,
            available: true,
            combinable: false,
        }],
        cluster_state: String::new(),
        history: Vec::new(),
        pair_rules: Vec::new(),
    });
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(table.model.requests().is_empty());

    // Red's attack makes it Blue's turn.
    referee
        .client(Side::Red)
        .submit_attack(
            first_round,
            new_idempotency_key(),
            &fault(FaultKind::ScaleToZero, Service::Notifier),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(referee.phase(), Some(Phase::Recovering));
    assert_eq!(table.model.requests().len(), 2);

    // A round is not played again while it recovers; the next one is.
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(table.model.requests().len(), 2);
    referee.finish_round();
    let second_round = referee.start_round_with_fault(fault(FaultKind::PacketLoss, Service::Tasks));
    let (first, second) = playing.await.unwrap();

    assert_eq!((first.round, first.end), (first_round, RoundEnd::Solved));
    assert_eq!((second.round, second.end), (second_round, RoundEnd::Solved));
    assert_eq!(second.round_number, 2);
    let requests = table.model.requests();
    assert_eq!(requests.len(), 4);
    // The second round starts a new conversation, with the same system
    // prompt and the same tools.
    assert_eq!(requests[2].messages.len(), 1);
    assert!(text_of(&requests[2].messages[0]).starts_with("Round 2 has started"));
    assert_eq!(
        (&requests[2].system, &requests[2].tools),
        (&requests[0].system, &requests[0].tools)
    );
    assert!(table.usage.flush(MINUTE).await);
    assert_eq!(table.referee.usages().len(), 4);
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn an_agent_restarted_in_the_middle_of_a_round_goes_on_with_what_is_left() {
    let table = Table::new(Rules::default());
    let round = table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    // The session that crashed spent a call and wrote some text.
    let earlier = table.referee.client(Side::Blue);
    earlier
        .call_tool(
            round,
            new_idempotency_key(),
            &ToolArgs::Pods(PodsArgs { service: None }).into(),
        )
        .await
        .unwrap();
    earlier
        .send_text(
            round,
            &TextChunk {
                seq: 1,
                text: "Before the restart.".to_owned(),
            },
        )
        .await
        .unwrap();
    table.model.script([
        declare("notifier", "scale_to_zero").reasoning("Starting over."),
        ScriptedTurn::answer("Scaled to zero."),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    assert_eq!(summary.end, RoundEnd::Solved);
    assert_eq!(summary.budget.calls.used, 2);
    let opening = text_of(&table.model.requests()[0].messages[0]);
    assert!(opening.contains("29 of 30 calls"), "{opening}");
    assert!(opening.ends_with("by a session of yours whose findings are lost."));
    assert_eq!(
        table.referee.text(Side::Blue),
        "Before the restart.\nStarting over.\nScaled to zero."
    );
    table.assert_fair();
}

// Prompt caching.

/// The body the Claude adapter sends for a request, with the default
/// options of Blue's model, and where its history lies in it.
struct ClaudeBody {
    text: String,
    /// From the `[` that opens `messages` to the `]` that closes it, that
    /// one excluded.
    history: std::ops::Range<usize>,
}

impl ClaudeBody {
    fn of(requests: &[RecordedRequest]) -> Vec<Self> {
        let client =
            ::claude::Client::new(::claude::DEFAULT_BASE_URL, "sk-ant-test-0123456789").unwrap();
        let llm = ClaudeLlm::new(client, ClaudeModel::Opus55);
        requests
            .iter()
            .map(|request| {
                let request = llm.messages_request(TurnRequest {
                    system: &request.system,
                    tools: &request.tools,
                    messages: &request.messages,
                });
                let text = serde_json::to_string(&request).unwrap();
                let history = serde_json::to_string(&request.messages).unwrap();
                let start =
                    text.find(&format!("\"messages\":{history}")).unwrap() + "\"messages\":".len();
                Self {
                    history: start..start + history.len() - 1,
                    text,
                }
            })
            .collect()
    }

    /// The bytes of everything but the history.
    fn without_history(&self) -> String {
        format!(
            "{}{}",
            &self.text[..self.history.start],
            &self.text[self.history.end..]
        )
    }
}

#[tokio::test(start_paused = true)]
async fn every_request_of_every_round_starts_with_the_same_cached_prefix() {
    let table = Table::new(Rules::default());
    table
        .referee
        .set_tool_output(ToolName::Pods, "gateway 1/1 Running");
    table.model.script([
        ScriptedTurn::tool_call("pods", json!({})).reasoning("Which pods run?"),
        declare("notifier", "scale_to_zero").reasoning("No notifier pod."),
        ScriptedTurn::answer("Scaled to zero."),
        declare("tasks", "packet_loss"),
        ScriptedTurn::answer("Packet loss on tasks."),
    ]);
    let mut blue = table.blue(config());

    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    table.play(&mut blue).await;
    table.referee.finish_round();
    table
        .referee
        .start_round_with_fault(fault(FaultKind::PacketLoss, Service::Tasks));
    table.play(&mut blue).await;

    let requests = table.model.requests();
    assert_eq!(requests.len(), 5);
    let bodies = ClaudeBody::of(&requests);
    for body in &bodies {
        // A breakpoint after the system prompt, which the tools precede, and
        // the automatic one at the end; nothing inside the history.
        let value: Value = serde_json::from_str(&body.text).unwrap();
        assert_eq!(
            value["system"][0]["cache_control"],
            json!({"type": "ephemeral"})
        );
        assert_eq!(value["cache_control"], json!({"type": "ephemeral"}));
        assert_eq!(body.text.matches("\"cache_control\"").count(), 2);
    }
    // The tools, the system prompt and the settings are the same bytes in
    // both rounds: the second round starts on what the first one cached.
    for body in &bodies[1..] {
        assert_eq!(body.without_history(), bodies[0].without_history());
    }
    // In a round, each request starts with the bytes of the one before, up
    // to the end of its history.
    for (round, range) in [(1, 0..3), (2, 3..5)] {
        for pair in bodies[range].windows(2) {
            let (earlier, later) = (&pair[0], &pair[1]);
            assert!(
                later.text.starts_with(&earlier.text[..earlier.history.end]),
                "round {round}"
            );
            assert!(later.history.len() > earlier.history.len());
        }
    }
    table.assert_fair();
    table.model.assert_script_finished();
}

#[tokio::test(start_paused = true)]
async fn what_each_call_wrote_to_and_read_from_the_cache_reaches_its_usage_record() {
    let table = Table::new(Rules::default());
    table
        .referee
        .start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    // The first call writes the prompt, the next ones read it and write
    // what the previous turn added.
    let tokens = |input, cache_creation_input_tokens, cache_read_input_tokens| TokenUsage {
        input_tokens: input,
        output_tokens: 100,
        cache_creation_input_tokens,
        cache_read_input_tokens,
    };
    let calls = [
        tokens(3, 6_650, 0),
        tokens(3, 820, 6_650),
        tokens(3, 410, 7_470),
    ];
    table.model.script([
        ScriptedTurn::tool_call("pods", json!({})).tokens(calls[0]),
        declare("notifier", "scale_to_zero").tokens(calls[1]),
        ScriptedTurn::answer("Scaled to zero.").tokens(calls[2]),
    ]);
    let mut blue = table.blue(config());

    let summary = table.play(&mut blue).await;

    let usages = table.referee.usages();
    let recorded: Vec<_> = usages
        .iter()
        .map(|usage| {
            (
                usage.input_tokens,
                usage.output_tokens,
                usage.cache_creation_input_tokens,
                usage.cache_read_input_tokens,
            )
        })
        .collect();
    assert_eq!(
        recorded,
        [
            (3, 100, 6_650, 0),
            (3, 100, 820, 6_650),
            (3, 100, 410, 7_470)
        ]
    );
    // Priced at Opus 5.5's rates: $4 input, $20 output, $5 cache write and
    // $0.20 cache read per million tokens.
    let costs: Vec<_> = usages.iter().map(|usage| usage.cost_micro_usd).collect();
    assert_eq!(
        costs,
        [
            12 + 2_000 + 33_250,
            12 + 2_000 + 4_100 + 1_330,
            12 + 2_000 + 2_050 + 1_494,
        ]
    );
    assert_eq!(
        summary.tokens,
        TokenUsage {
            input_tokens: 9,
            output_tokens: 300,
            cache_creation_input_tokens: 7_880,
            cache_read_input_tokens: 14_120,
        }
    );
    assert_eq!(summary.cost_micro_usd, costs.iter().sum::<u64>());
    table.assert_fair();
}

#[test]
fn the_agent_and_its_rounds_can_run_on_any_thread() {
    fn send<T: Send>(_: &T) {}
    fn sync<T: Sync>(_: &T) {}

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let _guard = runtime.enter();
    let table = Table::new(Rules::default());
    let mut blue = table.blue(config());
    sync(&blue);
    // What the process will hand to `tokio::spawn`.
    send(&blue.play_next_round());
}

/// Models for Blue: `configured` when the referee names none, each model a
/// fake of the same name, `claude_code_session` refused as by the process.
fn models(configured: &FakeLlm, others: &[&FakeLlm]) -> Models<FakeLlm> {
    use common::read_api::{AiPlayer, Connection};

    let fakes: Vec<FakeLlm> = std::iter::once(configured)
        .chain(others.iter().copied())
        .cloned()
        .collect();
    Models::new(
        AiPlayer::new(configured.model()),
        move |player: &AiPlayer| {
            if player.connection == Connection::ClaudeCodeSession {
                return Err(crate::llm::SelectError::UnsupportedConnection {
                    connection: player.connection,
                });
            }
            fakes
                .iter()
                .find(|fake| fake.model() == player.model)
                .cloned()
                .ok_or(crate::llm::SelectError::BlankModel)
        },
    )
}

fn ai_player(model: &str, connection: common::read_api::Connection) -> common::agent_api::Player {
    common::agent_api::Player::Ai(common::read_api::AiPlayer {
        model: model.to_owned(),
        connection,
    })
}

/// A model that solves a scale-to-zero of the notifier in one declaration.
fn solves(model: &FakeLlm) {
    model.script([
        declare("notifier", "scale_to_zero"),
        ScriptedTurn::answer("The notifier was scaled to zero."),
    ]);
}

#[tokio::test(start_paused = true)]
async fn each_round_is_played_with_the_model_the_referee_names_or_the_configured_one() {
    use common::read_api::Connection;

    let table = Table::new(Rules::default());
    let referee = &table.referee;
    let sonnet = FakeLlm::new("claude-sonnet-5-5");
    let haiku = FakeLlm::new("claude-haiku-5-5");
    solves(&sonnet);
    solves(&sonnet);
    solves(&haiku);
    solves(&table.model);
    let mut blue = BlueAgent::new(
        models(&table.model, &[&sonnet, &haiku]),
        referee.client(Side::Blue),
        table.usage.clone(),
        config(),
    )
    .unwrap();
    let scale_to_zero = || fault(FaultKind::ScaleToZero, Service::Notifier);

    // Two rounds of Sonnet, then Haiku, then a referee that names nobody.
    let mut played = Vec::new();
    for player in [
        Some(ai_player("claude-sonnet-5-5", Connection::ApiCredits)),
        Some(ai_player("claude-sonnet-5-5", Connection::ApiCredits)),
        Some(ai_player("claude-haiku-5-5", Connection::ApiCredits)),
        None,
    ] {
        referee.set_player(Side::Blue, player);
        referee.start_round_with_fault(scale_to_zero());
        let summary = table.play(&mut blue).await;
        assert_eq!(summary.end, RoundEnd::Solved);
        played.push(summary.model);
        referee.finish_round();
    }

    assert_eq!(
        played,
        [
            "claude-sonnet-5-5",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
            MODEL
        ]
    );
    let recorded: Vec<String> = referee
        .usages()
        .into_iter()
        .map(|usage| usage.model)
        .collect();
    assert_eq!(
        recorded,
        [
            "claude-sonnet-5-5",
            "claude-sonnet-5-5",
            "claude-sonnet-5-5",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
            "claude-haiku-5-5",
            MODEL,
            MODEL
        ]
    );
    for model in [&sonnet, &haiku, &table.model] {
        model.assert_no_violations();
        model.assert_script_finished();
    }
    referee.assert_no_violations();
}

#[tokio::test(start_paused = true)]
async fn a_round_whose_model_cannot_be_served_is_not_played_and_the_next_one_is() {
    use common::read_api::Connection;

    let table = Table::new(Rules::default());
    let referee = &table.referee;
    solves(&table.model);
    let mut blue = BlueAgent::new(
        models(&table.model, &[]),
        referee.client(Side::Blue),
        table.usage.clone(),
        config(),
    )
    .unwrap();

    referee.set_player(
        Side::Blue,
        Some(ai_player(MODEL, Connection::ClaudeCodeSession)),
    );
    referee.start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    let skipped = blue.play_next_round().await.unwrap();
    let RoundEnd::NoModel { reason } = &skipped.end else {
        panic!("expected no model, got {:?}", skipped.end);
    };
    assert!(reason.contains("claude_code_session"), "{reason}");
    assert_eq!(skipped.end.as_str(), "no_model");
    assert_eq!((skipped.turns, skipped.calls.requested), (0, 0));
    assert!(table.model.requests().is_empty());
    assert!(table.tool_requests().is_empty());
    referee.finish_round();

    // The next round names nobody: the configured model plays it.
    referee.set_player(Side::Blue, None);
    referee.start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    let summary = table.play(&mut blue).await;
    assert_eq!(summary.end, RoundEnd::Solved);
    assert_eq!(summary.model, MODEL);
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn a_round_whose_player_is_the_runbook_is_played_by_the_runbook_and_the_next_by_the_model() {
    let table = Table::new(Rules::default());
    let referee = &table.referee;
    solves(&table.model);
    let mut blue = BlueAgent::new(
        models(&table.model, &[]),
        referee.client(Side::Blue),
        table.usage.clone(),
        config(),
    )
    .unwrap();

    referee.set_player(Side::Blue, Some(common::agent_api::Player::Runbook));
    referee.start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    referee.set_tool_output(
        ToolName::Pods,
        "SERVICE   DESIRED  PODS  READY\n\
         gateway   1        1     1\n\
         tasks     1        1     1\n\
         notifier  0        0     0\n\
         no pod",
    );
    let runbook = table.play(&mut blue).await;

    assert_eq!(runbook.end, RoundEnd::Solved);
    assert_eq!(runbook.model, "runbook");
    assert_eq!(runbook.calls.requested, 3);
    assert_eq!(runbook.outcome(), Some(DiagnosisOutcome::Correct));
    assert_eq!(
        table.ruled(),
        [
            ("pods".to_owned(), json!({ "service": null })),
            (
                "scale".to_owned(),
                json!({ "service": "notifier", "replicas": 1 })
            ),
            (
                "declare".to_owned(),
                json!({ "service": "notifier", "kind": "scale_to_zero" })
            ),
        ]
    );
    assert!(
        table.model.requests().is_empty(),
        "the runbook asks no model"
    );
    assert!(referee.usages().is_empty(), "the runbook reports no usage");
    assert!(referee
        .text(Side::Blue)
        .contains("Finding: notifier asks for zero replicas."));
    referee.finish_round();

    referee.set_player(Side::Blue, None);
    referee.start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    let summary = table.play(&mut blue).await;
    assert_eq!(summary.end, RoundEnd::Solved);
    assert_eq!(summary.model, MODEL);
    assert_eq!(referee.usages().len(), 2);
    table.assert_fair();
}

#[tokio::test(start_paused = true)]
async fn blue_is_told_the_preventive_defences_in_place() {
    let table = Table::new(Rules::default());
    table
        .referee
        .set_defences(Some(common::read_api::Defences::ALL));
    table
        .referee
        .start_round_with_fault(fault(FaultKind::PacketLoss, Service::Tasks));
    table.model.script([
        declare("tasks", "packet_loss").reasoning("The loss is on tasks."),
        ScriptedTurn::answer("Named."),
    ]);
    let mut blue = table.blue(config());

    table.play(&mut blue).await;

    let opening = text_of(&table.model.requests()[0].messages[0]);
    assert!(
        opening.contains("Preventive defences are in place"),
        "{opening}"
    );
    assert!(opening.contains("tasks-spare"), "{opening}");
}
