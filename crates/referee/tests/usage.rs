//! The usage of the agents' model calls on a real PostgreSQL: one row per
//! call and side, the totals of a round, and migration `0004` on a table that
//! holds rows.
//!
//! Every test works in a schema of its own (see `support`). Without
//! `DATABASE_URL` they are skipped with a message, except in CI where that
//! is a failure.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use common::agent_api::IdempotencyKey;
use common::read_api::UsageBySide;
use common::{LlmUsage, Phase, Round, RoundId, Score, Side, Timestamp, TournamentId};
use referee::db::{self, llm_calls, rounds, tournaments, DbError};
use serde_json::json;
use sqlx::types::Uuid;
use sqlx::PgPool;
use support::TestDb;

const TOURNAMENT: TournamentId =
    TournamentId(Uuid::from_u128(0x0193_a0c2_7d1e_7b3a_9c4f_0000_0000_0000));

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
async fn rows_stored_before_migration_0004_get_a_key_of_their_own() {
    let Some(test_db) = TestDb::create().await else {
        return;
    };
    let pool = test_db.pool().await;
    db::MIGRATOR.run_to(3, &pool).await.unwrap();
    seed_rounds(&pool, 1).await;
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
