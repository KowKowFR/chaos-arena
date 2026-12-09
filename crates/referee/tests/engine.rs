//! The round engine on a real PostgreSQL: rounds played through
//! `PgGameStore` and the event bus on the `events` table, with the fake
//! cluster and scripted SLO readings, in real time with short settings.
//!
//! Every test works in a schema of its own (see `support`). Without
//! `DATABASE_URL` they are skipped with a message, except in CI where that
//! is a failure.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use common::agent_api::{AttackVerdict, IdempotencyKey, ToolRequest};
use common::read_api::{
    BluePlayer, RedPlayer, RoundOutcome, StepDetail, Tournament, TournamentConfig, TournamentStatus,
};
use common::{
    Attack, Diagnosis, DiagnosisOutcome, EventPayload, FaultKind, Phase, RefusalReason, Round,
    ScoreUpdate, Service, Side, ToolCall, ToolCallId, ToolName, ToolVerdict,
};
use referee::bus::{EventBus, PgEventStore, Settings as BusSettings};
use referee::cluster::FakeCluster;
use referee::db::engine_lock::{EngineLock, RETRY_DELAY};
use referee::db::{events, idempotency_keys, rounds, tool_calls, tournaments};
use referee::engine::{
    Clock, Deps, Engine, FakeSlo, LogOnlySync, NoScoring, PgGameStore, RequestError, Settings,
    SloThresholds,
};
use referee::faults::Catalogue;
use referee::round::Outcome;
use referee::scoring::{score_round, ScoringRules};
use referee::tools::prometheus::FakePrometheus;
use serde_json::json;
use sqlx::types::Uuid;
use sqlx::PgPool;
use support::TestDb;
use tokio::time::timeout;

const DEADLINE: Duration = Duration::from_secs(30);

/// The numbers of the game, shrunk so that a round takes about a second.
fn quick() -> Settings {
    Settings {
        slo_poll_interval: Duration::from_millis(50),
        calm_period: Duration::from_millis(100),
        recovery_period: Duration::from_millis(100),
        green_period: Duration::from_millis(200),
        green_timeout: Duration::from_secs(10),
        retry_delay: Duration::from_millis(50),
        sweep_interval: Duration::from_millis(500),
        max_wait: Duration::from_secs(2),
        red_call_budget: 30,
    }
}

/// A tournament of `rounds` rounds of 20 s at most: 2 s for Red, 10 s for
/// Blue.
fn config(rounds: u32) -> TournamentConfig {
    TournamentConfig {
        rounds,
        max_round_duration_ms: 20_000,
        ..TournamentConfig::new(RedPlayer::Random { seed: Some(3) }, BluePlayer::Runbook)
    }
}

fn key(n: u128) -> IdempotencyKey {
    IdempotencyKey(Uuid::from_u128(n))
}

fn latency() -> Attack {
    Attack {
        kind: FaultKind::NetworkLatency,
        target: Service::Notifier,
        intensity: Some(600),
        justification: "Blue missed two network faults out of six.".to_owned(),
        second: None,
    }
}

fn diagnosis(service: Service, kind: FaultKind) -> Diagnosis {
    Diagnosis { service, kind }
}

/// A healthy target with its load generator.
fn cluster() -> Arc<FakeCluster> {
    let cluster = FakeCluster::healthy();
    let mut k6 = FakeCluster::running_pod(Service::Gateway, "k6-6d8f9c7b5-x2x7q");
    k6.containers[0].name = "k6".to_owned();
    cluster.put_pod(None, k6);
    Arc::new(cluster)
}

async fn engine(pool: &PgPool, bus: &EventBus, cluster: &Arc<FakeCluster>) -> Engine {
    Engine::start(Deps {
        store: Arc::new(PgGameStore::new(pool.clone())),
        cluster: Arc::clone(cluster) as _,
        prometheus: Arc::new(FakePrometheus::new()),
        slo: Arc::new(FakeSlo::green()),
        sync: Arc::new(LogOnlySync),
        scoring: Arc::new(NoScoring),
        events: bus.clone(),
        clock: Clock::system(),
        settings: quick(),
        thresholds: SloThresholds::default(),
        catalogue: Catalogue::standard(),
    })
    .await
    .unwrap()
}

fn bus(pool: &PgPool) -> EventBus {
    EventBus::start(
        Arc::new(PgEventStore::new(pool.clone())),
        BusSettings::default(),
    )
}

async fn wait_for(engine: &Engine, phase: Phase) -> Round {
    let mut changes = engine.subscribe();
    timeout(DEADLINE, async move {
        loop {
            if let Some(round) = &changes.borrow_and_update().round {
                if round.phase == phase {
                    return round.clone();
                }
            }
            changes.changed().await.unwrap();
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no round reached `{phase}`"))
}

async fn wait_for_end(pool: &PgPool) {
    timeout(DEADLINE, async {
        while !tournaments::running(pool).await.unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the tournament never ended");
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn a_round_is_played_and_every_step_of_it_recorded() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let bus = bus(&pool);
    let cluster = cluster();
    let engine = engine(&pool, &bus, &cluster).await;

    let tournament = engine.create_tournament(config(1)).await.unwrap();
    let round = wait_for(&engine, Phase::Attack).await;
    let briefing = engine.briefing(round.id).await.unwrap();
    assert!(briefing.catalogue.iter().all(|entry| entry.available));
    let accepted = engine.attack(round.id, key(1), latency()).await.unwrap();
    assert_eq!(accepted.verdict, AttackVerdict::Accepted);
    let partial = engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    let correct = engine
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    assert_eq!(
        partial.diagnosis().unwrap().outcome,
        DiagnosisOutcome::Partial
    );
    assert_eq!(
        correct.diagnosis().unwrap().outcome,
        DiagnosisOutcome::Correct
    );
    let finished = wait_for(&engine, Phase::Finished).await;
    wait_for_end(&pool).await;

    let stored = tournaments::find(&pool, tournament.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.status, TournamentStatus::Finished);
    assert_eq!(stored.config, tournament.config);
    let round_row = referee::db::rounds::find_stored(&pool, round.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(round_row.round, finished);
    assert_eq!(round_row.round.winner, Some(Side::Blue));
    assert_eq!(Some(round_row.phase_since), finished.finished_at);
    assert_eq!(
        referee::db::attacks::find(&pool, round.id).await.unwrap(),
        Some(latency())
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM injections WHERE removed_at IS NOT NULL"
        )
        .await,
        1
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM injections").await, 1);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM tool_calls WHERE tool = 'declare'"
        )
        .await,
        2
    );
    assert_eq!(
        referee::db::diagnoses::list_for_round(&pool, round.id)
            .await
            .unwrap()
            .iter()
            .map(|graded| graded.outcome)
            .collect::<Vec<_>>(),
        [DiagnosisOutcome::Partial, DiagnosisOutcome::Correct]
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM idempotency_keys").await,
        3
    );
    assert!(cluster.objects().is_empty());

    let names: Vec<&str> = events::list_for_round(&pool, round.id)
        .await
        .unwrap()
        .iter()
        .map(|event| event.payload.name())
        .filter(|name| *name != "slo.sample")
        .collect();
    assert_eq!(
        names,
        [
            "round.opened",
            "round.phase",
            "red.attack",
            "round.phase",
            "tool.call",
            "tool.result",
            "tool.call",
            "tool.result",
            "round.phase",
            "round.phase",
            // The final score, published with the end of every round.
            "score.updated",
            "round.finished"
        ]
    );
    let samples = events::list_for_round(&pool, round.id)
        .await
        .unwrap()
        .into_iter()
        .filter(|event| matches!(event.payload, EventPayload::SloSample(_)))
        .count();
    assert!(samples > 0);

    engine.shutdown().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn blue_s_tool_calls_are_recorded_with_their_verdicts_results_and_keys() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let bus = bus(&pool);
    let cluster = cluster();
    let first = engine(&pool, &bus, &cluster).await;
    first.create_tournament(config(1)).await.unwrap();
    let round = wait_for(&first, Phase::Attack).await;
    first.attack(round.id, key(1), latency()).await.unwrap();
    let tool = |name: &str, args: serde_json::Value| {
        ToolRequest::new(name, args.as_object().cloned().unwrap())
    };
    let calls = [
        // Allowed, with an argument the database could not hold as sent.
        (
            key(10),
            tool(
                "pods",
                json!({ "service": "tasks", "note\u{0}": "a\u{0}b" }),
            ),
        ),
        // Refused by the tool, from what it read.
        (
            key(11),
            tool("logs", json!({ "service": "tasks", "pod": "tasks-9" })),
        ),
        // Refused by the guardrails.
        (
            key(12),
            tool("scale", json!({ "service": "tasks", "replicas": 40 })),
        ),
        // An action.
        (key(13), tool("restart", json!({ "service": "gateway" }))),
    ];

    let mut answers = Vec::new();
    for (key, request) in &calls {
        answers.push(
            first
                .tool(Side::Blue, round.id, *key, request.clone())
                .await
                .unwrap(),
        );
    }

    assert!(answers[0].is_allowed());
    assert_eq!(answers[0].call.args["note\\u{0}"], json!("a\\u{0}b"));
    let refusals: Vec<Option<RefusalReason>> = answers
        .iter()
        .map(|answer| answer.refusal().map(|(reason, _)| reason))
        .collect();
    assert_eq!(
        refusals,
        [
            None,
            Some(RefusalReason::InvalidArguments),
            Some(RefusalReason::OutOfBounds),
            None
        ]
    );
    assert_eq!(
        (answers[3].budget.calls.used, answers[3].budget.actions.used),
        (4, 1)
    );
    // Recorded as answered, and the keys hold the answers given.
    for ((key, _), answer) in calls.iter().zip(&answers) {
        assert_eq!(
            tool_calls::find(&pool, answer.call.id).await.unwrap(),
            Some(answer.call.clone())
        );
        assert_eq!(
            tool_calls::find_result(&pool, answer.call.id)
                .await
                .unwrap(),
            answer.result.clone()
        );
        let stored = idempotency_keys::find(&pool, Side::Blue, *key)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.body, Some(serde_json::to_value(answer).unwrap()));
    }
    let names: Vec<&str> = events::list_for_round(&pool, round.id)
        .await
        .unwrap()
        .iter()
        .map(|event| event.payload.name())
        .filter(|name| name.starts_with("tool."))
        .collect();
    assert_eq!(
        names,
        [
            "tool.call",
            "tool.result",
            "tool.call",
            "tool.call",
            "tool.call",
            "tool.result"
        ]
    );

    // A referee that restarts answers the same, and counts the same.
    first.shutdown().await;
    let second = engine(&pool, &bus, &cluster).await;
    for ((key, request), answer) in calls.iter().zip(&answers) {
        assert_eq!(
            second
                .tool(Side::Blue, round.id, *key, request.clone())
                .await
                .unwrap(),
            *answer
        );
    }
    let blue = second.snapshot().blue;
    assert_eq!((blue.calls.used, blue.actions.used), (4, 1));
    assert_eq!(count(&pool, "SELECT count(*) FROM tool_calls").await, 4);

    second.shutdown().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_game_is_resumed_from_the_database_after_a_restart() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let bus = bus(&pool);
    let cluster = cluster();
    let first = engine(&pool, &bus, &cluster).await;
    first.create_tournament(config(1)).await.unwrap();
    let round = wait_for(&first, Phase::Attack).await;
    let accepted = first.attack(round.id, key(1), latency()).await.unwrap();
    let wrong = first
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Gateway, FaultKind::PodKill),
        )
        .await
        .unwrap();
    let deadline = first.snapshot().phase_deadline;
    first.shutdown().await;

    let second = engine(&pool, &bus, &cluster).await;

    // Where the record says: same round, phase, deadline and budget; the
    // fault still in the cluster; the keys answering as before.
    let shown = second.snapshot();
    assert_eq!(shown.round.as_ref().map(|shown| shown.id), Some(round.id));
    assert_eq!(
        shown.round.as_ref().map(|shown| shown.phase),
        Some(Phase::InProgress)
    );
    assert_eq!(shown.phase_deadline, deadline);
    assert_eq!(shown.blue.diagnoses.used, 1);
    assert_eq!(shown.blue.calls.used, 1);
    assert_eq!(cluster.objects().len(), 1);
    assert_eq!(
        second.attack(round.id, key(1), latency()).await.unwrap(),
        accepted
    );
    let replayed = second
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Gateway, FaultKind::PodKill),
        )
        .await
        .unwrap();
    assert_eq!(replayed, wrong);
    let reused = second
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::PodKill),
        )
        .await;
    assert!(
        matches!(reused, Err(RequestError::KeyReused(_))),
        "{reused:?}"
    );

    let correct = second
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    assert_eq!(correct.diagnosis().unwrap().attempt, 2);
    assert!(cluster.objects().is_empty());
    let finished = wait_for(&second, Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Blue));
    wait_for_end(&pool).await;

    second.shutdown().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_second_engine_on_the_same_database_waits_until_the_first_stops() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let bus = bus(&pool);
    let cluster = cluster();
    let first_lock = EngineLock::acquire(&pool, RETRY_DELAY).await.unwrap();
    let first = engine(&pool, &bus, &cluster).await;
    // Phases of minutes: the round is still waiting for Red's attack however
    // long the steps below take, so no deadline decides the outcome.
    let lasting = TournamentConfig {
        max_round_duration_ms: 600_000,
        ..config(1)
    };
    first.create_tournament(lasting).await.unwrap();
    let round = wait_for(&first, Phase::Attack).await;

    // A second referee starts on the same database, as `main` does: the
    // lock, then the engine.
    let second = tokio::spawn({
        let (pool, bus, cluster) = (pool.clone(), bus.clone(), Arc::clone(&cluster));
        async move {
            let lock = EngineLock::acquire(&pool, Duration::from_millis(20))
                .await
                .unwrap();
            (lock, engine(&pool, &bus, &cluster).await)
        }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !second.is_finished(),
        "a second engine started while the first plays"
    );
    assert!(EngineLock::try_acquire(&pool).await.unwrap().is_none());
    // Only the first plays the round.
    first.attack(round.id, key(1), latency()).await.unwrap();
    // An engine on another schema is not held back.
    let other_db = TestDb::create().await.unwrap();
    let other_pool = other_db.pool().await;
    let other_lock = EngineLock::try_acquire(&other_pool).await.unwrap();
    assert!(other_lock.is_some());

    first.shutdown().await;
    first_lock.release().await.unwrap();
    let (second_lock, second) = timeout(DEADLINE, second).await.unwrap().unwrap();

    // The second resumes where the first stopped.
    let shown = second.snapshot();
    assert_eq!(shown.round.as_ref().map(|shown| shown.id), Some(round.id));
    assert_eq!(
        shown.round.as_ref().map(|shown| shown.phase),
        Some(Phase::InProgress)
    );
    assert_eq!(cluster.objects().len(), 1);

    second.shutdown().await;
    second_lock.release().await.unwrap();
    other_lock.unwrap().release().await.unwrap();
    other_pool.close().await;
    other_db.drop().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_refused_attack_is_a_stored_answer_and_the_next_round_forbids_the_same_kind() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let bus = bus(&pool);
    let cluster = cluster();
    let engine = engine(&pool, &bus, &cluster).await;
    engine.create_tournament(config(2)).await.unwrap();

    let first = wait_for(&engine, Phase::Attack).await;
    let refused = Attack {
        intensity: None,
        ..latency()
    };
    let answer = engine
        .attack(first.id, key(1), refused.clone())
        .await
        .unwrap();
    assert!(!answer.is_accepted());
    assert_eq!(
        engine.attack(first.id, key(1), refused).await.unwrap(),
        answer
    );
    engine.attack(first.id, key(2), latency()).await.unwrap();
    engine
        .diagnosis(
            first.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();

    // The second round opens after the green period, without the kind of the
    // first.
    let second = timeout(DEADLINE, async {
        loop {
            let round = wait_for(&engine, Phase::Attack).await;
            if round.number == 2 {
                return round;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let briefing = engine.briefing(second.id).await.unwrap();
    let unavailable: Vec<FaultKind> = briefing
        .catalogue
        .iter()
        .filter(|entry| !entry.available)
        .map(|entry| entry.kind)
        .collect();
    assert_eq!(unavailable, [FaultKind::NetworkLatency]);
    assert_eq!(briefing.history.len(), 1);
    assert_eq!(briefing.history[0].attack, latency());
    assert_eq!(
        briefing.history[0].diagnosis,
        Some(DiagnosisOutcome::Correct)
    );
    let again = engine.attack(second.id, key(4), latency()).await.unwrap();
    assert!(!again.is_accepted());

    engine.shutdown().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_scored_round_is_recorded_with_its_rules_its_score_and_its_facts() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let bus = bus(&pool);
    let cluster = cluster();
    let slo = Arc::new(FakeSlo::green());
    let rules = ScoringRules::standard();
    let engine = Engine::start(Deps {
        store: Arc::new(PgGameStore::new(pool.clone())),
        cluster: Arc::clone(&cluster) as _,
        prometheus: Arc::new(FakePrometheus::new()),
        slo: Arc::clone(&slo) as _,
        sync: Arc::new(LogOnlySync),
        scoring: Arc::new(rules.clone()),
        events: bus.clone(),
        clock: Clock::system(),
        settings: quick(),
        thresholds: SloThresholds::default(),
        catalogue: Catalogue::standard(),
    })
    .await
    .unwrap();

    let tournament = engine.create_tournament(config(1)).await.unwrap();
    assert_eq!(
        tournaments::find_scoring(&pool, tournament.id)
            .await
            .unwrap(),
        Some(rules.clone())
    );
    let round = wait_for(&engine, Phase::Attack).await;
    engine.attack(round.id, key(1), latency()).await.unwrap();
    slo.set_red();

    // A useless restart of `tasks`, recorded and published the way the
    // tools endpoint does it: the next reading counts it.
    let restart = ToolCall {
        id: ToolCallId(Uuid::from_u128(77)),
        side: Side::Blue,
        tool: ToolName::Restart,
        args: serde_json::json!({ "service": "tasks" })
            .as_object()
            .cloned()
            .unwrap(),
        verdict: ToolVerdict::Allowed,
    };
    referee::db::tool_calls::insert(&pool, round.id, &restart)
        .await
        .unwrap();
    bus.publish(
        round.id,
        Clock::system().now(),
        EventPayload::ToolCall(restart.clone()),
    )
    .await
    .unwrap();
    timeout(DEADLINE, async {
        while rounds::find(&pool, round.id)
            .await
            .unwrap()
            .unwrap()
            .score
            .blue
            != -10
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the useless action was never counted");

    engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    slo.set_green();
    let finished = wait_for(&engine, Phase::Finished).await;
    wait_for_end(&pool).await;

    // The final score is the score of the stored events, step by step.
    let stored = events::list_for_round(&pool, round.id).await.unwrap();
    let replayed = score_round(&stored, None, &rules);
    assert_eq!(replayed.outcome, Some(Outcome::Recovered));
    assert_eq!(finished.score, replayed.score);
    assert_eq!(
        rounds::find(&pool, round.id).await.unwrap().unwrap().score,
        finished.score
    );
    let updates: Vec<ScoreUpdate> = stored
        .iter()
        .filter_map(|event| match event.payload {
            EventPayload::ScoreUpdated(update) => Some(update),
            _ => None,
        })
        .collect();
    assert!(updates.iter().any(|update| update.round.blue == -10));
    assert_eq!(
        updates.last(),
        Some(&ScoreUpdate {
            round: finished.score,
            tournament: finished.score,
        })
    );

    // The facts the results are built on.
    let facts = rounds::find_facts(&pool, round.id).await.unwrap().unwrap();
    assert!(facts.detected_at.is_some());
    assert_eq!(facts.detected_at, replayed.detected_at);
    assert_eq!(facts.attack_effective, replayed.attack_effective);
    assert_eq!(
        referee::db::tool_calls::useless_of_round(&pool, round.id)
            .await
            .unwrap(),
        [restart.id]
    );

    engine.shutdown().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_stop_is_recorded_at_once_survives_a_restart_and_reads_as_stopped() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let bus = bus(&pool);
    let cluster = cluster();
    let first = engine(&pool, &bus, &cluster).await;
    let tournament = first.create_tournament(config(3)).await.unwrap();
    let round = wait_for(&first, Phase::Attack).await;
    first.attack(round.id, key(1), latency()).await.unwrap();
    wait_for(&first, Phase::InProgress).await;
    assert_eq!(cluster.objects().len(), 1);

    let stopped = first.stop_tournament(tournament.id).await.unwrap();

    // Recorded before the answer: the tournament, and the round finished
    // without a winner at the same instant, marked stopped.
    assert_eq!(stopped.status, TournamentStatus::Stopped);
    assert_eq!(
        stopped.stop_reason.as_deref(),
        Some(Tournament::OPERATOR_STOP_REASON)
    );
    assert_eq!(
        tournaments::find(&pool, tournament.id).await.unwrap(),
        Some(stopped.clone())
    );
    let row = rounds::find(&pool, round.id).await.unwrap().unwrap();
    assert_eq!((row.phase, row.winner), (Phase::Finished, None));
    assert_eq!(row.finished_at, stopped.ended_at);
    assert_eq!(
        rounds::find_stopped(&pool, round.id).await.unwrap(),
        Some(true)
    );
    // Its end is stored like any end.
    let names: Vec<&str> = events::list_for_round(&pool, round.id)
        .await
        .unwrap()
        .iter()
        .map(|event| event.payload.name())
        .filter(|name| *name != "slo.sample")
        .collect();
    assert_eq!(
        names[names.len() - 3..],
        ["round.phase", "score.updated", "round.finished"]
    );
    // The cleanup removes the fault.
    timeout(DEADLINE, async {
        while !cluster.objects().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the fault of the stopped round was never removed");

    // A referee that restarts does not resume it, and opens no round.
    first.shutdown().await;
    let second = engine(&pool, &bus, &cluster).await;
    assert!(tournaments::running(&pool).await.unwrap().is_empty());
    assert_eq!(
        second.snapshot().round.map(|shown| (shown.id, shown.phase)),
        Some((round.id, Phase::Finished))
    );
    assert_eq!(
        second.stop_tournament(tournament.id).await.unwrap(),
        stopped
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(count(&pool, "SELECT count(*) FROM rounds").await, 1);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM injections WHERE removed_at IS NULL"
        )
        .await,
        0
    );

    // The read API tells what happened.
    let results = referee::read_api::results::results(&pool, tournament.id)
        .await
        .unwrap();
    let matchup = &results.matchups[0];
    assert_eq!(matchup.tournament, stopped);
    assert_eq!(matchup.rounds[0].outcome, Some(RoundOutcome::Stopped));
    assert_eq!(matchup.rounds[0].attack, Some(latency()));
    assert_eq!((matchup.rounds_finished, matchup.rounds_won.none), (1, 1));
    assert_eq!(matchup.overall.rounds, 0);
    let log = referee::read_api::log::log(&pool, round.id).await.unwrap();
    assert_eq!(
        log.steps.last().map(|step| &step.detail),
        Some(&StepDetail::Finished {
            outcome: RoundOutcome::Stopped
        })
    );

    second.shutdown().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}
