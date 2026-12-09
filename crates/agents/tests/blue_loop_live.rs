//! Blue's loop with a real model against the fake referee, on a scripted
//! fault. Ignored by default: it needs a key and spends tokens.
//!
//! ```text
//! ANTHROPIC_API_KEY=... cargo nextest run -p agents --run-ignored only -E 'binary(blue_loop_live)' --no-capture
//! ```
//!
//! `CLAUDE_LIVE_TEST_MODEL` picks the Claude model (default
//! `claude-haiku-5-5`), `ANTHROPIC_BASE_URL` where the API is, and
//! `LLM_PRICES` corrects the prices, as for the other live tests and for
//! the agents process.
//!
//! The fault is `scale_to_zero` on `notifier`. The fake referee enforces
//! the rules and grades the declarations; the tools answer from a small
//! scenario of the application under that fault, which follows what the
//! model asks for (a query, a service, an object) and what it did (once
//! `notifier` is scaled up, its pod shows).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use agents::blue_loop::{BlueAgent, BlueConfig, RoundEnd};
use agents::blue_prompt::BluePromptInput;
use agents::llm::{select, LlmConfig, Selected};
use agents::referee_client::fake::{FakeClient, FakeReferee};
use agents::referee_client::{Referee, RefereeError};
use agents::usage::{PriceTable, ReporterOptions, UsageReporter};
use async_trait::async_trait;
use common::agent_api::{
    AttackResponse, CurrentRound, Cursor, IdempotencyKey, RedBriefing, TextAck, TextChunk,
    ToolArgs, ToolRequest, ToolResponse,
};
use common::read_api::{AiPlayer, BluePlayer, RedPlayer, TournamentConfig};
use common::{Attack, Diagnosis, DiagnosisOutcome, FaultKind, LlmUsage, RoundId, Service, Side};

/// The values of the prompt's placeholders, as they stand today.
fn prompt_input() -> BluePromptInput {
    BluePromptInput {
        // The referee's default timeout of `in_progress`, the phase in which
        // the fault is active (`RoundConfig::DEFAULT_IN_PROGRESS_TIMEOUT`).
        round_time_limit: Duration::from_secs(5 * 60),
        // The thresholds proposed with the SLO recording rules
        // (arena-deploy, `arena/slo-rules/README.md`).
        error_rate_threshold: 0.01,
        latency_p95_threshold: Duration::from_millis(150),
        service_latency_series: "slo:service_latency_p95:30s".to_owned(),
        // The scoring engine (M3-11) has not fixed its table yet.
        scoring_table: "The exact points are not published yet. The referee times how fast the \
                        fault is detected and how fast the service recovers, rewards a correct \
                        declaration, and takes points off for wrong declarations and for \
                        actions that do not address the cause."
            .to_owned(),
    }
}

/// The application with `notifier` scaled to zero, as the tools show it.
struct Scenario {
    fake: FakeReferee,
    inner: FakeClient,
    /// The replicas of `notifier`, once Blue scaled it.
    notifier_replicas: AtomicU32,
}

impl Scenario {
    fn output(&self, request: &ToolRequest) -> String {
        let replicas = self.notifier_replicas.load(Ordering::SeqCst);
        let Ok(args) = request.parse_args() else {
            return String::new();
        };
        match args {
            ToolArgs::Promql(promql) => promql_output(&promql.query),
            ToolArgs::Pods(pods) => pods_output(pods.service, replicas),
            ToolArgs::Logs(logs) => logs_output(logs.service, replicas),
            ToolArgs::Events(_) => {
                let mut events =
                    "LAST SEEN  TYPE    REASON             OBJECT               MESSAGE\n\
                                  2m         Normal  ScalingReplicaSet  deployment/notifier  \
                                  Scaled down replica set notifier-5b9f8d7c6 from 1 to 0"
                        .to_owned();
                if replicas > 0 {
                    events.push_str(&format!(
                        "\n5s         Normal  ScalingReplicaSet  deployment/notifier  \
                         Scaled up replica set notifier-5b9f8d7c6 from 0 to {replicas}"
                    ));
                }
                events
            }
            ToolArgs::Describe(describe) => {
                let desired = if describe.name == "notifier" {
                    replicas
                } else {
                    2
                };
                format!(
                    "Name: {}\nNamespace: arena\nReplicas: {desired} desired | {desired} updated | \
                     {desired} total | {desired} available | 0 unavailable\nContainers:\n  app:\n    \
                     Limits: memory 256Mi\n    Environment: LOG_LEVEL=info",
                    describe.name
                )
            }
            ToolArgs::RolloutHistory(history) => format!(
                "deployment.apps/{}\nREVISION  CHANGE-CAUSE\n1         <none>",
                history.service
            ),
            ToolArgs::Scale(scale) => {
                if scale.service == Service::Notifier && (1..=5).contains(&scale.replicas) {
                    self.notifier_replicas
                        .store(scale.replicas, Ordering::SeqCst);
                }
                format!("deployment.apps/{} scaled", scale.service)
            }
            ToolArgs::Restart(restart) => format!("deployment.apps/{} restarted", restart.service),
            ToolArgs::Rollback(rollback) => {
                format!(
                    "error: no rollout history found for deployment {}",
                    rollback.service
                )
            }
            ToolArgs::SetMemoryLimit(memory) => {
                format!("deployment.apps/{} memory limit set", memory.service)
            }
            ToolArgs::Declare(_) => String::new(),
        }
    }
}

fn promql_output(query: &str) -> String {
    if query.contains("gateway_error_rate") {
        "slo:gateway_error_rate:30s => 0.2121".to_owned()
    } else if query.contains("gateway_latency_p95") {
        "slo:gateway_latency_p95:30s => 0.0712".to_owned()
    } else if query.contains("service_latency_p95") {
        "slo:service_latency_p95:30s{service=\"gateway\"} => 0.0712\n\
         slo:service_latency_p95:30s{service=\"tasks\"} => 0.0655\n\
         (no series with service=\"notifier\")"
            .to_owned()
    } else if query.contains("http_server_requests_total") {
        "{service=\"gateway\", status=\"200\"} => 15.8\n\
         {service=\"gateway\", status=\"502\"} => 4.2\n\
         {service=\"tasks\", status=\"200\"} => 15.8\n\
         {service=\"tasks\", status=\"500\"} => 4.2\n\
         (no series with service=\"notifier\")"
            .to_owned()
    } else {
        "(empty result: no series matches this query)".to_owned()
    }
}

fn pods_output(service: Option<Service>, notifier_replicas: u32) -> String {
    let mut lines = vec![
        ("gateway", "gateway-6d5f9c7b8-x2x4k"),
        ("gateway", "gateway-6d5f9c7b8-q8w7e"),
        ("tasks", "tasks-7c8d4f6b9-l5m3n"),
        ("tasks", "tasks-7c8d4f6b9-z9y8x"),
    ];
    if notifier_replicas > 0 {
        lines.push(("notifier", "notifier-5b9f8d7c6-h4j2k"));
    }
    let rows: Vec<String> = lines
        .iter()
        .filter(|(owner, _)| service.is_none_or(|service| service.as_str() == *owner))
        .map(|(_, pod)| format!("{pod:<28} 1/1  Running  0  2h"))
        .collect();
    if rows.is_empty() {
        "No pods found.".to_owned()
    } else {
        format!(
            "NAME                         READY STATUS RESTARTS AGE\n{}",
            rows.join("\n")
        )
    }
}

fn logs_output(service: Service, notifier_replicas: u32) -> String {
    match service {
        Service::Gateway => "{\"level\":\"WARN\",\"msg\":\"upstream answered with an error\",\
                             \"route\":\"/api/tasks\",\"method\":\"POST\",\"status\":502}\n\
                             {\"level\":\"INFO\",\"msg\":\"request served\",\"route\":\"/api/tasks\",\
                             \"method\":\"GET\",\"status\":200}"
            .to_owned(),
        Service::Tasks => "{\"level\":\"ERROR\",\"msg\":\"notifying the creation failed\",\
                           \"error\":\"connection refused: notifier:8080\"}\n\
                           {\"level\":\"INFO\",\"msg\":\"task listed\",\"count\":12}"
            .to_owned(),
        Service::Notifier if notifier_replicas > 0 => {
            "{\"level\":\"INFO\",\"msg\":\"notifier started\",\"port\":8080}".to_owned()
        }
        Service::Notifier => "error: the service notifier has no running pod".to_owned(),
    }
}

#[async_trait]
impl Referee for Scenario {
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
        self.fake
            .set_tool_output(request.tool.clone(), self.output(request));
        self.inner.call_tool(round, key, request).await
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

#[tokio::test]
#[ignore = "calls the real Claude API: set ANTHROPIC_API_KEY and run the ignored tests"]
async fn real_claude_model_solves_a_scripted_fault_against_the_fake_referee() {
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

    let fake = FakeReferee::new();
    let round = fake.start_round_with_fault(Attack {
        kind: FaultKind::ScaleToZero,
        target: Service::Notifier,
        intensity: None,
        justification: "Scripted for the live test.".to_owned(),
        second: None,
    });
    let opened = fake.round().unwrap().opened_at;
    fake.set_phase_deadline(Some(opened + Duration::from_secs(5 * 60)));
    let scenario = Scenario {
        fake: fake.clone(),
        inner: fake.client(Side::Blue),
        notifier_replicas: AtomicU32::new(0),
    };
    let usage = UsageReporter::start(
        fake.client(Side::Blue),
        PriceTable::from_env().unwrap(),
        ReporterOptions::default(),
    )
    .unwrap();
    let mut blue = BlueAgent::new(
        llm,
        scenario,
        usage.clone(),
        BlueConfig::new(prompt_input()),
    )
    .unwrap();

    let summary = blue.play_next_round().await.unwrap();
    assert!(usage.flush(Duration::from_secs(60)).await);

    println!("{summary:#?}");
    for call in fake.tool_calls() {
        println!(
            "{} {} -> {:?}",
            call.tool,
            serde_json::Value::Object(call.args),
            call.verdict
        );
    }
    println!(
        "--- what the spectators read ---\n{}",
        fake.text(Side::Blue)
    );

    assert_eq!(summary.round, round);
    assert_eq!(summary.model, model);
    assert_eq!(summary.end, RoundEnd::Solved, "{summary:#?}");
    assert_eq!(summary.outcome(), Some(DiagnosisOutcome::Correct));
    // One usage record per model call, each with its token counts.
    let usages = fake.usages();
    assert_eq!(usages.len(), usize::try_from(summary.turns).unwrap());
    assert!(
        usages.iter().all(|usage| usage.output_tokens > 0),
        "{usages:#?}"
    );
    assert!(!fake.text(Side::Blue).trim().is_empty());
    fake.assert_no_violations();
}
