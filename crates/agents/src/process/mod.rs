//! The agents process: one side, Red or Blue, played through the referee
//! for as long as the process runs (roadmap M4-13).
//!
//! The binary `agents` (`src/main.rs`) reads its [`Config`] from the
//! environment, builds the referee client with the key of its side, the
//! model, the usage reporter, and the agent of the side ([`SideAgent`]),
//! then runs it with [`supervise`] until SIGTERM or SIGINT. A Red pod and a
//! Blue pod run the same image, each with its own `AGENT_SIDE` and its own
//! key: neither ever holds the key of the other side.
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`Config`] | Every environment variable, checked at start; [`config`] has the table |
//! | [`SideAgent`] | Red's agent or Blue's, as [`AgentConfig`] says |
//! | [`supervise`] | Runs the agent until the stop signal, and starts a new one after a pause when it stops |
//! | [`SERVICE`] | The name of the process in its log lines |
//!
//! # The life of the process
//!
//! | Event | What the process does | Exit code |
//! | --- | --- | --- |
//! | A variable is missing or invalid | Logs `agents failed` with the variable and the reason, at ERROR, and exits | 1 |
//! | It starts | Logs `agents started` with the settings that are safe to show, then the agent's own start line | |
//! | The referee cannot be reached | The agent asks again, after a pause that grows to 30 s, for as long as it takes | |
//! | A route of the referee answers `not_found` | The agent logs it and goes on (below) | |
//! | The referee refuses the key, the key is the other side's, or Blue's model cannot be used | Logs `the agent stopped; a new one starts after a pause` at ERROR, with a hint, and starts a new agent 10 s later, then 20 s, up to 5 minutes | |
//! | SIGTERM or SIGINT | Drops the agent, delivers the usage records still queued within 10 s, logs `agents stopped` | 0 |
//!
//! The process never exits on its own once it has started, so a pod does
//! not crash-loop while the referee is missing, half deployed or
//! misconfigured: it waits, and its log says why.
//!
//! # While the referee lacks routes
//!
//! The agent API is served route by route: a referee that does not serve a
//! route yet answers it `404 not_found`, and none of it stops an agent.
//!
//! - **Tools**: Blue gives up the round at its first tool call (the referee
//!   did not rule on it; logged at ERROR) and waits for the next round: one
//!   model call per round, nothing sent twice. Red calls no tool.
//! - **Text**: a chunk that is not delivered is logged at WARN, and the
//!   round goes on.
//! - **Usage**: each record is refused for good, and logged at ERROR with
//!   its idempotency key and its body, so that it can be replayed once the
//!   route exists.
//!
//! Red's turn needs the briefing and the attack only, and Blue's declaration
//! goes through the tools route.
//!
//! # Logs
//!
//! The JSON lines of `docs/observability.md`, with `service` set to
//! [`SERVICE`] and the `side` of the process on every line written by the
//! agent. `LOG_FORMAT=text` gives readable lines for a terminal.
//!
//! # The model of each round
//!
//! The referee tells each side, in the status of every round, the player
//! its tournament configures (`docs/agent-api.md`, open point 1). The agent
//! plays the round with that model, and logs it with each round; `RED_MODEL`
//! and `BLUE_MODEL` are only played in the rounds whose player the referee
//! does not name. A model the agents cannot serve (`claude_code_session`, a
//! model the connection does not offer, no key) is logged at ERROR for its
//! round, which is played without it (Red's fallback draws the attack, Blue
//! sits the round out), and the next round is tried afresh: the process
//! does not restart for it.
//!
//! # What the agent API does not give yet
//!
//! The facts Blue's prompt states (the time limit, the SLO thresholds, the
//! latency series, the scoring table) belong to the referee, and the agent
//! API serves none of them (`docs/agent-api.md`, open point 2). The process
//! reads them from its configuration until it does.

mod agent;
pub mod config;
mod supervise;

pub use agent::{AgentStopped, SideAgent};
pub use config::{AgentConfig, Config, ConfigError, SideKey};
pub use supervise::{pause_after, supervise, FIRST_PAUSE, MAX_PAUSE, STEADY_RUN};

/// The name of the process in its log lines, the `service` field.
pub const SERVICE: &str = "agents";

/// How long the usage records still queued at the stop signal may take to
/// be delivered. The pods give the process 20 seconds to stop.
pub const USAGE_FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use async_trait::async_trait;
    use common::agent_api::{
        AttackResponse, CatalogueEntry, CurrentRound, Cursor, ErrorCode, IdempotencyKey,
        RedBriefing, TextAck, TextChunk, ToolRequest, ToolResponse,
    };
    use common::{
        Attack, Diagnosis, DiagnosisOutcome, FaultKind, LlmUsage, Phase, RoundId, Service, Side,
    };
    use serde_json::json;
    use tokio::sync::oneshot;

    use super::*;
    use crate::llm::fake::{FakeLlm, ScriptedTurn};
    use crate::referee_client::fake::{FakeClient, FakeReferee, Request};
    use crate::referee_client::{Referee, RefereeError};
    use crate::usage::{PriceTable, ReporterOptions, UsageReporter};

    const RED_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
    const BLUE_KEY: &str = "fedcba9876543210fedcba9876543210fedcba9876543210";
    const MINUTE: Duration = Duration::from_secs(60);

    /// The configuration of a pod of `side`, read like the process reads
    /// it.
    fn pod_config(side: Side) -> Config {
        let vars = HashMap::from([
            ("AGENT_SIDE", side.as_str().to_owned()),
            ("RED_AGENT_KEY", RED_KEY.to_owned()),
            ("BLUE_AGENT_KEY", BLUE_KEY.to_owned()),
            ("ANTHROPIC_API_KEY", "sk-ant-test-0123456789".to_owned()),
        ]);
        Config::from_vars(|name| vars.get(name).cloned()).unwrap()
    }

    fn usage_on<R: Referee + 'static>(referee: R) -> UsageReporter {
        UsageReporter::start(referee, PriceTable::built_in(), ReporterOptions::default()).unwrap()
    }

    /// One kind, one target: the attack Red's model is scripted to submit
    /// is the only one allowed.
    fn briefing() -> RedBriefing {
        RedBriefing {
            catalogue: vec![CatalogueEntry {
                kind: FaultKind::PodKill,
                targets: vec![Service::Tasks],
                intensity: None,
                available: true,
                combinable: false,
            }],
            cluster_state: "gateway 2/2 ready, tasks 2/2 ready, notifier 1/1 ready".to_owned(),
            history: Vec::new(),
            pair_rules: Vec::new(),
        }
    }

    fn pod_kill() -> Attack {
        Attack {
            kind: FaultKind::PodKill,
            target: Service::Tasks,
            intensity: None,
            justification: "Blue has never seen a pod of tasks die.".to_owned(),
            second: None,
        }
    }

    fn submits(attack: &Attack) -> ScriptedTurn {
        ScriptedTurn::tool_call(
            "submit_attack",
            json!({
                "kind": attack.kind,
                "target": attack.target,
                "intensity": attack.intensity,
                "justification": attack.justification,
            }),
        )
        .reasoning("Blue solved the last fault quickly.")
    }

    fn fault() -> Attack {
        Attack {
            kind: FaultKind::ScaleToZero,
            target: Service::Notifier,
            intensity: None,
            justification: "Scripted.".to_owned(),
            second: None,
        }
    }

    fn not_found() -> RefereeError {
        RefereeError::from_code(ErrorCode::NotFound, "no route matches the path")
    }

    /// The referee of today: the round, the briefing, the attack and the
    /// diagnosis are served; the tools, text and usage routes are not, and
    /// answer `404 not_found`.
    struct WithoutRoutes {
        inner: FakeClient,
        missed: Arc<AtomicUsize>,
    }

    impl WithoutRoutes {
        fn new(inner: FakeClient) -> Self {
            Self {
                inner,
                missed: Arc::default(),
            }
        }

        fn missing(&self) -> RefereeError {
            self.missed.fetch_add(1, Ordering::SeqCst);
            not_found()
        }
    }

    #[async_trait]
    impl Referee for WithoutRoutes {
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
            _round: RoundId,
            _key: IdempotencyKey,
            _request: &ToolRequest,
        ) -> Result<ToolResponse, RefereeError> {
            Err(self.missing())
        }

        async fn submit_diagnosis(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            diagnosis: &Diagnosis,
        ) -> Result<ToolResponse, RefereeError> {
            self.inner.submit_diagnosis(round, key, diagnosis).await
        }

        async fn send_text(
            &self,
            _round: RoundId,
            _chunk: &TextChunk,
        ) -> Result<TextAck, RefereeError> {
            Err(self.missing())
        }

        async fn report_usage(
            &self,
            _key: IdempotencyKey,
            _usage: &LlmUsage,
        ) -> Result<(), RefereeError> {
            Err(self.missing())
        }
    }

    // The side.

    #[tokio::test(start_paused = true)]
    async fn a_red_pod_runs_reds_agent() {
        let config = pod_config(Side::Red);
        let referee = FakeReferee::new();
        let model = FakeLlm::new("claude-sonnet-5-5");
        model.script([submits(&pod_kill())]);
        let agent = SideAgent::new(
            &config.agent,
            referee.client(config.side()),
            model.clone(),
            usage_on(referee.client(config.side())),
        )
        .unwrap();
        assert!(matches!(agent, SideAgent::Red(_)), "{agent:?}");
        assert_eq!(agent.side(), Side::Red);

        let running = tokio::spawn(agent.run());
        referee.start_round_awaiting_attack(briefing());
        tokio::time::sleep(Duration::from_secs(1)).await;

        assert_eq!(referee.attack(), Some(pod_kill()));
        assert!(!running.is_finished());
        running.abort();
        referee.assert_no_violations();
        model.assert_script_finished();
    }

    #[tokio::test(start_paused = true)]
    async fn a_blue_pod_runs_blues_agent() {
        let config = pod_config(Side::Blue);
        let referee = FakeReferee::new();
        let model = FakeLlm::new("claude-opus-5-5");
        model.script([
            ScriptedTurn::tool_call(
                "declare",
                json!({"service": "notifier", "kind": "scale_to_zero"}),
            ),
            ScriptedTurn::answer("The notifier was scaled to zero."),
        ]);
        let agent = SideAgent::new(
            &config.agent,
            referee.client(config.side()),
            model.clone(),
            usage_on(referee.client(config.side())),
        )
        .unwrap();
        assert!(matches!(agent, SideAgent::Blue(_)), "{agent:?}");
        assert_eq!(agent.side(), Side::Blue);

        let running = tokio::spawn(agent.run());
        referee.start_round_with_fault(fault());
        tokio::time::sleep(Duration::from_secs(5)).await;

        let grades: Vec<_> = referee
            .diagnoses()
            .into_iter()
            .map(|graded| graded.outcome)
            .collect();
        assert_eq!(grades, [DiagnosisOutcome::Correct]);
        assert_eq!(referee.phase(), Some(Phase::Recovering));
        assert!(!running.is_finished());
        running.abort();
        referee.assert_no_violations();
        model.assert_script_finished();
    }

    #[tokio::test]
    async fn blues_prompt_is_rendered_with_the_values_of_the_configuration() {
        let config = pod_config(Side::Blue);
        let referee = FakeReferee::new();

        let agent = SideAgent::new(
            &config.agent,
            referee.client(Side::Blue),
            FakeLlm::new("claude-opus-5-5"),
            usage_on(referee.client(Side::Blue)),
        )
        .unwrap();

        let SideAgent::Blue(blue) = agent else {
            panic!("expected Blue's agent");
        };
        assert!(blue.system_prompt().contains(config::DEFAULT_SCORING_TABLE));
        assert!(blue
            .system_prompt()
            .contains("`slo:service_latency_p95:30s`"));
    }

    // The routes the referee does not serve yet.

    #[tokio::test(start_paused = true)]
    async fn red_plays_round_after_round_while_text_and_usage_answer_not_found() {
        let config = pod_config(Side::Red);
        let referee = FakeReferee::new();
        let model = FakeLlm::new("claude-sonnet-5-5");
        model.script([submits(&pod_kill()), submits(&pod_kill())]);
        let client = WithoutRoutes::new(referee.client(Side::Red));
        let missed = Arc::clone(&client.missed);
        let usage = usage_on(WithoutRoutes::new(referee.client(Side::Red)));
        let agent = SideAgent::new(&config.agent, client, model.clone(), usage.clone()).unwrap();
        let running = tokio::spawn(agent.run());

        for _ in 0..2 {
            referee.start_round_awaiting_attack(briefing());
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(referee.attack(), Some(pod_kill()));
            assert_eq!(referee.phase(), Some(Phase::InProgress));
            referee.finish_round();
            tokio::time::sleep(MINUTE).await;
        }

        assert!(!running.is_finished());
        // The text of each round went to a route that does not exist, and
        // so did the usage of each model call: refused, logged, dropped.
        assert_eq!(missed.load(Ordering::SeqCst), 2);
        assert!(usage.flush(MINUTE).await);
        let stats = usage.stats();
        assert_eq!((stats.recorded, stats.rejected), (2, 2));
        running.abort();
        referee.assert_no_violations();
        model.assert_script_finished();
    }

    #[tokio::test(start_paused = true)]
    async fn blue_gives_up_the_rounds_whose_tool_calls_answer_not_found_and_keeps_waiting() {
        let config = pod_config(Side::Blue);
        let referee = FakeReferee::new();
        let model = FakeLlm::new("claude-opus-5-5");
        let pods = || ScriptedTurn::tool_call("pods", json!({})).reasoning("Which pods run?");
        model.script([pods(), pods()]);
        let client = WithoutRoutes::new(referee.client(Side::Blue));
        let missed = Arc::clone(&client.missed);
        let usage = usage_on(WithoutRoutes::new(referee.client(Side::Blue)));
        let agent = SideAgent::new(&config.agent, client, model.clone(), usage.clone()).unwrap();
        let running = tokio::spawn(agent.run());

        for round in 1..=2 {
            referee.start_round_with_fault(fault());
            tokio::time::sleep(Duration::from_secs(5)).await;
            // One model call per round: its tool call got `not_found`, and
            // the agent sends nothing more for the round.
            assert_eq!(model.requests().len(), round);
            tokio::time::sleep(MINUTE).await;
            assert_eq!(model.requests().len(), round);
            referee.finish_round();
        }

        assert!(!running.is_finished());
        assert!(referee.diagnoses().is_empty());
        // Per round: the tool call and the chunk of text. The usage records
        // are refused in the background.
        assert!(missed.load(Ordering::SeqCst) >= 4);
        assert!(usage.flush(MINUTE).await);
        assert_eq!(usage.stats().rejected, 2);
        running.abort();
        referee.assert_no_violations();
        model.assert_script_finished();
    }

    // The supervisor.

    #[tokio::test(start_paused = true)]
    async fn an_agent_whose_key_is_refused_is_started_again_after_growing_pauses() {
        let config = pod_config(Side::Red);
        let referee = FakeReferee::new();
        let usage = usage_on(referee.client(Side::Red));
        let builds = Arc::new(AtomicU32::new(0));
        let (stop, stopped) = oneshot::channel::<()>();
        let start = tokio::time::Instant::now();
        let supervising = tokio::spawn({
            let referee = referee.clone();
            let builds = Arc::clone(&builds);
            supervise(
                move || {
                    builds.fetch_add(1, Ordering::SeqCst);
                    SideAgent::new(
                        &config.agent,
                        referee.client_with_unknown_key(),
                        FakeLlm::new("claude-sonnet-5-5"),
                        usage.clone(),
                    )
                },
                async {
                    let _ = stopped.await;
                },
            )
        });

        // Built at once, then 10 s, 20 s and 40 s after each stop.
        let mut seen = Vec::new();
        for at in [5, 11, 31, 71] {
            tokio::time::sleep_until(start + Duration::from_secs(at)).await;
            seen.push(builds.load(Ordering::SeqCst));
        }
        assert_eq!(seen, [1, 2, 3, 4]);
        // One request per agent: a refused key is not asked again.
        assert_eq!(referee.requests().len(), 4);

        // The stop signal ends the pause at once.
        stop.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(1), supervising)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn the_stop_signal_drops_an_agent_that_waits_for_its_turn() {
        let config = pod_config(Side::Blue);
        let referee = FakeReferee::new();
        let usage = usage_on(referee.client(Side::Blue));
        let (stop, stopped) = oneshot::channel::<()>();
        let supervising = tokio::spawn({
            let referee = referee.clone();
            supervise(
                move || {
                    SideAgent::new(
                        &config.agent,
                        referee.client(Side::Blue),
                        FakeLlm::new("claude-opus-5-5"),
                        usage.clone(),
                    )
                },
                async {
                    let _ = stopped.await;
                },
            )
        });

        tokio::time::sleep(MINUTE).await;
        assert!(!supervising.is_finished());
        let polls = referee.requests().len();
        assert!(polls >= 1);
        assert!(referee
            .requests()
            .iter()
            .all(|recorded| matches!(recorded.request, Request::CurrentRound { .. })));

        stop.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(1), supervising)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        tokio::time::sleep(MINUTE).await;
        assert_eq!(referee.requests().len(), polls);
    }
}
