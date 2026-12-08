//! The usage of the agents' model calls on a real PostgreSQL: one row per
//! call and side, stored with the answer to its key or not at all, the totals
//! of a round, migration `0004` on a table that holds rows, and M3-14's
//! acceptance test through `POST /agents/usage`, from the HTTP request to the
//! `llm.usage` events.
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
use axum::http::{Request, StatusCode};
use axum::Router;
use common::agent_api::{paths, IdempotencyKey};
use common::read_api::{BluePlayer, RedPlayer, TournamentConfig, UsageBySide};
use common::{EventPayload, LlmUsage, Phase, Round, RoundId, Score, Side, Timestamp, TournamentId};
use referee::bus::{EventBus, PgEventStore, Settings as BusSettings};
use referee::cluster::FakeCluster;
use referee::db::idempotency_keys::StoredAnswer;
use referee::db::{self, events, idempotency_keys, llm_calls, rounds, tournaments, DbError};
use referee::engine::store::{KeyedAnswer, RecordedUsage};
use referee::engine::{Engine, GameStore, PgGameStore, Settings};
use referee::{AppState, Config};
use serde_json::{json, Value};
use sqlx::types::Uuid;
use sqlx::PgPool;
use support::TestDb;
use tokio::time::timeout;
use tower::ServiceExt;

const DEADLINE: Duration = Duration::from_secs(30);

const TOURNAMENT: TournamentId =
    TournamentId(Uuid::from_u128(0x0193_a0c2_7d1e_7b3a_9c4f_0000_0000_0000));

/// The side keys the referee is given.
const RED_KEY: &str = "red-0123456789abcdef0123456789abcdef0123456789";
const BLUE_KEY: &str = "blue-0123456789abcdef0123456789abcdef012345678";

fn round_id(n: u32) -> RoundId {
    RoundId(Uuid::from_u128(
        0x0193_a0c2_7d1e_7b3a_9c4f_0001_0000_0000 + u128::from(n),
    ))
}

/// The `n`th idempotency key of a test.
fn key(n: u128) -> IdempotencyKey {
    IdempotencyKey(Uuid::from_u128(
        0x0193_a0c2_7d1e_7b3a_9c4f_0003_0000_0000 + n,
    ))
}

fn at(rfc_3339: &str) -> Timestamp {
    rfc_3339.parse().unwrap()
}

/// A call of `side` in `round`; `n` makes its counts unique.
fn call(round: RoundId, side: Side, n: u64) -> LlmUsage {
    LlmUsage {
        round_id: round,
        side,
        model: match side {
            Side::Red => "claude-sonnet-5-5",
            Side::Blue => "claude-opus-5-5",
        }
        .to_owned(),
        input_tokens: 3_000 + n,
        output_tokens: 200 + n,
        cache_creation_input_tokens: if n == 1 { 1_200 } else { 0 },
        cache_read_input_tokens: if n == 1 { 0 } else { 1_200 },
        duration_ms: 2_000 + n,
        cost_micro_usd: 17_000 + n,
    }
}

/// A call that ended before the model said anything: the agents report it
/// with zero tokens and a zero cost (M4-05).
fn cancelled(round: RoundId, side: Side) -> LlmUsage {
    LlmUsage {
        input_tokens: 0,
        output_tokens: 0,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: 0,
        duration_ms: 30_000,
        cost_micro_usd: 0,
        ..call(round, side, 0)
    }
}

/// Stores the test tournament and its rounds 1 to `count`, all open.
async fn seed_rounds(pool: &PgPool, count: u32) {
    tournaments::insert(pool, TOURNAMENT, &json!({ "rounds": count }))
        .await
        .unwrap();
    for number in 1..=count {
        rounds::insert(
            pool,
            &Round {
                id: round_id(number),
                tournament_id: TOURNAMENT,
                number,
                phase: Phase::Open,
                score: Score::default(),
                winner: None,
                opened_at: at("2026-12-07T14:45:00Z"),
                finished_at: None,
            },
        )
        .await
        .unwrap();
    }
}

/// The name of the constraint the query violated.
fn violated<T: std::fmt::Debug>(result: Result<T, DbError>) -> String {
    let error = result.expect_err("the query must violate a constraint");
    error
        .constraint()
        .unwrap_or_else(|| panic!("not a constraint violation: {error:?}"))
        .to_owned()
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

// --- One row per call ----------------------------------------------------------

#[tokio::test]
async fn a_call_is_stored_once_per_key_and_side_with_its_key_and_when_it_came() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let received = at("2026-12-07T14:47:31.250123Z");
    let blue = call(round_id(1), Side::Blue, 1);
    let red = call(round_id(1), Side::Red, 1);

    llm_calls::insert(&pool, key(1), &blue, received)
        .await
        .unwrap();
    // The same key again from the same side, whatever the record: refused.
    let again = llm_calls::insert(&pool, key(1), &call(round_id(1), Side::Blue, 2), received).await;
    assert_eq!(violated(again), "llm_calls_side_idempotency_key_key");
    // The same key from the other side is another call.
    llm_calls::insert(&pool, key(1), &red, received)
        .await
        .unwrap();

    assert_eq!(
        llm_calls::list_for_round(&pool, round_id(1)).await.unwrap(),
        [blue, red]
    );
    let stored: Vec<(String, Uuid, Timestamp)> =
        sqlx::query_as("SELECT side, idempotency_key, created_at FROM llm_calls ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        stored,
        [
            ("blue".to_owned(), key(1).0, received),
            ("red".to_owned(), key(1).0, received),
        ]
    );
    // A row without a key cannot be written.
    let keyless = sqlx::query(
        "INSERT INTO llm_calls \
             (round_id, side, model, input_tokens, output_tokens, \
              cache_creation_input_tokens, cache_read_input_tokens, duration_ms, \
              cost_micro_usd) \
         VALUES ($1, 'blue', 'm', 1, 1, 0, 0, 1, 1)",
    )
    .bind(round_id(1).0)
    .execute(&pool)
    .await
    .unwrap_err();
    let not_null = keyless.as_database_error().unwrap().code();
    assert_eq!(not_null.as_deref(), Some("23502"), "{keyless:?}");

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_usage_report_is_stored_with_the_answer_to_its_key_or_not_at_all() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let store = PgGameStore::new(pool.clone());
    let usage = call(round_id(1), Side::Blue, 1);
    let recorded = RecordedUsage {
        usage: usage.clone(),
        received_at: at("2026-12-07T14:47:31Z"),
        answer: KeyedAnswer {
            side: Side::Blue,
            key: key(1),
            round: round_id(1),
            answer: StoredAnswer {
                request: format!(
                    "POST /agents/usage {}",
                    serde_json::to_string(&usage).unwrap()
                ),
                status: 204,
                body: None,
            },
        },
    };

    store.record_usage(&recorded).await.unwrap();

    assert_eq!(
        idempotency_keys::find(&pool, Side::Blue, key(1))
            .await
            .unwrap(),
        Some(recorded.answer.answer.clone())
    );
    assert_eq!(
        llm_calls::list_for_round(&pool, round_id(1)).await.unwrap(),
        [usage]
    );

    // The key again: nothing more is stored.
    let again = RecordedUsage {
        usage: call(round_id(1), Side::Blue, 2),
        ..recorded.clone()
    };
    assert!(store.record_usage(&again).await.is_err());
    assert_eq!(count(&pool, "SELECT count(*) FROM llm_calls").await, 1);

    // A record that cannot be stored leaves no answer behind: the answer is
    // written first, in the same transaction.
    let too_large = RecordedUsage {
        usage: LlmUsage {
            cost_micro_usd: u64::MAX,
            ..call(round_id(1), Side::Blue, 3)
        },
        answer: KeyedAnswer {
            key: key(2),
            ..recorded.answer.clone()
        },
        ..recorded.clone()
    };
    assert!(store.record_usage(&too_large).await.is_err());
    assert_eq!(
        idempotency_keys::find(&pool, Side::Blue, key(2))
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM idempotency_keys").await,
        1
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM llm_calls").await, 1);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn rows_stored_before_migration_0004_get_a_key_of_their_own() {
    let Some(test_db) = TestDb::create().await else {
        return;
    };
    let pool = test_db.pool().await;
    db::MIGRATOR.run_to(3, &pool).await.unwrap();
    // The columns of version 2, whatever later migrations add.
    sqlx::query("INSERT INTO tournaments (id, config) VALUES ($1, '{}')")
        .bind(TOURNAMENT.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO rounds \
             (id, tournament_id, number, phase, red_score, blue_score, opened_at, phase_since) \
         VALUES ($1, $2, 1, 'open', 0, 0, now(), now())",
    )
    .bind(round_id(1).0)
    .bind(TOURNAMENT.0)
    .execute(&pool)
    .await
    .unwrap();
    for _ in 0..2 {
        sqlx::query(
            "INSERT INTO llm_calls \
                 (round_id, side, model, input_tokens, output_tokens, \
                  cache_creation_input_tokens, cache_read_input_tokens, duration_ms, \
                  cost_micro_usd) \
             VALUES ($1, 'blue', 'claude-opus-5-5', 1, 1, 0, 0, 1, 1)",
        )
        .bind(round_id(1).0)
        .execute(&pool)
        .await
        .unwrap();
    }

    db::migrate(&pool).await.unwrap();

    let keys: Vec<Uuid> = sqlx::query_scalar("SELECT idempotency_key FROM llm_calls ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(keys.len(), 2);
    assert_ne!(keys[0], keys[1]);
    assert_eq!(
        llm_calls::list_for_round(&pool, round_id(1))
            .await
            .unwrap()
            .len(),
        2
    );

    pool.close().await;
    test_db.drop().await;
}

// --- Totals ----------------------------------------------------------------------

#[tokio::test]
async fn the_totals_of_a_round_are_the_sums_of_its_calls_per_side() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 3).await;
    let received = at("2026-12-07T14:47:31Z");
    let calls = [
        call(round_id(1), Side::Blue, 1),
        call(round_id(1), Side::Blue, 2),
        cancelled(round_id(1), Side::Blue),
        call(round_id(1), Side::Red, 1),
    ];
    for (n, usage) in (1..).zip(&calls) {
        llm_calls::insert(&pool, key(n), usage, received)
            .await
            .unwrap();
    }
    // A call of another round counts in its own round only.
    llm_calls::insert(&pool, key(10), &call(round_id(2), Side::Blue, 9), received)
        .await
        .unwrap();

    let totals = llm_calls::totals_for_round(&pool, round_id(1))
        .await
        .unwrap();

    assert_eq!(totals, UsageBySide::from_calls(&calls));
    assert_eq!((totals.blue.calls, totals.red.calls), (3, 1));
    assert_eq!(totals.total.cost_micro_usd, 17_001 + 17_002 + 17_001);
    assert_eq!(
        llm_calls::totals_for_round(&pool, round_id(3))
            .await
            .unwrap(),
        UsageBySide::default()
    );

    // Sums past the largest `bigint` are given as the largest `bigint`.
    let largest = u64::try_from(i64::MAX).unwrap();
    let huge = LlmUsage {
        input_tokens: largest,
        output_tokens: largest,
        cache_creation_input_tokens: largest,
        cache_read_input_tokens: largest,
        duration_ms: largest,
        cost_micro_usd: largest,
        ..call(round_id(2), Side::Blue, 0)
    };
    llm_calls::insert(&pool, key(11), &huge, received)
        .await
        .unwrap();
    let saturated = llm_calls::totals_for_round(&pool, round_id(2))
        .await
        .unwrap()
        .blue;
    assert_eq!(saturated.calls, 2);
    assert_eq!(saturated.input_tokens, largest);
    assert_eq!(saturated.cost_micro_usd, largest);
    assert_eq!(saturated.total_tokens, u64::MAX);

    pool.close().await;
    test_db.drop().await;
}

// --- M3-14 end to end ---------------------------------------------------------------

/// A healthy target with its load generator.
fn cluster() -> Arc<FakeCluster> {
    let cluster = FakeCluster::healthy();
    let mut k6 = FakeCluster::running_pod(common::Service::Gateway, "k6-6d8f9c7b5-x2x7q");
    k6.containers[0].name = "k6".to_owned();
    cluster.put_pod(None, k6);
    Arc::new(cluster)
}

/// The numbers of the game, shrunk so that a round takes seconds.
fn quick() -> Settings {
    Settings {
        slo_poll_interval: Duration::from_millis(50),
        calm_period: Duration::from_millis(100),
        recovery_period: Duration::from_millis(100),
        green_period: Duration::from_millis(200),
        retry_delay: Duration::from_millis(50),
        ..Settings::default()
    }
}

/// The referee the way `main` assembles it, on the schema of the test: the
/// engine and the bus on PostgreSQL, and the agent API with the two keys.
async fn referee(test_db: &TestDb, pool: &PgPool) -> (Engine, EventBus, Router) {
    let bus = EventBus::start(
        Arc::new(PgEventStore::new(pool.clone())),
        BusSettings::default(),
    );
    let mut deps = support::engine_deps(Arc::new(PgGameStore::new(pool.clone())), bus.clone());
    deps.cluster = cluster();
    deps.settings = quick();
    let engine = Engine::start(deps).await.unwrap();
    let config = Config::from_lookup(|name| match name {
        "DATABASE_URL" => Ok(test_db.url().to_owned()),
        "RED_AGENT_KEY" => Ok(RED_KEY.to_owned()),
        "BLUE_AGENT_KEY" => Ok(BLUE_KEY.to_owned()),
        _ => Err(VarError::NotPresent),
    })
    .unwrap();
    let app = referee::agents_app(AppState::new(
        config,
        pool.clone(),
        bus.clone(),
        engine.clone(),
    ));
    (engine, bus, app)
}

/// Reports `usage` with the key of its side and the idempotency key `key`.
async fn report(app: &Router, key: IdempotencyKey, usage: &LlmUsage) -> (StatusCode, Value) {
    let side_key = match usage.side {
        Side::Red => RED_KEY,
        Side::Blue => BLUE_KEY,
    };
    let request = Request::post(paths::USAGE)
        .header("authorization", format!("Bearer {side_key}"))
        .header("idempotency-key", key.to_string())
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(usage).unwrap()))
        .unwrap();
    let response = timeout(DEADLINE, app.clone().oneshot(request))
        .await
        .expect("the referee did not answer")
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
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

#[tokio::test]
async fn the_usage_totals_of_a_round_match_the_sum_of_its_calls() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let (engine, bus, app) = referee(&test_db, &pool).await;
    let config = TournamentConfig {
        rounds: 1,
        max_round_duration_ms: 20_000,
        ..TournamentConfig::new(RedPlayer::Random { seed: Some(3) }, BluePlayer::Runbook)
    };
    engine.create_tournament(config).await.unwrap();
    // Red's turn: Red never attacks, and the round times out after 2 s.
    let round = wait_for(&engine, Phase::Attack).await;

    let reports = [
        (key(1), call(round.id, Side::Blue, 1)),
        (key(2), call(round.id, Side::Blue, 2)),
        (key(3), cancelled(round.id, Side::Blue)),
        (key(4), call(round.id, Side::Red, 1)),
        // Keys are scoped by side: Blue's first key, from Red, is another
        // call.
        (key(1), call(round.id, Side::Red, 2)),
    ];
    for (key, usage) in &reports {
        let (status, body) = report(&app, *key, usage).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }
    // The answers to the second call and to the cancelled one were lost: the
    // agent sends them again with their keys, and gets the same answer.
    for (key, usage) in [&reports[1], &reports[2], &reports[1]] {
        assert_eq!(
            report(&app, *key, usage).await,
            (StatusCode::NO_CONTENT, Value::Null)
        );
    }
    // A key sent again with another record is refused and stores nothing.
    let (status, body) = report(&app, key(2), &call(round.id, Side::Blue, 9)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["code"], "idempotency_key_reused");
    // A round the referee does not know stores nothing either.
    let (status, body) = report(&app, key(5), &call(round_id(99), Side::Blue, 1)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "round_not_found");
    // A call that was running when the round ended is reported after its
    // end, and counted in it.
    let finished = wait_for(&engine, Phase::Finished).await;
    assert_eq!(finished.id, round.id);
    let late = (key(6), cancelled(round.id, Side::Red));
    assert_eq!(
        report(&app, late.0, &late.1).await.0,
        StatusCode::NO_CONTENT
    );

    let distinct: Vec<LlmUsage> = reports
        .iter()
        .chain([&late])
        .map(|(_, usage)| usage.clone())
        .collect();
    // The totals of the round are the sum of its distinct calls.
    assert_eq!(
        llm_calls::totals_for_round(&pool, round.id).await.unwrap(),
        UsageBySide::from_calls(&distinct)
    );
    assert_eq!(
        llm_calls::list_for_round(&pool, round.id).await.unwrap(),
        distinct
    );
    // One `llm.usage` event per call, in the order the referee received
    // them, the late one after the end of the round.
    let timeline = events::list_for_round(&pool, round.id).await.unwrap();
    let published: Vec<LlmUsage> = timeline
        .iter()
        .filter_map(|event| match &event.payload {
            EventPayload::LlmUsage(usage) => Some(usage.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(published, distinct);
    let finished_seq = timeline
        .iter()
        .find(|event| event.payload.name() == "round.finished")
        .map(|event| event.seq)
        .unwrap();
    let last_usage_seq = timeline
        .iter()
        .filter(|event| event.payload.name() == "llm.usage")
        .map(|event| event.seq)
        .max()
        .unwrap();
    assert!(last_usage_seq > finished_seq);
    // Each call is stored with the answer to its key: `204`, no body.
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM idempotency_keys \
             WHERE status = 204 AND body IS NULL AND request LIKE 'POST /agents/usage %'"
        )
        .await,
        i64::try_from(distinct.len()).unwrap()
    );

    engine.shutdown().await;
    bus.shutdown().await;
    pool.close().await;
    test_db.drop().await;
}
