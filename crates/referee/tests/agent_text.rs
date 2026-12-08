//! `POST /agents/rounds/{id}/text` on a real PostgreSQL: a round the engine
//! does not show is looked up in the record, and a round played through
//! `PgGameStore` and the bus on the `events` table keeps Red's reasoning out
//! of the table until its end.
//!
//! Every test works in a schema of its own (see `support`). Without
//! `DATABASE_URL` they are skipped with a message, except in CI where that
//! is a failure.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::env::VarError;
use std::sync::Arc;
use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use common::agent_api::paths;
use common::read_api::{BluePlayer, RedPlayer, TournamentConfig};
use common::{Event, EventPayload, Phase, PhaseChange, Round, RoundId, Score, Side, TournamentId};
use referee::bus::{EventBus, PgEventStore, Settings as BusSettings};
use referee::cluster::FakeCluster;
use referee::db::{events, rounds, tournaments};
use referee::engine::{
    Clock, Deps, Engine, FakeSlo, LogOnlySync, NoScoring, PgGameStore, Settings, SloThresholds,
};
use referee::faults::Catalogue;
use referee::tools::prometheus::FakePrometheus;
use referee::{AppState, Config};
use serde_json::{json, Value};
use sqlx::types::Uuid;
use sqlx::PgPool;
use support::TestDb;
use tokio::time::timeout;
use tower::ServiceExt;

const DEADLINE: Duration = Duration::from_secs(30);

const RED_KEY: &str = "red-0123456789abcdef0123456789abcdef0123456789";
const BLUE_KEY: &str = "blue-0123456789abcdef0123456789abcdef012345678";

/// The configuration of the referee, with the keys of both sides.
fn config(database_url: &str) -> Config {
    Config::from_lookup(|name| match name {
        "DATABASE_URL" => Ok(database_url.to_owned()),
        "RED_AGENT_KEY" => Ok(RED_KEY.to_owned()),
        "BLUE_AGENT_KEY" => Ok(BLUE_KEY.to_owned()),
        _ => Err(VarError::NotPresent),
    })
    .unwrap()
}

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

/// A healthy target with its load generator.
fn cluster() -> Arc<FakeCluster> {
    let cluster = FakeCluster::healthy();
    let mut k6 = FakeCluster::running_pod(common::Service::Gateway, "k6-6d8f9c7b5-x2x7q");
    k6.containers[0].name = "k6".to_owned();
    cluster.put_pod(None, k6);
    Arc::new(cluster)
}

async fn engine(pool: &PgPool, bus: &EventBus) -> Engine {
    Engine::start(Deps {
        store: Arc::new(PgGameStore::new(pool.clone())),
        cluster: cluster(),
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

async fn post(
    app: &Router,
    path: &str,
    key: &str,
    idempotency: Option<u128>,
    body: &Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json");
    if let Some(idempotency) = idempotency {
        request = request.header("idempotency-key", Uuid::from_u128(idempotency).to_string());
    }
    let request = request.body(Body::from(body.to_string())).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn chunk(
    app: &Router,
    round: RoundId,
    key: &str,
    seq: u64,
    text: &str,
) -> (StatusCode, Value) {
    let body = json!({ "seq": seq, "text": text });
    post(app, &paths::text(round), key, None, &body).await
}

fn ack(last_seq: u64) -> (StatusCode, Value) {
    (StatusCode::OK, json!({ "last_seq": last_seq }))
}

fn text_of(event: &Event, side: Side) -> Option<&str> {
    match &event.payload {
        EventPayload::AgentText(text) if text.side == side => Some(text.text.as_str()),
        _ => None,
    }
}

async fn red_rows(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM events WHERE type = 'agent.text' AND data->>'side' = 'red'",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_round_the_engine_does_not_show_is_looked_up_in_the_record() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let bus = EventBus::start(
        Arc::new(PgEventStore::new(pool.clone())),
        BusSettings::default(),
    );
    // An engine on an empty record of its own: it shows no round.
    let engine = support::idle_engine(bus.clone()).await;
    let app = referee::agents_app(AppState::new(
        config(test_db.url()),
        pool.clone(),
        bus.clone(),
        engine.clone(),
    ));
    let tournament = TournamentId(Uuid::from_u128(1));
    tournaments::insert(&pool, tournament, &json!({ "rounds": 2 }))
        .await
        .unwrap();
    let opened_at = "2026-12-07T14:45:00Z".parse().unwrap();
    let played = Round {
        id: RoundId(Uuid::from_u128(11)),
        tournament_id: tournament,
        number: 1,
        phase: Phase::Finished,
        score: Score::default(),
        winner: Some(Side::Blue),
        opened_at,
        finished_at: Some("2026-12-07T14:55:00Z".parse().unwrap()),
    };
    // Left in `attack` by a tournament that stopped.
    let stale = Round {
        id: RoundId(Uuid::from_u128(12)),
        number: 2,
        phase: Phase::Attack,
        winner: None,
        finished_at: None,
        ..played.clone()
    };
    rounds::insert(&pool, &played).await.unwrap();
    rounds::insert(&pool, &stale).await.unwrap();

    for (round, number) in [(played.id, 1), (stale.id, 2)] {
        let (status, body) = chunk(&app, round, BLUE_KEY, 1, "too late").await;

        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body,
            json!({ "error": { "code": "round_finished", "message": format!("round {number} is finished") } })
        );
    }
    let unknown = RoundId(Uuid::from_u128(99));
    let (status, body) = chunk(&app, unknown, RED_KEY, 1, "which round?").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body,
        json!({ "error": { "code": "round_not_found", "message": format!("round {unknown} does not exist") } })
    );
    bus.flush().await.unwrap();
    assert!(events::list_after(&pool, 0, 100).await.unwrap().is_empty());

    engine.shutdown().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn red_reasoning_is_stored_at_the_end_of_its_round_and_blue_reasoning_as_it_comes() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let bus = EventBus::start(
        Arc::new(PgEventStore::new(pool.clone())),
        BusSettings::default(),
    );
    let engine = engine(&pool, &bus).await;
    let app = referee::agents_app(AppState::new(
        config(test_db.url()),
        pool.clone(),
        bus.clone(),
        engine.clone(),
    ));
    engine
        .create_tournament(TournamentConfig {
            rounds: 1,
            max_round_duration_ms: 20_000,
            ..TournamentConfig::new(RedPlayer::Random { seed: Some(3) }, BluePlayer::Runbook)
        })
        .await
        .unwrap();
    let round = wait_for(&engine, Phase::Attack).await;

    // Red writes, sends a chunk twice, then attacks.
    let red = ["I will slow the notifier down: ", "Blue misses latency."];
    assert_eq!(chunk(&app, round.id, RED_KEY, 1, red[0]).await, ack(1));
    assert_eq!(chunk(&app, round.id, RED_KEY, 2, red[1]).await, ack(2));
    assert_eq!(chunk(&app, round.id, RED_KEY, 2, red[1]).await, ack(2));
    assert_eq!(
        chunk(&app, round.id, BLUE_KEY, 1, "Waiting for the attack. ").await,
        ack(1)
    );
    let attack = json!({
        "kind": "network_latency",
        "target": "notifier",
        "intensity": 600,
        "justification": "Blue misses latency."
    });
    let (status, answer) = post(&app, &paths::attack(round.id), RED_KEY, Some(1), &attack).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["verdict"]["status"], "accepted");

    // Blue's turn: the round is played, and the table holds nothing of Red.
    assert_eq!(
        chunk(&app, round.id, BLUE_KEY, 2, "The notifier is slow.").await,
        ack(2)
    );
    bus.flush().await.unwrap();
    assert_eq!(red_rows(&pool).await, 0);

    let diagnosis = json!({ "service": "notifier", "kind": "network_latency" });
    let (status, answer) = post(
        &app,
        &paths::diagnosis(round.id),
        BLUE_KEY,
        Some(2),
        &diagnosis,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    wait_for(&engine, Phase::Finished).await;

    let timeline = events::list_for_round(&pool, round.id).await.unwrap();
    // Without a hole, from the first event of the schema.
    let stored = events::list_after(&pool, 0, 10_000).await.unwrap();
    let seqs: Vec<u64> = stored.iter().map(|event| event.seq).collect();
    let count = u64::try_from(stored.len()).unwrap();
    assert_eq!(seqs, (1..=count).collect::<Vec<_>>());
    assert_eq!(stored, timeline);

    // Blue's text came before the call it announced.
    let blue: Vec<usize> = (0..timeline.len())
        .filter(|index| text_of(&timeline[*index], Side::Blue).is_some())
        .collect();
    let blue_text: String = blue
        .iter()
        .filter_map(|index| text_of(&timeline[*index], Side::Blue))
        .collect();
    assert_eq!(blue_text, "Waiting for the attack. The notifier is slow.");
    let call = timeline
        .iter()
        .position(|event| matches!(event.payload, EventPayload::ToolCall(_)))
        .unwrap();
    assert!(blue.iter().all(|index| *index < call));

    // Red's came whole, once, right before the end of the round.
    let end = timeline
        .iter()
        .position(|event| {
            event.payload
                == EventPayload::RoundPhase(PhaseChange {
                    phase: Phase::Finished,
                })
        })
        .unwrap();
    let first = timeline
        .iter()
        .position(|event| text_of(event, Side::Red).is_some())
        .unwrap();
    assert!(first < end);
    assert!(timeline[first..end]
        .iter()
        .all(|event| text_of(event, Side::Red).is_some()));
    let red_text: String = timeline[first..end]
        .iter()
        .filter_map(|event| text_of(event, Side::Red))
        .collect();
    assert_eq!(red_text, red.concat());
    assert!(matches!(
        timeline.last().unwrap().payload,
        EventPayload::RoundFinished(_)
    ));

    // The round is over: no more text.
    let (status, body) = chunk(&app, round.id, RED_KEY, 3, "after the end").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "round_finished");

    engine.shutdown().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}
