//! Blue's tools through the engine: the ruling, the run outside the engine,
//! the record, the events and the answers, on fakes and the paused clock.
//! [`Slow`] holds the requests of chosen operations to the cluster, the way
//! a cluster that is slow to answer does.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::agent_api::{ToolRequest, ToolResponse};
use common::read_api::{BlueBudget, TournamentConfig};
use common::{
    DiagnosisOutcome, EventPayload, FaultKind, Phase, RefusalReason, Service, Side, ToolCall,
    ToolName,
};
use serde_json::{json, Map, Value};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::{config, diagnosis, k6, key, latency, secs, start, Game};
use crate::bus::EventBus;
use crate::cluster::{
    Call, Cluster, ClusterError, CustomKind, CustomObject, Description, Event, FakeCluster,
    LogQuery, MemoryLimit, ObjectRef, Operation, Pod, Revision, Rollback,
};
use crate::engine::{Clock, FakeSlo, MemoryGameStore, NoScoring, RequestError};

fn request(tool: &str, args: Value) -> ToolRequest {
    ToolRequest::new(tool, args.as_object().cloned().unwrap())
}

/// Lets every task that can move do so, without moving the clock.
async fn settle() {
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
}

/// A cluster in front of a [`FakeCluster`] that holds every request of the
/// operations it is told to hold, until it lets them go.
struct Slow {
    inner: Arc<FakeCluster>,
    held: Mutex<Vec<Operation>>,
    open: watch::Sender<bool>,
    waiting: AtomicUsize,
}

/// Counts a request held until it goes, or is dropped.
struct Waiting<'a>(&'a AtomicUsize);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Slow {
    fn new(inner: Arc<FakeCluster>) -> Self {
        Self {
            inner,
            held: Mutex::new(Vec::new()),
            open: watch::Sender::new(true),
            waiting: AtomicUsize::new(0),
        }
    }

    /// Holds every request of `operation` from now on.
    fn hold(&self, operation: Operation) {
        self.held.lock().unwrap().push(operation);
        self.open.send_replace(false);
    }

    /// Lets every held request go, and holds nothing more.
    fn release(&self) {
        self.held.lock().unwrap().clear();
        self.open.send_replace(true);
    }

    /// Waits until `count` requests are held.
    async fn holds(&self, count: usize) {
        for _ in 0..1_000 {
            if self.waiting.load(Ordering::SeqCst) >= count {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("fewer than {count} requests are held");
    }

    async fn pass(&self, operation: Operation) {
        if !self.held.lock().unwrap().contains(&operation) {
            return;
        }
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let _waiting = Waiting(&self.waiting);
        let mut open = self.open.subscribe();
        let _ = open.wait_for(|open| *open).await;
    }
}

#[async_trait]
impl Cluster for Slow {
    fn namespace(&self) -> &str {
        self.inner.namespace()
    }

    async fn list_pods(&self, service: Option<Service>) -> Result<Vec<Pod>, ClusterError> {
        self.pass(Operation::ListPods).await;
        self.inner.list_pods(service).await
    }

    async fn logs(&self, query: &LogQuery) -> Result<String, ClusterError> {
        self.pass(Operation::Logs).await;
        self.inner.logs(query).await
    }

    async fn list_events(&self, about: Option<&ObjectRef>) -> Result<Vec<Event>, ClusterError> {
        self.pass(Operation::ListEvents).await;
        self.inner.list_events(about).await
    }

    async fn describe(&self, object: &ObjectRef) -> Result<Description, ClusterError> {
        self.pass(Operation::Describe).await;
        self.inner.describe(object).await
    }

    async fn rollout_history(&self, service: Service) -> Result<Vec<Revision>, ClusterError> {
        self.pass(Operation::RolloutHistory).await;
        self.inner.rollout_history(service).await
    }

    async fn scale(&self, service: Service, replicas: u32) -> Result<(), ClusterError> {
        self.pass(Operation::Scale).await;
        self.inner.scale(service, replicas).await
    }

    async fn restart(&self, service: Service) -> Result<(), ClusterError> {
        self.pass(Operation::Restart).await;
        self.inner.restart(service).await
    }

    async fn rollback(&self, service: Service) -> Result<Rollback, ClusterError> {
        self.pass(Operation::Rollback).await;
        self.inner.rollback(service).await
    }

    async fn set_memory_limit(
        &self,
        service: Service,
        limit: MemoryLimit,
    ) -> Result<(), ClusterError> {
        self.pass(Operation::SetMemoryLimit).await;
        self.inner.set_memory_limit(service, limit).await
    }

    async fn set_env_var(
        &self,
        service: Service,
        name: &str,
        value: Option<&str>,
    ) -> Result<(), ClusterError> {
        self.pass(Operation::SetEnvVar).await;
        self.inner.set_env_var(service, name, value).await
    }

    async fn scale_spare(&self, service: Service, replicas: u32) -> Result<(), ClusterError> {
        self.pass(Operation::ScaleSpare).await;
        self.inner.scale_spare(service, replicas).await
    }

    async fn create_object(&self, object: &CustomObject) -> Result<(), ClusterError> {
        self.pass(Operation::CreateObject).await;
        self.inner.create_object(object).await
    }

    async fn delete_object(&self, kind: &CustomKind, name: &str) -> Result<(), ClusterError> {
        self.pass(Operation::DeleteObject).await;
        self.inner.delete_object(kind, name).await
    }

    async fn list_objects(
        &self,
        kind: &CustomKind,
        labels: &BTreeMap<String, String>,
    ) -> Result<Vec<CustomObject>, ClusterError> {
        self.pass(Operation::ListObjects).await;
        self.inner.list_objects(kind, labels).await
    }
}

impl Game {
    /// [`Game::new`], with the faults and the tools going through a
    /// [`Slow`] cluster.
    async fn slow() -> (Self, Arc<Slow>) {
        let cluster = FakeCluster::healthy();
        cluster.put_pod(None, k6());
        let cluster = Arc::new(cluster);
        let slow = Arc::new(Slow::new(Arc::clone(&cluster)));
        let (bus, events) = EventBus::in_memory();
        let store = Arc::new(MemoryGameStore::with_events(Arc::clone(&events)));
        let game = Self::with_cluster(
            Arc::clone(&slow) as _,
            cluster,
            Arc::new(FakeSlo::green()),
            store,
            events,
            bus,
            Clock::starting_at(start()),
            Arc::new(NoScoring),
        )
        .await;
        (game, slow)
    }

    /// Sends a call of Blue on a task of its own: the answer of a call that
    /// waits for a held request.
    fn call_later(
        &self,
        round: common::RoundId,
        n: u128,
        request: ToolRequest,
    ) -> JoinHandle<Result<ToolResponse, RequestError>> {
        let engine = self.engine.clone();
        tokio::spawn(async move { engine.tool(Side::Blue, round, key(n), request).await })
    }

    /// The calls published as `tool.call`, in order.
    fn published_calls(&self) -> Vec<ToolCall> {
        self.moments()
            .into_iter()
            .filter_map(|payload| match payload {
                EventPayload::ToolCall(call) => Some(call),
                _ => None,
            })
            .collect()
    }

    /// How many requests of a kind reached the cluster.
    fn cluster_calls(&self, which: impl Fn(&Call) -> bool) -> usize {
        self.cluster
            .calls()
            .iter()
            .filter(|call| which(call))
            .count()
    }
}

// --- Allowed calls -----------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn an_observation_is_ruled_on_run_recorded_and_published() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    // A pod started with the game: its age is read on the engine's clock.
    let mut pod = FakeCluster::running_pod(Service::Tasks, "tasks-1");
    pod.started_at = Some(start());
    game.cluster.put_pod(Some(Service::Tasks), pod);
    let age = format!("{}s", (game.now() - start()).num_seconds());
    let pods = request("pods", json!({ "service": "tasks" }));

    let answer = game
        .engine
        .tool(Side::Blue, round.id, key(5), pods.clone())
        .await
        .unwrap();

    assert!(answer.is_allowed());
    assert_eq!(
        (answer.call.side, &answer.call.tool),
        (Side::Blue, &ToolName::Pods)
    );
    assert_eq!(
        Value::Object(answer.call.args.clone()),
        json!({ "service": "tasks" })
    );
    let result = answer.result.clone().unwrap();
    assert_eq!(result.call_id, answer.call.id);
    assert!(!result.is_error);
    assert!(
        result
            .output
            .lines()
            .any(|line| line.starts_with("tasks-1 ") && line.ends_with(&format!(" {age}"))),
        "{}",
        result.output
    );
    assert_eq!(
        (answer.budget.calls.used, answer.budget.actions.used),
        (1, 0)
    );
    // Recorded with its result, then published: the call, then the result.
    assert_eq!(
        game.store.calls_of(round.id),
        [(answer.call.clone(), answer.result.clone())]
    );
    assert_eq!(
        game.names(),
        [
            "round.opened",
            "round.phase",
            "red.attack",
            "round.phase",
            "tool.call",
            "tool.result"
        ]
    );
    assert_eq!(game.published_calls(), std::slice::from_ref(&answer.call));
    assert_eq!(game.engine.snapshot().blue.calls.used, 1);

    // The key gives the same answer, and nothing runs again.
    let listed = game.cluster_calls(|call| matches!(call, Call::ListPods(_)));
    let replay = game
        .engine
        .tool(Side::Blue, round.id, key(5), pods)
        .await
        .unwrap();
    assert_eq!(replay, answer);
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::ListPods(_))),
        listed
    );
    assert_eq!(game.engine.snapshot().blue.calls.used, 1);
}

#[tokio::test(start_paused = true)]
async fn promql_is_answered_by_the_prometheus_of_the_tools() {
    use crate::tools::prometheus::{QueryResult, Sample};

    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    game.prometheus.answer(
        "slo:gateway_error_rate:30s",
        QueryResult::vector(vec![Sample::float(&[], 0.25)]),
    );

    let answer = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(5),
            request("promql", json!({ "query": "slo:gateway_error_rate:30s" })),
        )
        .await
        .unwrap();

    assert_eq!(answer.result.unwrap().output, "vector: 1 series\n{} 0.25");
    assert_eq!(game.prometheus.queries(), ["slo:gateway_error_rate:30s"]);
}

#[tokio::test(start_paused = true)]
async fn the_actions_are_counted_and_one_past_the_limit_never_runs() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;

    for n in 0..4 {
        let answer = game
            .engine
            .tool(
                Side::Blue,
                round.id,
                key(10 + n),
                request("restart", json!({ "service": "tasks" })),
            )
            .await
            .unwrap();
        assert_eq!(
            answer.result.unwrap().output,
            "deployment tasks restarted: its pods are being replaced by a new revision"
        );
        assert_eq!(answer.budget.actions.used, u32::try_from(n).unwrap() + 1);
    }
    let fifth = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(20),
            request("scale", json!({ "service": "tasks", "replicas": 3 })),
        )
        .await
        .unwrap();

    assert_eq!(
        fifth.refusal(),
        Some((
            RefusalReason::ActionLimitReached,
            "the 4 actions of the round are used"
        ))
    );
    assert_eq!(fifth.result, None);
    assert_eq!((fifth.budget.calls.used, fifth.budget.actions.used), (5, 4));
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::Restart(Service::Tasks))),
        4
    );
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::Scale { .. })),
        0
    );
    // Observing goes on.
    let pods = game
        .engine
        .tool(Side::Blue, round.id, key(21), request("pods", json!({})))
        .await
        .unwrap();
    assert!(pods.is_allowed());
    assert_eq!((pods.budget.calls.used, pods.budget.actions.used), (6, 4));
}

#[tokio::test(start_paused = true)]
async fn a_declare_sent_to_the_tools_is_graded_like_a_diagnosis() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    let declare = request(
        "declare",
        json!({ "service": "notifier", "kind": "network_latency" }),
    );

    let graded = game
        .engine
        .tool(Side::Blue, round.id, key(5), declare.clone())
        .await
        .unwrap();

    assert_eq!(
        graded
            .diagnosis()
            .map(|graded| (graded.outcome, graded.attempt)),
        Some((DiagnosisOutcome::Correct, 1))
    );
    assert_eq!(
        game.engine.snapshot().round.unwrap().phase,
        Phase::Recovering
    );
    assert!(game.cluster.objects().is_empty());
    // The same request gets the same answer; the diagnosis endpoint with the
    // same key is another request.
    assert_eq!(
        game.engine
            .tool(Side::Blue, round.id, key(5), declare)
            .await
            .unwrap(),
        graded
    );
    let typed = game
        .engine
        .diagnosis(
            round.id,
            key(5),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await;
    assert!(
        matches!(typed, Err(RequestError::KeyReused(_))),
        "{typed:?}"
    );
    // Blue's turn is over.
    let after = game
        .engine
        .tool(Side::Blue, round.id, key(6), request("pods", json!({})))
        .await;
    assert!(
        matches!(after, Err(RequestError::WrongPhase(_))),
        "{after:?}"
    );
}

// --- Refused calls and the sides ---------------------------------------------------

#[tokio::test(start_paused = true)]
async fn red_observes_in_its_turn_and_cannot_act_or_declare() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;
    let args = json!({ "service": "tasks", "kind": "pod_kill" });

    // The observation tools run, on Red's own budget.
    let pods = game
        .engine
        .tool(Side::Red, round.id, key(1), request("pods", json!({})))
        .await
        .unwrap();
    assert!(pods.call.verdict.is_allowed(), "{pods:?}");
    assert_eq!(pods.call.side, Side::Red);
    let output = pods.result.as_ref().unwrap().output.clone();
    assert!(output.contains("tasks"), "{output}");
    assert_eq!((pods.budget.calls.used, pods.budget.calls.limit), (1, 12));
    assert_eq!(pods.budget.actions.limit, 0);
    assert_eq!(game.engine.snapshot().red.calls.used, 1);

    // Actions, `declare` and names outside the catalogue are refused.
    for (n, tool) in ["restart", "declare", "exec"].into_iter().enumerate() {
        let answer = game
            .engine
            .tool(
                Side::Red,
                round.id,
                key(2 + n as u128),
                request(tool, args.clone()),
            )
            .await
            .unwrap();
        assert_eq!(
            answer.refusal(),
            Some((
                RefusalReason::ToolNotAllowed,
                format!("`{tool}` is not a red tool").as_str()
            )),
            "{tool}"
        );
        assert_eq!(answer.call.side, Side::Red);
        assert_eq!(answer.budget.calls.used, u32::try_from(n).unwrap() + 2);
    }
    // Recorded and published, the observation with its result.
    assert_eq!(game.store.calls_of(round.id).len(), 4);
    let published = game.published_calls();
    assert_eq!(published.len(), 4);
    assert!(published.iter().all(|call| call.side == Side::Red));
    assert_eq!(
        game.names()
            .iter()
            .filter(|name| **name == "tool.result")
            .count(),
        1
    );
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::Restart(_))),
        0
    );

    // Its 12 calls, then refused for the budget and not counted.
    for n in 4..12 {
        game.engine
            .tool(
                Side::Red,
                round.id,
                key(10 + n),
                request("events", json!({})),
            )
            .await
            .unwrap();
    }
    let over = game
        .engine
        .tool(Side::Red, round.id, key(100), request("pods", json!({})))
        .await
        .unwrap();
    assert_eq!(
        over.refusal().map(|(reason, _)| reason),
        Some(RefusalReason::CallBudgetExhausted)
    );
    assert_eq!(over.budget.calls.used, 12);
    assert_eq!(game.engine.snapshot().red.calls.used, 12);

    // Each side in its own turn only: Red observes before its attack, never
    // the fault it applied.
    let blue = game
        .engine
        .tool(Side::Blue, round.id, key(200), request("pods", json!({})))
        .await;
    assert!(matches!(blue, Err(RequestError::WrongPhase(_))), "{blue:?}");
    game.engine
        .attack(round.id, key(300), latency(Service::Notifier))
        .await
        .unwrap();
    let red = game
        .engine
        .tool(Side::Red, round.id, key(301), request("pods", json!({})))
        .await;
    assert!(matches!(red, Err(RequestError::WrongPhase(_))), "{red:?}");
    // Blue's budget is its own.
    let blue = game
        .engine
        .tool(Side::Blue, round.id, key(302), request("pods", json!({})))
        .await
        .unwrap();
    assert_eq!((blue.budget.calls.used, blue.budget.calls.limit), (1, 30));
}

#[tokio::test(start_paused = true)]
async fn red_observes_nothing_of_the_faults_of_earlier_rounds() {
    let game = Game::new().await;
    let first = game.blue_to_play(2).await;
    let attack = game.store.attack_of(first.id).unwrap();
    game.engine
        .diagnosis(
            first.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    let second = loop {
        let round = game.wait_for(Phase::Attack).await;
        if round.id != first.id {
            break round;
        }
    };
    // What Chaos Mesh records about the fault of the first round.
    game.cluster.add_event(Event {
        kind: crate::cluster::EventKind::Normal,
        reason: "Applied".to_owned(),
        message: "Successfully apply chaos for arena/notifier-1".to_owned(),
        object_kind: "NetworkChaos".to_owned(),
        object_name: format!("fault-{}", first.id),
        count: 1,
        last_seen: None,
    });

    let calls = [
        request("pods", json!({})),
        request("events", json!({})),
        request(
            "describe",
            json!({ "kind": "deployment", "name": "notifier" }),
        ),
        request("rollout_history", json!({ "service": "notifier" })),
        request("logs", json!({ "service": "notifier" })),
        request("promql", json!({ "query": "up" })),
    ];
    let mut seen = Vec::new();
    for (n, call) in calls.into_iter().enumerate() {
        let answer = game
            .engine
            .tool(Side::Red, second.id, key(10 + n as u128), call)
            .await
            .unwrap();
        assert!(answer.call.verdict.is_allowed(), "{answer:?}");
        seen.push(serde_json::to_string(&answer).unwrap());
    }

    for text in seen {
        assert!(!text.contains(&attack.justification), "{text}");
        assert!(!text.contains(attack.kind.as_str()), "{text}");
        assert!(!text.to_lowercase().contains("chaos"), "{text}");
    }
}

#[tokio::test(start_paused = true)]
async fn refused_calls_are_recorded_and_published_and_count_but_for_the_budget() {
    let game = Game::new().await;
    let tight = TournamentConfig {
        blue_budget: BlueBudget {
            tool_calls: 3,
            actions: 4,
        },
        ..config(1)
    };
    game.create(tight).await;
    let round = game.wait_for(Phase::Attack).await;
    game.engine
        .attack(round.id, key(1), latency(Service::Notifier))
        .await
        .unwrap();
    game.wait_for(Phase::InProgress).await;

    let mut answers = Vec::new();
    for (n, call) in [
        request("exec", json!({})),
        request("scale", json!({ "service": "tasks" })),
        request("scale", json!({ "service": "tasks", "replicas": 40 })),
        request("pods", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        answers.push(
            game.engine
                .tool(Side::Blue, round.id, key(10 + n as u128), call)
                .await
                .unwrap(),
        );
    }

    let reasons: Vec<RefusalReason> = answers
        .iter()
        .filter_map(|answer| answer.refusal().map(|(reason, _)| reason))
        .collect();
    assert_eq!(
        reasons,
        [
            RefusalReason::ToolNotAllowed,
            RefusalReason::InvalidArguments,
            RefusalReason::OutOfBounds,
            RefusalReason::CallBudgetExhausted,
        ]
    );
    let used: Vec<u32> = answers
        .iter()
        .map(|answer| answer.budget.calls.used)
        .collect();
    assert_eq!(used, [1, 2, 3, 3]);
    assert!(answers.iter().all(|answer| answer.result.is_none()));
    assert_eq!(
        game.published_calls(),
        answers
            .iter()
            .map(|answer| answer.call.clone())
            .collect::<Vec<_>>()
    );
    assert!(!game.names().contains(&"tool.result"));
    assert_eq!(game.store.calls_of(round.id).len(), 4);
    assert_eq!(game.engine.snapshot().blue.calls.used, 3);
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::Scale { .. })),
        0
    );
}

#[tokio::test(start_paused = true)]
async fn a_call_the_tool_refuses_from_what_it_read_is_recorded_refused() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    let logs = request("logs", json!({ "service": "tasks", "pod": "tasks-9" }));

    let answer = game
        .engine
        .tool(Side::Blue, round.id, key(5), logs.clone())
        .await
        .unwrap();

    assert_eq!(
        answer.refusal(),
        Some((
            RefusalReason::InvalidArguments,
            "\"tasks-9\" is not a pod of tasks; its pods: tasks-1, tasks-2"
        ))
    );
    assert_eq!(answer.result, None);
    assert_eq!(answer.budget.calls.used, 1);
    assert_eq!(game.store.calls_of(round.id), [(answer.call.clone(), None)]);
    // Published once, refused, without a result.
    assert_eq!(game.published_calls(), std::slice::from_ref(&answer.call));
    assert!(!game.names().contains(&"tool.result"));
    assert_eq!(
        game.engine
            .tool(Side::Blue, round.id, key(5), logs)
            .await
            .unwrap(),
        answer
    );
}

// --- Idempotency -----------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_tool_call_is_answered_once_whatever_the_retries() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    let restart = request("restart", json!({ "service": "gateway" }));

    let first = game
        .engine
        .tool(Side::Blue, round.id, key(5), restart.clone())
        .await
        .unwrap();
    let replay = game
        .engine
        .tool(Side::Blue, round.id, key(5), restart)
        .await
        .unwrap();
    let other = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(5),
            request("restart", json!({ "service": "tasks" })),
        )
        .await;

    assert_eq!(replay, first);
    assert!(
        matches!(other, Err(RequestError::KeyReused(_))),
        "{other:?}"
    );
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::Restart(_))),
        1
    );
    let blue = game.engine.snapshot().blue;
    assert_eq!((blue.calls.used, blue.actions.used), (1, 1));
    assert_eq!(game.published_calls().len(), 1);
    // A refusal is a stored answer too.
    let refused = request("scale", json!({ "service": "tasks", "replicas": 9 }));
    let answer = game
        .engine
        .tool(Side::Blue, round.id, key(6), refused.clone())
        .await
        .unwrap();
    assert_eq!(
        game.engine
            .tool(Side::Blue, round.id, key(6), refused)
            .await
            .unwrap(),
        answer
    );
    // The key of a tool call is not one of the diagnosis endpoint.
    let diagnosis = game
        .engine
        .diagnosis(
            round.id,
            key(5),
            diagnosis(Service::Tasks, FaultKind::PodKill),
        )
        .await;
    assert!(
        matches!(diagnosis, Err(RequestError::KeyReused(_))),
        "{diagnosis:?}"
    );
    // Red's attack, and Blue's two calls.
    assert_eq!(game.store.answer_count(), 3);
}

#[tokio::test(start_paused = true)]
async fn the_same_request_sent_while_the_call_runs_gets_its_answer_and_runs_nothing() {
    let (game, slow) = Game::slow().await;
    let round = game.blue_to_play(1).await;
    slow.hold(Operation::Restart);
    let restart = request("restart", json!({ "service": "tasks" }));

    let first = game.call_later(round.id, 5, restart.clone());
    slow.holds(1).await;
    let second = game.call_later(round.id, 5, restart);
    let other = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(5),
            request("restart", json!({ "service": "gateway" })),
        )
        .await;
    settle().await;
    assert!(!second.is_finished());
    slow.release();

    let (first, second) = (
        first.await.unwrap().unwrap(),
        second.await.unwrap().unwrap(),
    );
    assert!(
        matches!(other, Err(RequestError::KeyReused(_))),
        "{other:?}"
    );
    assert_eq!(second, first);
    assert!(first.is_allowed());
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::Restart(_))),
        1
    );
    assert_eq!(game.engine.snapshot().blue.actions.used, 1);
}

// --- Running outside the engine --------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_slow_tool_holds_up_no_other_request() {
    let (game, slow) = Game::slow().await;
    let round = game.blue_to_play(1).await;
    slow.hold(Operation::Logs);
    let logs = game.call_later(round.id, 5, request("logs", json!({ "service": "tasks" })));
    slow.holds(1).await;

    // Meanwhile the engine serves Blue's other calls, its diagnosis and its
    // status, which counts the call that runs.
    let pods = game
        .engine
        .tool(Side::Blue, round.id, key(6), request("pods", json!({})))
        .await
        .unwrap();
    let wrong = game
        .engine
        .diagnosis(
            round.id,
            key(7),
            diagnosis(Service::Tasks, FaultKind::PodKill),
        )
        .await
        .unwrap();
    let status = game
        .engine
        .current_round(Side::Blue, None, Duration::ZERO)
        .await;
    assert!(pods.is_allowed());
    assert_eq!(pods.budget.calls.used, 2);
    assert_eq!(wrong.diagnosis().unwrap().outcome, DiagnosisOutcome::Wrong);
    assert_eq!(status.status.unwrap().budget.calls.used, 3);
    assert!(!logs.is_finished());

    slow.release();
    let logs = logs.await.unwrap().unwrap();
    assert!(logs.is_allowed());
    assert!(
        logs.result
            .as_ref()
            .unwrap()
            .output
            .starts_with("tasks-1 (tasks)"),
        "{logs:?}"
    );
    // Its events come when it returns, after those served meanwhile.
    let published: Vec<ToolName> = game
        .published_calls()
        .into_iter()
        .map(|call| call.tool)
        .collect();
    assert_eq!(
        published,
        [ToolName::Pods, ToolName::Declare, ToolName::Logs]
    );
    assert_eq!(
        &game.names()[4..],
        [["tool.call", "tool.result"]; 3].concat()
    );
}

#[tokio::test(start_paused = true)]
async fn a_call_running_at_the_deadline_keeps_its_answer_and_the_cleanup_waits_for_it() {
    let (game, slow) = Game::slow().await;
    let round = game.blue_to_play(1).await;
    let deadline = game.engine.snapshot().phase_deadline.unwrap();
    let clock = game.engine.clock();
    tokio::time::sleep_until(clock.instant_at(deadline - chrono::TimeDelta::seconds(1))).await;
    slow.hold(Operation::Restart);
    let restart = game.call_later(
        round.id,
        5,
        request("restart", json!({ "service": "notifier" })),
    );
    slow.holds(1).await;

    // The round ends at its deadline all the same; what comes after is late.
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.finished_at, Some(deadline));
    assert_eq!(finished.winner, Some(Side::Red));
    let late = game
        .engine
        .tool(Side::Blue, round.id, key(6), request("pods", json!({})))
        .await;
    assert!(
        matches!(late, Err(RequestError::RoundFinished(_))),
        "{late:?}"
    );
    // The cleanup waits for the call: the fault is still in the cluster.
    tokio::time::sleep(secs(10)).await;
    assert_eq!(game.cluster.objects().len(), 1);
    assert!(!restart.is_finished());

    slow.release();
    let answer = restart.await.unwrap().unwrap();
    assert!(answer.is_allowed());
    assert!(!answer.result.as_ref().unwrap().is_error);
    game.wait_for_end().await;
    assert!(game.cluster.objects().is_empty());
    // The restart reached the cluster before the cleanup removed the fault.
    let calls = game.cluster.calls();
    let restarted = calls
        .iter()
        .position(|call| matches!(call, Call::Restart(Service::Notifier)))
        .unwrap();
    let removed = calls
        .iter()
        .position(|call| matches!(call, Call::DeleteObject { .. }))
        .unwrap();
    assert!(restarted < removed, "{calls:?}");
    // Its events come after the end of the round, and are not scored.
    let names = game.names();
    assert_eq!(
        &names[names.len() - 3..],
        ["round.finished", "tool.call", "tool.result"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_call_that_does_not_return_in_time_fails() {
    let (game, slow) = Game::slow().await;
    let round = game.blue_to_play(1).await;
    slow.hold(Operation::Scale);
    slow.hold(Operation::ListEvents);
    let before = game.now();

    let scale = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(5),
            request("scale", json!({ "service": "notifier", "replicas": 3 })),
        )
        .await
        .unwrap();
    let waited = (game.now() - before).to_std().unwrap();
    let events = game
        .engine
        .tool(Side::Blue, round.id, key(6), request("events", json!({})))
        .await
        .unwrap();

    assert!(waited >= secs(25) && waited < secs(26), "{waited:?}");
    assert!(scale.is_allowed());
    let result = scale.result.unwrap();
    assert!(result.is_error);
    assert_eq!(
        result.output,
        "scale failed: no answer within 25 s: the change may have been made all the same"
    );
    assert_eq!(scale.budget.actions.used, 1);
    assert_eq!(
        events.result.unwrap().output,
        "events failed: no answer within 25 s"
    );
}

#[tokio::test(start_paused = true)]
async fn a_call_whose_request_goes_away_runs_to_its_end_and_keeps_its_answer() {
    let (game, slow) = Game::slow().await;
    let round = game.blue_to_play(1).await;
    slow.hold(Operation::Restart);
    let restart = request("restart", json!({ "service": "tasks" }));
    let gone = game.call_later(round.id, 5, restart.clone());
    slow.holds(1).await;

    // The client gives up on its request while the call runs.
    gone.abort();
    slow.release();
    settle().await;

    // The call ran, and its key gives its answer.
    let replay = game
        .engine
        .tool(Side::Blue, round.id, key(5), restart)
        .await
        .unwrap();
    assert_eq!(
        replay.result.unwrap().output,
        "deployment tasks restarted: its pods are being replaced by a new revision"
    );
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::Restart(_))),
        1
    );
    assert_eq!(game.published_calls().len(), 1);
}

// --- Failures of the referee ---------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_result_lost_with_the_referee_is_answered_as_lost_and_the_tool_never_runs_again() {
    let (game, slow) = Game::slow().await;
    let round = game.blue_to_play(1).await;
    slow.hold(Operation::Restart);
    let restart = request("restart", json!({ "service": "tasks" }));
    let waiting = game.call_later(round.id, 5, restart.clone());
    slow.holds(1).await;

    // The referee stops while the call runs, and comes back.
    let game = game.restart().await;
    let stopped = waiting.await.unwrap();
    assert!(
        matches!(stopped, Err(RequestError::Internal(_))),
        "{stopped:?}"
    );

    // The call was recorded as allowed, and is counted.
    let blue = game.engine.snapshot().blue;
    assert_eq!((blue.calls.used, blue.actions.used), (1, 1));
    let replay = game
        .engine
        .tool(Side::Blue, round.id, key(5), restart)
        .await
        .unwrap();
    assert!(replay.is_allowed());
    assert_eq!(
        replay.result.unwrap(),
        common::ToolResult {
            call_id: replay.call.id,
            output: "restart failed: its result was lost when the referee stopped, and the \
                     call is not run again"
                .to_owned(),
            is_error: true,
            diagnosis: None,
        }
    );
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::Restart(_))),
        0
    );
}

#[tokio::test(start_paused = true)]
async fn a_call_the_record_refuses_runs_nothing_and_one_it_cannot_finish_is_answered_as_lost() {
    let (game, slow) = Game::slow().await;
    let round = game.blue_to_play(1).await;
    let restart = request("restart", json!({ "service": "tasks" }));

    // The database is down when the call comes: nothing runs or counts.
    game.store.set_available(false);
    let down = game
        .engine
        .tool(Side::Blue, round.id, key(5), restart.clone())
        .await;
    game.store.set_available(true);
    assert!(matches!(down, Err(RequestError::Internal(_))), "{down:?}");
    assert_eq!(game.engine.snapshot().blue.calls.used, 0);

    // Down when the call returns: an error now, the lost result after.
    slow.hold(Operation::Restart);
    let running = game.call_later(round.id, 6, restart.clone());
    slow.holds(1).await;
    game.store.set_available(false);
    slow.release();
    let failed = running.await.unwrap();
    game.store.set_available(true);
    assert!(
        matches!(failed, Err(RequestError::Internal(_))),
        "{failed:?}"
    );
    let replay = game
        .engine
        .tool(Side::Blue, round.id, key(6), restart)
        .await
        .unwrap();
    assert!(replay.result.unwrap().is_error);
    assert_eq!(
        game.cluster_calls(|call| matches!(call, Call::Restart(_))),
        1
    );
    assert!(game.published_calls().is_empty());
}

// --- The score ----------------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_tool_call_counts_in_the_score_as_soon_as_it_is_published() {
    let game = Game::scored(Arc::new(crate::scoring::ScoringRules::standard())).await;
    let round = game.blue_to_play(1).await;
    let before = game.score_updates().len();

    // No time passes: no SLO sample comes between the calls.
    game.engine
        .tool(
            Side::Blue,
            round.id,
            key(5),
            request("scale", json!({ "service": "tasks", "replicas": 40 })),
        )
        .await
        .unwrap();
    let after_refusal = game.score_updates();
    // `tasks` is not the target: a useless action.
    game.engine
        .tool(
            Side::Blue,
            round.id,
            key(6),
            request("restart", json!({ "service": "tasks" })),
        )
        .await
        .unwrap();
    let after_restart = game.score_updates();

    assert_eq!(after_refusal.len(), before + 1);
    assert_eq!(after_refusal.last().unwrap().round.blue, -5);
    assert_eq!(after_restart.len(), before + 2);
    assert_eq!(after_restart.last().unwrap().round.blue, -15);
    assert_eq!(
        game.store.rounds()[0].round.score,
        after_restart.last().unwrap().round
    );
    let names = game.names();
    assert_eq!(
        &names[names.len() - 5..],
        [
            "tool.call",
            "score.updated",
            "tool.call",
            "tool.result",
            "score.updated"
        ]
    );
}

// --- What is recorded and published -----------------------------------------------------

#[tokio::test(start_paused = true)]
async fn arguments_holding_nul_are_recorded_answered_and_published_escaped() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    let sent = json!({ "service": "tasks", "note\u{0}": ["a\u{0}b"] });

    let pods = game
        .engine
        .tool(Side::Blue, round.id, key(5), request("pods", sent.clone()))
        .await
        .unwrap();
    // An argument the tool reads is ruled on as it was sent.
    let query = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(6),
            request("promql", json!({ "query": "up\u{0}" })),
        )
        .await
        .unwrap();
    let declare = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(7),
            request(
                "declare",
                json!({ "service": "tasks", "kind": "pod_kill", "why": "\u{0}" }),
            ),
        )
        .await
        .unwrap();
    let named = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(8),
            ToolRequest::new("ex\u{0}ec", Map::new()),
        )
        .await
        .unwrap();

    // Unknown arguments are ignored, and kept with their NUL escaped.
    assert!(pods.is_allowed());
    assert_eq!(
        Value::Object(pods.call.args.clone()),
        json!({ "service": "tasks", "note\\u{0}": ["a\\u{0}b"] })
    );
    assert_eq!(
        query.refusal(),
        Some((
            RefusalReason::InvalidArguments,
            "query contains control or invisible characters"
        ))
    );
    assert_eq!(query.call.args["query"], json!("up\\u{0}"));
    assert_eq!(
        declare.diagnosis().map(|graded| graded.outcome),
        Some(DiagnosisOutcome::Wrong)
    );
    assert_eq!(declare.call.args["why"], json!("\\u{0}"));
    assert_eq!(named.call.tool, ToolName::Other("ex\\u{0}ec".to_owned()));
    assert_eq!(
        named.refusal().map(|(reason, _)| reason),
        Some(RefusalReason::ToolNotAllowed)
    );
    // What is recorded and published is what was answered.
    let recorded: Vec<ToolCall> = game
        .store
        .calls_of(round.id)
        .into_iter()
        .map(|(call, _)| call)
        .collect();
    let answered = [pods.call.clone(), query.call, declare.call, named.call];
    assert_eq!(recorded, answered);
    assert_eq!(game.published_calls(), answered);
    for event in game.events.events() {
        let text = serde_json::to_string(&event.payload).unwrap();
        assert!(!text.contains("\\u0000"), "{text}");
    }
    // The key still matches the request as it was sent.
    assert_eq!(
        game.engine
            .tool(Side::Blue, round.id, key(5), request("pods", sent))
            .await
            .unwrap(),
        pods
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_blue_is_answered_or_the_tools_publish_tells_the_attack() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    let attack = game.store.attack_of(round.id).unwrap();
    let calls = [
        request("pods", json!({})),
        request("events", json!({})),
        request(
            "describe",
            json!({ "kind": "deployment", "name": "notifier" }),
        ),
        request("rollout_history", json!({ "service": "notifier" })),
        request("logs", json!({ "service": "notifier" })),
        request("promql", json!({ "query": "up" })),
        request("restart", json!({ "service": "notifier" })),
        request("exec", json!({})),
        request("scale", json!({ "service": "notifier", "replicas": 0 })),
    ];

    let mut seen = Vec::new();
    for (n, call) in calls.into_iter().enumerate() {
        let answer = game
            .engine
            .tool(Side::Blue, round.id, key(10 + n as u128), call)
            .await
            .unwrap();
        seen.push(serde_json::to_string(&answer).unwrap());
    }
    for event in game.events.events() {
        if matches!(
            event.payload,
            EventPayload::ToolCall(_) | EventPayload::ToolResult(_)
        ) {
            seen.push(serde_json::to_string(&event.payload).unwrap());
        }
    }

    assert_eq!(seen.len(), 9 + 9 + 7);
    for text in seen {
        assert!(!text.contains(&attack.justification), "{text}");
        assert!(!text.contains(attack.kind.as_str()), "{text}");
        assert!(!text.to_lowercase().contains("chaos"), "{text}");
    }
}
