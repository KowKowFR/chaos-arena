//! The schema and the typed queries of `referee::db`, against a real
//! PostgreSQL.
//!
//! Every test works in a schema of its own (see `support`), so the tests do
//! not depend on their order, on each other or on what else uses the server.
//! Without `DATABASE_URL` they are skipped with a message, except in CI where
//! that is a failure.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::BTreeMap;
use std::time::Duration;

use common::agent_api::{IdempotencyKey, PastAttack};
use common::read_api::{BluePlayer, RedPlayer, Tournament, TournamentConfig};
use common::{
    AgentText, Attack, Diagnosis, DiagnosisOutcome, Event, EventPayload, Fault, FaultKind,
    GradedDiagnosis, LlmUsage, Phase, PhaseChange, RefusalReason, Round, RoundId, Score,
    ScoreUpdate, Service, Side, SloSample, Timestamp, ToolCall, ToolCallId, ToolKind, ToolName,
    ToolResult, ToolVerdict, TournamentId,
};
use referee::config::DatabaseUrl;
use referee::db::idempotency_keys::StoredAnswer;
use referee::db::rounds::{ScoringFacts, StoredRound};
use referee::db::tool_calls::Used;
use referee::db::{
    self, attacks, diagnoses, events, idempotency_keys, injections, llm_calls, rounds, tool_calls,
    tournaments, DbError,
};
use referee::engine::store::{CompletedCall, KeyedAnswer, RecordedCall};
use referee::engine::{GameStore, PgGameStore, StoreError};
use referee::scoring::{ScoringRules, SloThresholds};
use serde_json::{json, Value};
use sqlx::types::Uuid;
use sqlx::PgPool;
use support::TestDb;
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use url::Url;

const DEADLINE: Duration = Duration::from_secs(20);

const TOURNAMENT: TournamentId =
    TournamentId(Uuid::from_u128(0x0193_a0c2_7d1e_7b3a_9c4f_0000_0000_0000));

fn round_id(n: u32) -> RoundId {
    RoundId(Uuid::from_u128(
        0x0193_a0c2_7d1e_7b3a_9c4f_0001_0000_0000 + u128::from(n),
    ))
}

fn call_id(n: u32) -> ToolCallId {
    ToolCallId(Uuid::from_u128(
        0x0193_a0c2_7d1e_7b3a_9c4f_0002_0000_0000 + u128::from(n),
    ))
}

fn at(rfc_3339: &str) -> Timestamp {
    rfc_3339.parse().unwrap()
}

/// Round `number` of the test tournament, in the given phase.
fn round(number: u32, phase: Phase) -> Round {
    let finished = phase == Phase::Finished;
    Round {
        id: round_id(number),
        tournament_id: TOURNAMENT,
        number,
        phase,
        score: Score { red: 15, blue: -10 },
        winner: finished.then_some(Side::Red),
        opened_at: at("2026-12-07T14:45:00.250Z"),
        finished_at: finished.then(|| at("2026-12-07T14:55:00.123456Z")),
    }
}

async fn seed_tournament(pool: &PgPool) {
    tournaments::insert(pool, TOURNAMENT, &json!({ "rounds": 3 }))
        .await
        .unwrap();
}

/// Stores the test tournament and its rounds 1 to `count`, all in progress.
async fn seed_rounds(pool: &PgPool, count: u32) {
    seed_tournament(pool).await;
    for number in 1..=count {
        rounds::insert(pool, &round(number, Phase::InProgress))
            .await
            .unwrap();
    }
}

fn attack(kind: FaultKind, target: Service) -> Attack {
    Attack {
        kind,
        target,
        intensity: Some(600),
        justification: "Blue missed two network faults out of six.".to_owned(),
        second: None,
    }
}

fn args(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().cloned().unwrap()
}

fn allowed_call(n: u32, tool: ToolName) -> ToolCall {
    ToolCall {
        id: call_id(n),
        side: Side::Blue,
        tool,
        args: args(json!({ "service": "tasks", "lines": 50 })),
        verdict: ToolVerdict::Allowed,
    }
}

fn refused_call(n: u32, reason: RefusalReason) -> ToolCall {
    ToolCall {
        id: call_id(n),
        side: Side::Blue,
        tool: ToolName::Scale,
        args: args(json!({ "service": "tasks", "replicas": 40 })),
        verdict: ToolVerdict::Refused {
            reason,
            message: "replicas must be between 1 and 5".to_owned(),
        },
    }
}

fn graded(attempt: u8, outcome: DiagnosisOutcome) -> GradedDiagnosis {
    GradedDiagnosis {
        diagnosis: Diagnosis {
            service: Service::Tasks,
            kind: FaultKind::PacketLoss,
        },
        outcome,
        attempt,
        attempts_left: 3 - attempt,
    }
}

/// Stores an allowed `declare` call in round 1 and its graded diagnosis.
async fn declare(pool: &PgPool, call: u32, diagnosis: GradedDiagnosis) -> Result<bool, DbError> {
    tool_calls::insert(pool, round_id(1), &allowed_call(call, ToolName::Declare))
        .await
        .unwrap();
    tool_calls::record_result(
        pool,
        &ToolResult {
            call_id: call_id(call),
            output: "graded".to_owned(),
            is_error: false,
            diagnosis: Some(diagnosis),
        },
    )
    .await
}

/// The `n`th idempotency key of a usage report.
fn usage_key(n: u128) -> IdempotencyKey {
    IdempotencyKey(Uuid::from_u128(
        0x0193_a0c2_7d1e_7b3a_9c4f_0003_0000_0000 + n,
    ))
}

fn usage(round: u32, side: Side, cost_micro_usd: u64) -> LlmUsage {
    LlmUsage {
        round_id: round_id(round),
        side,
        model: "claude-opus-5-5".to_owned(),
        input_tokens: 3120,
        output_tokens: 240,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: 1800,
        duration_ms: 2150,
        cost_micro_usd,
    }
}

fn text(text: &str) -> EventPayload {
    EventPayload::AgentText(AgentText {
        side: Side::Blue,
        text: text.to_owned(),
    })
}

/// The name of the constraint the query violated.
///
/// # Panics
///
/// Panics when the query succeeded or failed for another reason.
fn violated<T: std::fmt::Debug>(result: Result<T, DbError>) -> String {
    let error = result.expect_err("the query must violate a constraint");
    error
        .constraint()
        .unwrap_or_else(|| panic!("not a constraint violation: {error:?}"))
        .to_owned()
}

/// Runs a statement that takes the id of round 1 as `$1` and returns the name
/// of the constraint it violates.
async fn violated_by(pool: &PgPool, sql: &'static str) -> String {
    let result = sqlx::query(sql).bind(round_id(1).0).execute(pool).await;
    violated(result.map_err(DbError::from))
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

// --- Migrations and connection -------------------------------------------

#[tokio::test]
async fn migrations_create_every_table_and_can_run_again() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };

    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema = current_schema() ORDER BY table_name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        tables,
        [
            "_sqlx_migrations",
            "attacks",
            "diagnoses",
            "event_seq",
            "events",
            "idempotency_keys",
            "injections",
            "llm_calls",
            "rounds",
            "tool_calls",
            "tournaments",
        ]
    );

    // What the referee does at every start after the first one.
    db::migrate(&pool).await.unwrap();
    let applied = count(&pool, "SELECT count(*) FROM _sqlx_migrations WHERE success").await;
    assert_eq!(applied, i64::try_from(db::MIGRATOR.iter().count()).unwrap());

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn migrations_leave_the_schemas_of_other_tests_alone() {
    let Some((first_db, first)) = TestDb::migrated().await else {
        return;
    };
    let Some((second_db, second)) = TestDb::migrated().await else {
        return;
    };

    seed_rounds(&first, 1).await;

    assert_eq!(count(&first, "SELECT count(*) FROM rounds").await, 1);
    assert_eq!(count(&second, "SELECT count(*) FROM rounds").await, 0);

    first.close().await;
    second.close().await;
    first_db.drop().await;
    second_db.drop().await;
}

#[tokio::test]
async fn connections_use_the_utc_time_zone() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };

    let time_zone: String = sqlx::query_scalar("SELECT current_setting('TimeZone')")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(time_zone, "UTC");

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn connect_waits_for_a_database_that_refuses_the_first_connections() {
    let Some(test_db) = TestDb::create().await else {
        return;
    };
    let server = Url::parse(test_db.url()).unwrap();
    let upstream = format!(
        "{}:{}",
        server.host_str().unwrap(),
        server.port().unwrap_or(5432)
    );
    // A port that was free a moment ago: connections to it are refused until
    // it is opened, half a second later, as a new pod's traffic is refused
    // while its network policies are programmed.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let mut delayed = server.clone();
    delayed.set_host(Some("127.0.0.1")).unwrap();
    delayed.set_port(Some(port)).unwrap();
    let proxy = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        loop {
            let (mut client, _) = listener.accept().await.unwrap();
            let upstream = upstream.clone();
            tokio::spawn(async move {
                let mut server = TcpStream::connect(upstream).await.unwrap();
                let _ = copy_bidirectional(&mut client, &mut server).await;
            });
        }
    });

    let url: DatabaseUrl = delayed.as_str().parse().unwrap();
    let pool = db::connect(&url).await.unwrap();
    let one: i32 = sqlx::query_scalar("SELECT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(one, 1);

    pool.close().await;
    proxy.abort();
    test_db.drop().await;
}

// --- tournaments ----------------------------------------------------------

#[tokio::test]
async fn a_tournament_configuration_round_trips_whatever_its_shape() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let other = TournamentId(Uuid::from_u128(7));
    let config = json!({
        "name": "Red AI vs Blue runbook",
        "rounds": 24,
        "red": { "model": "claude-opus-5-5", "temperature": 0.7 },
        "blue": { "runbook": true, "tools": ["pods", "logs"] },
        "seed": null
    });

    tournaments::insert(&pool, TOURNAMENT, &config)
        .await
        .unwrap();
    tournaments::insert(&pool, other, &json!("not even an object"))
        .await
        .unwrap();

    assert_eq!(
        tournaments::find_config(&pool, TOURNAMENT).await.unwrap(),
        Some(config)
    );
    assert_eq!(
        tournaments::find_config(&pool, other).await.unwrap(),
        Some(json!("not even an object"))
    );
    assert_eq!(
        tournaments::find_config(&pool, TournamentId(Uuid::from_u128(8)))
            .await
            .unwrap(),
        None
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_tournament_is_running_until_it_ends_and_only_an_ended_one_has_a_stop_reason() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_tournament(&pool).await;

    let running = count(
        &pool,
        "SELECT count(*) FROM tournaments WHERE ended_at IS NULL AND created_at <= now()",
    )
    .await;
    assert_eq!(running, 1);

    let constraint = violated_by(
        &pool,
        "UPDATE tournaments SET stop_reason = 'SLOs never came back to green' \
         WHERE $1::uuid IS NOT NULL",
    )
    .await;
    assert_eq!(constraint, "tournaments_stop_reason_check");

    sqlx::query("UPDATE tournaments SET ended_at = now(), stop_reason = 'no green SLOs'")
        .execute(&pool)
        .await
        .unwrap();

    pool.close().await;
    test_db.drop().await;
}

// --- rounds ---------------------------------------------------------------

#[tokio::test]
async fn rounds_round_trip() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_tournament(&pool).await;
    let open = Round {
        number: u32::MAX,
        score: Score {
            red: i32::MAX,
            blue: i32::MIN,
        },
        ..round(1, Phase::Open)
    };
    let finished = round(2, Phase::Finished);

    rounds::insert(&pool, &open).await.unwrap();
    rounds::insert(&pool, &finished).await.unwrap();

    assert_eq!(rounds::find(&pool, open.id).await.unwrap(), Some(open));
    assert_eq!(
        rounds::find(&pool, finished.id).await.unwrap(),
        Some(finished)
    );
    assert_eq!(rounds::find(&pool, round_id(99)).await.unwrap(), None);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn every_phase_and_every_winner_is_accepted() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_tournament(&pool).await;

    for (number, phase) in (1..).zip(Phase::ALL) {
        let stored = round(number, phase);
        rounds::insert(&pool, &stored).await.unwrap();
        assert_eq!(rounds::find(&pool, stored.id).await.unwrap(), Some(stored));
    }
    for (number, side) in (10..).zip(Side::ALL) {
        let stored = Round {
            winner: Some(side),
            ..round(number, Phase::Finished)
        };
        rounds::insert(&pool, &stored).await.unwrap();
        assert_eq!(rounds::find(&pool, stored.id).await.unwrap(), Some(stored));
    }
    // A finished round without a winner: a draw is not ruled out.
    let draw = Round {
        winner: None,
        ..round(20, Phase::Finished)
    };
    rounds::insert(&pool, &draw).await.unwrap();

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn rounds_reject_invalid_states() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;

    let finished_without_end = Round {
        finished_at: None,
        ..round(2, Phase::Finished)
    };
    let running_with_end = Round {
        finished_at: Some(at("2026-12-07T14:55:00Z")),
        ..round(2, Phase::Recovering)
    };
    let running_with_winner = Round {
        winner: Some(Side::Blue),
        ..round(2, Phase::InProgress)
    };
    let number_zero = Round {
        id: round_id(2),
        ..round(0, Phase::Open)
    };
    let same_number = Round {
        id: round_id(2),
        ..round(1, Phase::Open)
    };
    let unknown_tournament = Round {
        tournament_id: TournamentId(Uuid::from_u128(9)),
        ..round(2, Phase::Open)
    };

    for (invalid, constraint) in [
        (finished_without_end, "rounds_finished_at_check"),
        (running_with_end, "rounds_finished_at_check"),
        (running_with_winner, "rounds_winner_finished_check"),
        (number_zero, "rounds_number_check"),
        (same_number, "rounds_tournament_number_key"),
        (round(1, Phase::Open), "rounds_pkey"),
        (unknown_tournament, "rounds_tournament_id_fkey"),
    ] {
        assert_eq!(
            violated(rounds::insert(&pool, &invalid).await),
            constraint,
            "{invalid:?}"
        );
    }

    assert_eq!(
        violated_by(&pool, "UPDATE rounds SET phase = 'paused' WHERE id = $1").await,
        "rounds_phase_check"
    );
    assert_eq!(
        violated_by(
            &pool,
            "UPDATE rounds SET phase = 'finished', finished_at = now(), winner = 'green' \
             WHERE id = $1"
        )
        .await,
        "rounds_winner_check"
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM rounds").await, 1);

    pool.close().await;
    test_db.drop().await;
}

// --- attacks --------------------------------------------------------------

#[tokio::test]
async fn attacks_round_trip() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 3).await;
    let with_intensity = attack(FaultKind::NetworkLatency, Service::Notifier);
    let without_intensity = Attack {
        intensity: None,
        justification: "No replica, no service.".to_owned(),
        ..attack(FaultKind::ScaleToZero, Service::Tasks)
    };

    attacks::insert(&pool, round_id(1), &with_intensity)
        .await
        .unwrap();
    attacks::insert(&pool, round_id(2), &without_intensity)
        .await
        .unwrap();

    assert_eq!(
        attacks::find(&pool, round_id(1)).await.unwrap(),
        Some(with_intensity)
    );
    assert_eq!(
        attacks::find(&pool, round_id(2)).await.unwrap(),
        Some(without_intensity)
    );
    assert_eq!(attacks::find(&pool, round_id(3)).await.unwrap(), None);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn every_fault_kind_and_every_service_is_accepted_as_an_attack() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 8).await;

    for (number, kind) in (1..).zip(FaultKind::ALL) {
        let target = Service::ALL[number as usize % Service::ALL.len()];
        let stored = Attack {
            intensity: Some(u32::MAX),
            ..attack(kind, target)
        };
        attacks::insert(&pool, round_id(number), &stored)
            .await
            .unwrap();
        assert_eq!(
            attacks::find(&pool, round_id(number)).await.unwrap(),
            Some(stored)
        );
    }
    let targets = count(&pool, "SELECT count(DISTINCT target) FROM attacks").await;
    assert_eq!(targets, 3);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_round_has_one_attack() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let first = attack(FaultKind::PodKill, Service::Gateway);
    attacks::insert(&pool, round_id(1), &first).await.unwrap();

    let second = attacks::insert(
        &pool,
        round_id(1),
        &attack(FaultKind::CpuStress, Service::Tasks),
    )
    .await;

    assert_eq!(violated(second), "attacks_pkey");
    assert_eq!(
        attacks::find(&pool, round_id(1)).await.unwrap(),
        Some(first)
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn attacks_reject_values_outside_the_vocabularies() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;

    for (sql, constraint) in [
        (
            "INSERT INTO attacks (round_id, kind, target, justification) \
             VALUES ($1, 'disk_full', 'tasks', '')",
            "attacks_kind_check",
        ),
        (
            "INSERT INTO attacks (round_id, kind, target, justification) \
             VALUES ($1, 'pod_kill', 'postgres', '')",
            "attacks_target_check",
        ),
        (
            "INSERT INTO attacks (round_id, kind, target, intensity, justification) \
             VALUES ($1, 'pod_kill', 'tasks', 4294967296, '')",
            "attacks_intensity_check",
        ),
        (
            "INSERT INTO attacks (round_id, kind, target, intensity, justification) \
             VALUES ($1, 'pod_kill', 'tasks', -1, '')",
            "attacks_intensity_check",
        ),
    ] {
        assert_eq!(violated_by(&pool, sql).await, constraint, "{sql}");
    }
    let unknown_round = attacks::insert(
        &pool,
        round_id(99),
        &attack(FaultKind::PodKill, Service::Tasks),
    )
    .await;
    assert_eq!(violated(unknown_round), "attacks_round_id_fkey");

    pool.close().await;
    test_db.drop().await;
}

// --- tool_calls -----------------------------------------------------------

#[tokio::test]
async fn tool_calls_round_trip_with_their_verdict() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let allowed = allowed_call(1, ToolName::Logs);
    let refused = refused_call(2, RefusalReason::OutOfBounds);
    let unknown_tool = ToolCall {
        id: call_id(3),
        side: Side::Red,
        tool: ToolName::from("exec"),
        args: serde_json::Map::new(),
        verdict: ToolVerdict::Refused {
            reason: RefusalReason::ToolNotAllowed,
            message: "exec is not a Red tool".to_owned(),
        },
    };
    let nested_args = ToolCall {
        args: args(json!({
            "query": "histogram_quantile(0.95, sum by (le) (rate(x[30s])))",
            "step": 0.5,
            "big": u64::MAX,
            // Floats PostgreSQL prints differently from serde: they must come
            // back as the same `f64`.
            "tiny": 9.860_071_001_441_206e-14,
            "huge": 1e100,
            "largest": f64::MAX,
            "negative": -42,
            "labels": { "service": ["tasks", "notifier"], "empty": null },
            "ok": true
        })),
        ..allowed_call(4, ToolName::Promql)
    };

    for call in [&allowed, &refused, &unknown_tool, &nested_args] {
        tool_calls::insert(&pool, round_id(1), call).await.unwrap();
    }

    for call in [allowed, refused, unknown_tool, nested_args] {
        assert_eq!(tool_calls::find(&pool, call.id).await.unwrap(), Some(call));
    }
    assert_eq!(tool_calls::find(&pool, call_id(99)).await.unwrap(), None);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn every_tool_is_stored_with_its_category_and_every_refusal_reason_is_accepted() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;

    for (n, tool) in (1..).zip(ToolName::KNOWN) {
        let call = allowed_call(n, tool.clone());
        tool_calls::insert(&pool, round_id(1), &call).await.unwrap();

        let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM tool_calls WHERE id = $1")
            .bind(call.id.0)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(kind.as_deref(), tool.kind().map(ToolKind::as_str), "{tool}");
        assert_eq!(tool_calls::find(&pool, call.id).await.unwrap(), Some(call));
    }
    for (n, reason) in (100..).zip(RefusalReason::ALL) {
        let call = refused_call(n, reason);
        tool_calls::insert(&pool, round_id(1), &call).await.unwrap();
        assert_eq!(tool_calls::find(&pool, call.id).await.unwrap(), Some(call));
    }

    // What the budgets of a round count: the allowed actions of one side.
    let actions = count(
        &pool,
        "SELECT count(*) FROM tool_calls \
         WHERE side = 'blue' AND kind = 'action' AND verdict = 'allowed'",
    )
    .await;
    assert_eq!(actions, 4);
    let categories = count(&pool, "SELECT count(DISTINCT kind) FROM tool_calls").await;
    assert_eq!(categories, i64::try_from(ToolKind::ALL.len()).unwrap());

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn tool_calls_reject_inconsistent_verdicts_and_values_outside_the_vocabularies() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;

    for (sql, constraint) in [
        (
            "INSERT INTO tool_calls (id, round_id, side, tool, args, verdict) \
             VALUES (gen_random_uuid(), $1, 'blue', 'scale', '{}', 'refused')",
            "tool_calls_refusal_check",
        ),
        (
            "INSERT INTO tool_calls \
                 (id, round_id, side, tool, args, verdict, refusal_reason) \
             VALUES (gen_random_uuid(), $1, 'blue', 'scale', '{}', 'refused', 'out_of_bounds')",
            "tool_calls_refusal_check",
        ),
        (
            "INSERT INTO tool_calls \
                 (id, round_id, side, tool, args, verdict, refusal_reason, refusal_message) \
             VALUES (gen_random_uuid(), $1, 'blue', 'scale', '{}', 'allowed', \
                     'out_of_bounds', 'too many')",
            "tool_calls_refusal_check",
        ),
        (
            "INSERT INTO tool_calls \
                 (id, round_id, side, tool, args, verdict, refusal_reason, refusal_message) \
             VALUES (gen_random_uuid(), $1, 'blue', 'scale', '{}', 'refused', 'tired', 'no')",
            "tool_calls_refusal_reason_check",
        ),
        (
            "INSERT INTO tool_calls (id, round_id, side, tool, args, verdict) \
             VALUES (gen_random_uuid(), $1, 'blue', 'scale', '{}', 'maybe')",
            "tool_calls_verdict_check",
        ),
        (
            "INSERT INTO tool_calls (id, round_id, side, tool, args, verdict) \
             VALUES (gen_random_uuid(), $1, 'green', 'scale', '{}', 'allowed')",
            "tool_calls_side_check",
        ),
        (
            "INSERT INTO tool_calls (id, round_id, side, tool, kind, args, verdict) \
             VALUES (gen_random_uuid(), $1, 'blue', 'scale', 'magic', '{}', 'allowed')",
            "tool_calls_kind_check",
        ),
        (
            "INSERT INTO tool_calls (id, round_id, side, tool, args, verdict) \
             VALUES (gen_random_uuid(), $1, 'blue', 'scale', '[1, 2]', 'allowed')",
            "tool_calls_args_check",
        ),
        (
            "INSERT INTO tool_calls (id, round_id, side, tool, args, verdict, output) \
             VALUES (gen_random_uuid(), $1, 'blue', 'pods', '{}', 'allowed', 'half a result')",
            "tool_calls_result_check",
        ),
    ] {
        assert_eq!(violated_by(&pool, sql).await, constraint, "{sql}");
    }
    let unknown_round =
        tool_calls::insert(&pool, round_id(99), &allowed_call(1, ToolName::Pods)).await;
    assert_eq!(violated(unknown_round), "tool_calls_round_id_fkey");
    assert_eq!(count(&pool, "SELECT count(*) FROM tool_calls").await, 0);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_tool_result_round_trips_and_a_call_gets_exactly_one() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    tool_calls::insert(&pool, round_id(1), &allowed_call(1, ToolName::Logs))
        .await
        .unwrap();
    tool_calls::insert(&pool, round_id(1), &allowed_call(2, ToolName::Promql))
        .await
        .unwrap();
    let result = ToolResult {
        call_id: call_id(1),
        output: "WARN timeout 2000 ms calling notifier (x14)\n\u{2026}".to_owned(),
        is_error: false,
        diagnosis: None,
    };
    let failure = ToolResult {
        call_id: call_id(2),
        output: "Prometheus is unreachable".to_owned(),
        is_error: true,
        diagnosis: None,
    };

    assert_eq!(
        tool_calls::find_result(&pool, call_id(1)).await.unwrap(),
        None
    );
    assert!(tool_calls::record_result(&pool, &result).await.unwrap());
    assert!(tool_calls::record_result(&pool, &failure).await.unwrap());

    // A second result, and a result for a call that does not exist, are not
    // recorded.
    let second = ToolResult {
        output: "something else".to_owned(),
        ..result.clone()
    };
    let orphan = ToolResult {
        call_id: call_id(99),
        ..result.clone()
    };
    assert!(!tool_calls::record_result(&pool, &second).await.unwrap());
    assert!(!tool_calls::record_result(&pool, &orphan).await.unwrap());

    assert_eq!(
        tool_calls::find_result(&pool, call_id(1)).await.unwrap(),
        Some(result)
    );
    assert_eq!(
        tool_calls::find_result(&pool, call_id(2)).await.unwrap(),
        Some(failure)
    );
    assert_eq!(
        tool_calls::find_result(&pool, call_id(99)).await.unwrap(),
        None
    );
    let completed = count(
        &pool,
        "SELECT count(*) FROM tool_calls WHERE completed_at >= called_at",
    )
    .await;
    assert_eq!(completed, 2);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_refused_call_cannot_get_a_result() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    tool_calls::insert(
        &pool,
        round_id(1),
        &refused_call(1, RefusalReason::ActionLimitReached),
    )
    .await
    .unwrap();

    let recorded = tool_calls::record_result(
        &pool,
        &ToolResult {
            call_id: call_id(1),
            output: "scaled".to_owned(),
            is_error: false,
            diagnosis: None,
        },
    )
    .await;

    assert_eq!(violated(recorded), "tool_calls_result_check");
    assert_eq!(
        tool_calls::find_result(&pool, call_id(1)).await.unwrap(),
        None
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_call_waiting_for_its_result_can_be_refused_once() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    for call in [
        allowed_call(1, ToolName::Logs),
        allowed_call(2, ToolName::Restart),
        allowed_call(3, ToolName::Restart),
    ] {
        tool_calls::insert(&pool, round_id(1), &call).await.unwrap();
    }
    let restarted = ToolResult {
        call_id: call_id(3),
        output: "deployment tasks restarted".to_owned(),
        is_error: false,
        diagnosis: None,
    };
    assert!(tool_calls::record_result(&pool, &restarted).await.unwrap());
    let message = "no pod \"tasks-9\" in arena: `pods` lists the pods";

    assert!(
        tool_calls::refuse(&pool, call_id(1), RefusalReason::InvalidArguments, message)
            .await
            .unwrap()
    );
    assert!(
        tool_calls::refuse(&pool, call_id(2), RefusalReason::OutOfBounds, "too many")
            .await
            .unwrap()
    );

    assert_eq!(
        tool_calls::find(&pool, call_id(1)).await.unwrap(),
        Some(ToolCall {
            verdict: ToolVerdict::Refused {
                reason: RefusalReason::InvalidArguments,
                message: message.to_owned(),
            },
            ..allowed_call(1, ToolName::Logs)
        })
    );
    // A refused call still counts as a call, a refused action not as one.
    assert_eq!(
        tool_calls::used(&pool, round_id(1), Side::Blue)
            .await
            .unwrap(),
        Used {
            calls: 3,
            actions: 1
        }
    );
    // Once, and only while the call waits for its result.
    for id in [1, 3, 99] {
        assert!(
            !tool_calls::refuse(&pool, call_id(id), RefusalReason::OutOfBounds, "again")
                .await
                .unwrap(),
            "{id}"
        );
    }
    assert_eq!(
        tool_calls::find_result(&pool, call_id(3)).await.unwrap(),
        Some(restarted)
    );
    let late = ToolResult {
        call_id: call_id(1),
        output: "late".to_owned(),
        is_error: false,
        diagnosis: None,
    };
    assert_eq!(
        violated(tool_calls::record_result(&pool, &late).await),
        "tool_calls_result_check"
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn arguments_holding_nul_are_stored_once_escaped() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let sent = ToolCall {
        tool: ToolName::from("ex\u{0}ec"),
        args: args(json!({ "service": "tasks", "note\u{0}": ["a\u{0}b", { "deep": "\u{0}" }] })),
        ..allowed_call(1, ToolName::Pods)
    };

    // PostgreSQL refuses U+0000 in `jsonb` and in `text`.
    assert!(tool_calls::insert(&pool, round_id(1), &sent).await.is_err());
    let raw_name = ToolCall {
        args: serde_json::Map::new(),
        ..sent.clone()
    };
    assert!(tool_calls::insert(&pool, round_id(1), &raw_name)
        .await
        .is_err());
    assert_eq!(count(&pool, "SELECT count(*) FROM tool_calls").await, 0);

    // Escaped the way the tools escape their outputs, it is stored and read
    // back as the referee answered it.
    let stored = ToolCall {
        tool: referee::tools::storable_tool(&sent.tool),
        args: referee::tools::storable_args(&sent.args),
        ..sent
    };
    tool_calls::insert(&pool, round_id(1), &stored)
        .await
        .unwrap();
    assert_eq!(
        tool_calls::find(&pool, call_id(1)).await.unwrap(),
        Some(stored.clone())
    );
    assert_eq!(stored.tool.as_str(), "ex\\u{0}ec");
    assert_eq!(
        Value::Object(stored.args),
        json!({ "service": "tasks", "note\\u{0}": ["a\\u{0}b", { "deep": "\\u{0}" }] })
    );

    pool.close().await;
    test_db.drop().await;
}

// --- diagnoses ------------------------------------------------------------

#[tokio::test]
async fn graded_diagnoses_round_trip_through_their_declare_call() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 2).await;
    // One attempt per outcome, stored out of order.
    let wrong = GradedDiagnosis {
        diagnosis: Diagnosis {
            service: Service::Gateway,
            kind: FaultKind::HttpError,
        },
        ..graded(1, DiagnosisOutcome::Wrong)
    };
    let partial = GradedDiagnosis {
        diagnosis: Diagnosis {
            service: Service::Notifier,
            kind: FaultKind::NetworkLatency,
        },
        ..graded(2, DiagnosisOutcome::Partial)
    };
    let correct = graded(3, DiagnosisOutcome::Correct);

    assert!(declare(&pool, 2, partial).await.unwrap());
    assert!(declare(&pool, 1, wrong).await.unwrap());
    assert!(declare(&pool, 3, correct).await.unwrap());

    assert_eq!(
        diagnoses::list_for_round(&pool, round_id(1)).await.unwrap(),
        [wrong, partial, correct]
    );
    assert!(diagnoses::list_for_round(&pool, round_id(2))
        .await
        .unwrap()
        .is_empty());
    let result = tool_calls::find_result(&pool, call_id(2)).await.unwrap();
    assert_eq!(
        result,
        Some(ToolResult {
            call_id: call_id(2),
            output: "graded".to_owned(),
            is_error: false,
            diagnosis: Some(partial),
        })
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn every_diagnosed_service_and_fault_kind_is_accepted() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 8).await;

    for (number, kind) in (1..).zip(FaultKind::ALL) {
        let diagnosis = GradedDiagnosis {
            diagnosis: Diagnosis {
                service: Service::ALL[number as usize % Service::ALL.len()],
                kind,
            },
            ..graded(1, DiagnosisOutcome::Partial)
        };
        tool_calls::insert(
            &pool,
            round_id(number),
            &allowed_call(number, ToolName::Declare),
        )
        .await
        .unwrap();
        let result = ToolResult {
            call_id: call_id(number),
            output: String::new(),
            is_error: false,
            diagnosis: Some(diagnosis),
        };
        assert!(tool_calls::record_result(&pool, &result).await.unwrap());

        assert_eq!(
            diagnoses::list_for_round(&pool, round_id(number))
                .await
                .unwrap(),
            [diagnosis]
        );
    }
    let services = count(&pool, "SELECT count(DISTINCT service) FROM diagnoses").await;
    assert_eq!(services, 3);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_round_has_attempts_one_to_three_each_recorded_once() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    assert!(declare(&pool, 1, graded(1, DiagnosisOutcome::Wrong))
        .await
        .unwrap());

    let attempt_zero = GradedDiagnosis {
        attempt: 0,
        attempts_left: 2,
        ..graded(1, DiagnosisOutcome::Wrong)
    };
    let attempt_four = GradedDiagnosis {
        attempt: 4,
        attempts_left: 0,
        ..graded(1, DiagnosisOutcome::Wrong)
    };
    let too_many_left = GradedDiagnosis {
        attempts_left: 2,
        ..graded(2, DiagnosisOutcome::Wrong)
    };
    for (call, invalid, constraint) in [
        (2, attempt_zero, "diagnoses_attempt_check"),
        (3, attempt_four, "diagnoses_attempt_check"),
        (4, too_many_left, "diagnoses_attempts_left_check"),
        (5, graded(1, DiagnosisOutcome::Partial), "diagnoses_pkey"),
    ] {
        assert_eq!(
            violated(declare(&pool, call, invalid).await),
            constraint,
            "{invalid:?}"
        );
        // The statement is atomic: the call keeps waiting for its result.
        assert_eq!(
            tool_calls::find_result(&pool, call_id(call)).await.unwrap(),
            None
        );
    }

    assert_eq!(
        diagnoses::list_for_round(&pool, round_id(1)).await.unwrap(),
        [graded(1, DiagnosisOutcome::Wrong)]
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_round_has_at_most_one_correct_diagnosis() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    assert!(declare(&pool, 1, graded(1, DiagnosisOutcome::Correct))
        .await
        .unwrap());

    let second = declare(&pool, 2, graded(2, DiagnosisOutcome::Correct)).await;

    assert_eq!(violated(second), "diagnoses_one_correct_per_round_key");

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn diagnoses_reject_values_outside_the_vocabularies_and_calls_of_another_round() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 2).await;
    // A `declare` call of round 2: a diagnosis of round 1 cannot point at it.
    tool_calls::insert(&pool, round_id(2), &allowed_call(1, ToolName::Declare))
        .await
        .unwrap();

    for (sql, constraint) in [
        (
            "INSERT INTO diagnoses \
                 (round_id, attempt, tool_call_id, service, kind, outcome, attempts_left) \
             SELECT $1, 1, id, 'tasks', 'pod_kill', 'wrong', 2 FROM tool_calls",
            "diagnoses_tool_call_fkey",
        ),
        (
            "INSERT INTO diagnoses \
                 (round_id, attempt, tool_call_id, service, kind, outcome, attempts_left) \
             SELECT round_id, 1, id, 'postgres', 'pod_kill', 'wrong', 2 FROM tool_calls \
             WHERE $1::uuid IS NOT NULL",
            "diagnoses_service_check",
        ),
        (
            "INSERT INTO diagnoses \
                 (round_id, attempt, tool_call_id, service, kind, outcome, attempts_left) \
             SELECT round_id, 1, id, 'tasks', 'disk_full', 'wrong', 2 FROM tool_calls \
             WHERE $1::uuid IS NOT NULL",
            "diagnoses_kind_check",
        ),
        (
            "INSERT INTO diagnoses \
                 (round_id, attempt, tool_call_id, service, kind, outcome, attempts_left) \
             SELECT round_id, 1, id, 'tasks', 'pod_kill', 'almost', 2 FROM tool_calls \
             WHERE $1::uuid IS NOT NULL",
            "diagnoses_outcome_check",
        ),
    ] {
        assert_eq!(violated_by(&pool, sql).await, constraint, "{sql}");
    }

    pool.close().await;
    test_db.drop().await;
}

// --- llm_calls ------------------------------------------------------------

#[tokio::test]
async fn llm_usage_round_trips_and_totals_are_the_sum_of_the_calls() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 2).await;
    let largest = i64::MAX as u64;
    let calls = [
        usage(1, Side::Blue, 17_640),
        LlmUsage {
            model: "qwen3:8b".to_owned(),
            input_tokens: 0,
            output_tokens: 0,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 0,
            duration_ms: 0,
            ..usage(1, Side::Red, 0)
        },
        usage(1, Side::Blue, 6_220),
    ];
    let huge = LlmUsage {
        input_tokens: largest,
        output_tokens: largest,
        cache_creation_input_tokens: largest,
        cache_read_input_tokens: largest,
        duration_ms: largest,
        ..usage(2, Side::Red, largest)
    };

    let received = at("2026-12-07T14:47:31.250Z");
    for (n, call) in (1..).zip(&calls) {
        llm_calls::insert(&pool, usage_key(n), call, received)
            .await
            .unwrap();
    }
    llm_calls::insert(&pool, usage_key(9), &huge, received)
        .await
        .unwrap();

    assert_eq!(
        llm_calls::list_for_round(&pool, round_id(1)).await.unwrap(),
        calls
    );
    assert_eq!(
        llm_calls::list_for_round(&pool, round_id(2)).await.unwrap(),
        [huge]
    );
    let (cost, tokens): (i64, i64) = sqlx::query_as(
        "SELECT sum(cost_micro_usd)::bigint, \
                sum(input_tokens + output_tokens + cache_creation_input_tokens \
                    + cache_read_input_tokens)::bigint \
         FROM llm_calls WHERE round_id = $1 AND side = 'blue'",
    )
    .bind(round_id(1).0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cost, 17_640 + 6_220);
    let blue_tokens: u64 = calls
        .iter()
        .filter(|call| call.side == Side::Blue)
        .map(LlmUsage::total_tokens)
        .sum();
    assert_eq!(u64::try_from(tokens).unwrap(), blue_tokens);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn llm_usage_that_cannot_be_stored_is_rejected_and_nothing_is_written() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;

    let received = at("2026-12-07T14:47:31Z");
    let too_large = llm_calls::insert(
        &pool,
        usage_key(1),
        &usage(1, Side::Blue, u64::MAX),
        received,
    )
    .await;
    assert!(
        matches!(
            too_large,
            Err(DbError::OutOfRange {
                field: "cost_micro_usd",
                value: u64::MAX
            })
        ),
        "{too_large:?}"
    );
    let unknown_round =
        llm_calls::insert(&pool, usage_key(2), &usage(99, Side::Blue, 1), received).await;
    assert_eq!(violated(unknown_round), "llm_calls_round_id_fkey");
    for (sql, constraint) in [
        (
            "INSERT INTO llm_calls \
                 (round_id, side, idempotency_key, model, input_tokens, output_tokens, \
                  cache_creation_input_tokens, cache_read_input_tokens, duration_ms, \
                  cost_micro_usd) \
             VALUES ($1, 'blue', gen_random_uuid(), 'm', 1, 1, 0, 0, 1, -1)",
            "llm_calls_cost_micro_usd_check",
        ),
        (
            "INSERT INTO llm_calls \
                 (round_id, side, idempotency_key, model, input_tokens, output_tokens, \
                  cache_creation_input_tokens, cache_read_input_tokens, duration_ms, \
                  cost_micro_usd) \
             VALUES ($1, 'blue', gen_random_uuid(), 'm', -1, 1, 0, 0, 1, 1)",
            "llm_calls_input_tokens_check",
        ),
        (
            "INSERT INTO llm_calls \
                 (round_id, side, idempotency_key, model, input_tokens, output_tokens, \
                  cache_creation_input_tokens, cache_read_input_tokens, duration_ms, \
                  cost_micro_usd) \
             VALUES ($1, 'referee', gen_random_uuid(), 'm', 1, 1, 0, 0, 1, 1)",
            "llm_calls_side_check",
        ),
    ] {
        assert_eq!(violated_by(&pool, sql).await, constraint, "{sql}");
    }

    assert_eq!(count(&pool, "SELECT count(*) FROM llm_calls").await, 0);

    pool.close().await;
    test_db.drop().await;
}

// --- events ---------------------------------------------------------------

/// One payload per variant of [`EventPayload`].
fn payloads() -> Vec<EventPayload> {
    vec![
        EventPayload::RoundOpened(round(1, Phase::Open)),
        EventPayload::RoundPhase(PhaseChange {
            phase: Phase::Recovering,
        }),
        EventPayload::RoundFinished(round(1, Phase::Finished)),
        EventPayload::RedAttack(attack(FaultKind::PacketLoss, Service::Notifier)),
        text("The p95 is above 300 ms. Which service is slow?"),
        EventPayload::ToolCall(refused_call(1, RefusalReason::OutOfBounds)),
        EventPayload::ToolResult(ToolResult {
            call_id: call_id(2),
            output: "graded".to_owned(),
            is_error: false,
            diagnosis: Some(graded(1, DiagnosisOutcome::Partial)),
        }),
        EventPayload::LlmUsage(usage(1, Side::Red, 6_220)),
        EventPayload::SloSample(SloSample {
            gateway_error_rate: Some(0.041),
            gateway_latency_p95_ms: Some(660.25),
            // Seventeen significant digits, and a value PostgreSQL prints
            // without the exponent serde writes.
            service_latency_p95_ms: BTreeMap::from([
                (Service::Gateway, 12_092_098_669_875.273),
                (Service::Tasks, 9.860_071_001_441_206e-14),
                (Service::Notifier, 31.0),
            ]),
        }),
        EventPayload::SloSample(SloSample::default()),
        EventPayload::ScoreUpdated(ScoreUpdate {
            round: Score { red: 5, blue: -20 },
            tournament: Score {
                red: 417,
                blue: 558,
            },
        }),
    ]
}

#[tokio::test]
async fn every_event_round_trips_and_is_numbered_from_one_without_gaps() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let instant = at("2026-12-07T14:45:08.250Z");

    let mut appended = Vec::new();
    for payload in payloads() {
        let event = events::append(&pool, round_id(1), instant, payload.clone())
            .await
            .unwrap();
        assert_eq!(event.at, instant);
        assert_eq!(event.round_id, round_id(1));
        assert_eq!(event.payload, payload);
        appended.push(event);
    }

    let seqs: Vec<u64> = appended.iter().map(|event| event.seq).collect();
    assert_eq!(seqs, (1..=11).collect::<Vec<u64>>());
    let names: Vec<String> = sqlx::query_scalar("SELECT DISTINCT type FROM events")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(names.len(), 10, "one stored name per kind of event");

    let stored = events::list_after(&pool, 0, 100).await.unwrap();
    assert_eq!(stored, appended);
    // What is replayed is, byte for byte, what was sent live.
    for (replayed, live) in stored.iter().zip(&appended) {
        assert_eq!(
            serde_json::to_string(replayed).unwrap(),
            serde_json::to_string(live).unwrap()
        );
    }

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn events_after_a_seq_come_in_order_and_in_pages() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 2).await;
    for n in 1..=7_u32 {
        let round = round_id(1 + n % 2);
        events::append(
            &pool,
            round,
            at("2026-12-07T14:45:08Z"),
            text(&n.to_string()),
        )
        .await
        .unwrap();
    }

    let seqs = |events: Vec<Event>| events.iter().map(|event| event.seq).collect::<Vec<_>>();
    assert_eq!(
        seqs(events::list_after(&pool, 0, 3).await.unwrap()),
        [1, 2, 3]
    );
    assert_eq!(
        seqs(events::list_after(&pool, 3, 3).await.unwrap()),
        [4, 5, 6]
    );
    assert_eq!(seqs(events::list_after(&pool, 6, 3).await.unwrap()), [7]);
    assert!(events::list_after(&pool, 7, 3).await.unwrap().is_empty());
    assert!(events::list_after(&pool, 0, 0).await.unwrap().is_empty());

    // The log of one round, in stream order.
    let of_round: Vec<i64> =
        sqlx::query_scalar("SELECT seq FROM events WHERE round_id = $1 ORDER BY seq")
            .bind(round_id(1).0)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(of_round, [2, 4, 6]);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_newest_event_and_the_newest_round_opening_are_found() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 2).await;
    let instant = at("2026-12-07T14:45:08Z");

    // An empty stream has neither.
    assert_eq!(events::newest_seq(&pool).await.unwrap(), None);
    assert_eq!(events::newest_round_opened_seq(&pool).await.unwrap(), None);

    // Events before any round was opened.
    events::append(&pool, round_id(1), instant, text("stray"))
        .await
        .unwrap();
    assert_eq!(events::newest_seq(&pool).await.unwrap(), Some(1));
    assert_eq!(events::newest_round_opened_seq(&pool).await.unwrap(), None);

    // Rounds 1 and 2 are opened at 2 and 5.
    for number in [1, 2] {
        let opened = EventPayload::RoundOpened(round(number, Phase::Open));
        events::append(&pool, round_id(number), instant, opened)
            .await
            .unwrap();
        assert_eq!(
            events::newest_round_opened_seq(&pool).await.unwrap(),
            Some(u64::from(number) * 3 - 1)
        );
        for payload in [
            text("thinking"),
            EventPayload::RoundFinished(round(number, Phase::Finished)),
        ] {
            events::append(&pool, round_id(number), instant, payload)
                .await
                .unwrap();
        }
    }
    assert_eq!(events::newest_seq(&pool).await.unwrap(), Some(7));
    assert_eq!(
        events::newest_round_opened_seq(&pool).await.unwrap(),
        Some(5)
    );

    // An event that is not committed is not the newest one yet.
    let mut transaction = pool.begin().await.unwrap();
    let opened = EventPayload::RoundOpened(round(2, Phase::Open));
    events::append(&mut *transaction, round_id(2), instant, opened)
        .await
        .unwrap();
    assert_eq!(events::newest_seq(&pool).await.unwrap(), Some(7));
    assert_eq!(
        events::newest_round_opened_seq(&pool).await.unwrap(),
        Some(5)
    );
    transaction.commit().await.unwrap();
    assert_eq!(events::newest_seq(&pool).await.unwrap(), Some(8));
    assert_eq!(
        events::newest_round_opened_seq(&pool).await.unwrap(),
        Some(8)
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn an_event_keeps_microseconds_and_append_returns_the_stored_instant() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;

    let event = events::append(
        &pool,
        round_id(1),
        at("2026-12-07T15:45:08.123456789+01:00"),
        text("x"),
    )
    .await
    .unwrap();

    assert_eq!(event.at, at("2026-12-07T14:45:08.123456Z"));
    assert_eq!(events::list_after(&pool, 0, 10).await.unwrap(), [event]);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_writer_cannot_choose_a_seq_and_a_rolled_back_event_leaves_no_gap() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let instant = at("2026-12-07T14:45:08Z");

    let chosen: i64 = sqlx::query_scalar(
        "INSERT INTO events (seq, at, round_id, type, data) \
         VALUES (1000, now(), $1, 'agent.text', '{\"side\": \"red\", \"text\": \"\"}') \
         RETURNING seq",
    )
    .bind(round_id(1).0)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(chosen, 1);

    let mut transaction = pool.begin().await.unwrap();
    let lost = events::append(&mut *transaction, round_id(1), instant, text("lost"))
        .await
        .unwrap();
    assert_eq!(lost.seq, 2);
    transaction.rollback().await.unwrap();

    // A refused insert does not consume a number either.
    let refused = events::append(&pool, round_id(99), instant, text("no round")).await;
    assert_eq!(violated(refused), "events_round_id_fkey");
    assert_eq!(
        violated_by(
            &pool,
            "INSERT INTO events (seq, at, round_id, type, data) \
             VALUES (0, now(), $1, 'round.paused', '{}')"
        )
        .await,
        "events_type_check"
    );

    let next = events::append(&pool, round_id(1), instant, text("kept"))
        .await
        .unwrap();
    assert_eq!(next.seq, 2);
    let seqs: Vec<u64> = events::list_after(&pool, 0, 10)
        .await
        .unwrap()
        .iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(seqs, [1, 2]);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn seq_follows_commit_order_when_two_writers_overlap() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let instant = at("2026-12-07T14:45:08Z");

    // The first writer has its number but has not committed yet.
    let mut first = pool.begin().await.unwrap();
    let early = events::append(&mut *first, round_id(1), instant, text("first"))
        .await
        .unwrap();
    assert_eq!(early.seq, 1);

    // The second writer cannot get the next number, so it cannot commit
    // before the first one: it waits.
    let mut second = tokio::spawn({
        let pool = pool.clone();
        async move { events::append(&pool, round_id(1), instant, text("second")).await }
    });
    let waiting = timeout(Duration::from_millis(500), &mut second).await;
    assert!(waiting.is_err(), "the second writer did not wait");
    // Meanwhile a reader sees neither event: no `seq` 2 without `seq` 1.
    assert!(events::list_after(&pool, 0, 10).await.unwrap().is_empty());

    first.commit().await.unwrap();
    let late = timeout(DEADLINE, second).await.unwrap().unwrap().unwrap();

    assert_eq!(late.seq, 2);
    assert_eq!(
        events::list_after(&pool, 0, 10).await.unwrap(),
        [early, late]
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn concurrent_writers_get_distinct_consecutive_seqs() {
    const WRITERS: u32 = 8;
    const EVENTS_PER_WRITER: u32 = 25;

    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;

    let writers: Vec<_> = (0..WRITERS)
        .map(|writer| {
            let pool = pool.clone();
            tokio::spawn(async move {
                let mut seqs = Vec::new();
                for n in 0..EVENTS_PER_WRITER {
                    let event = events::append(
                        &pool,
                        round_id(1),
                        at("2026-12-07T14:45:08Z"),
                        text(&format!("{writer}/{n}")),
                    )
                    .await
                    .unwrap();
                    seqs.push(event.seq);
                }
                seqs
            })
        })
        .collect();

    for writer in writers {
        let seqs = timeout(DEADLINE, writer).await.unwrap().unwrap();
        // Each writer sees its own events in the order it appended them.
        assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]), "{seqs:?}");
    }
    let total = u64::from(WRITERS * EVENTS_PER_WRITER);
    let stored: Vec<u64> = events::list_after(&pool, 0, 1000)
        .await
        .unwrap()
        .iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(stored, (1..=total).collect::<Vec<u64>>());

    pool.close().await;
    test_db.drop().await;
}

// --- deletion -------------------------------------------------------------

#[tokio::test]
async fn deleting_a_tournament_deletes_everything_recorded_for_it() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    attacks::insert(
        &pool,
        round_id(1),
        &attack(FaultKind::PodKill, Service::Tasks),
    )
    .await
    .unwrap();
    tool_calls::insert(&pool, round_id(1), &allowed_call(10, ToolName::Pods))
        .await
        .unwrap();
    assert!(declare(&pool, 1, graded(1, DiagnosisOutcome::Wrong))
        .await
        .unwrap());
    llm_calls::insert(
        &pool,
        usage_key(1),
        &usage(1, Side::Blue, 17_640),
        at("2026-12-07T14:47:31Z"),
    )
    .await
    .unwrap();
    events::append(&pool, round_id(1), at("2026-12-07T14:45:08Z"), text("x"))
        .await
        .unwrap();

    // Nothing else is deleted by hand: the foreign keys cascade.
    sqlx::query("DELETE FROM tournaments WHERE id = $1")
        .bind(TOURNAMENT.0)
        .execute(&pool)
        .await
        .unwrap();

    for table_count in [
        "SELECT count(*) FROM rounds",
        "SELECT count(*) FROM attacks",
        "SELECT count(*) FROM tool_calls",
        "SELECT count(*) FROM diagnoses",
        "SELECT count(*) FROM llm_calls",
        "SELECT count(*) FROM events",
    ] {
        assert_eq!(count(&pool, table_count).await, 0, "{table_count}");
    }
    // The stream never goes back: the next event still gets a new number.
    seed_rounds(&pool, 1).await;
    let next = events::append(&pool, round_id(1), at("2026-12-07T14:45:08Z"), text("y"))
        .await
        .unwrap();
    assert_eq!(next.seq, 2);

    pool.close().await;
    test_db.drop().await;
}

// --- The round engine: phase start, tournaments as the engine runs them ----

/// A tournament between the two baselines, as the engine stores it.
fn engine_tournament(id: TournamentId, series: Option<&str>, created_at: &str) -> Tournament {
    let config = TournamentConfig {
        series: series.map(str::to_owned),
        rounds: 3,
        ..TournamentConfig::new(RedPlayer::Random { seed: Some(42) }, BluePlayer::Runbook)
    };
    Tournament::new(id, config, at(created_at), None, None)
}

#[tokio::test]
async fn a_round_enters_its_first_phase_when_it_is_stored() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_tournament(&pool).await;
    let open = round(1, Phase::Open);
    let finished = round(2, Phase::Finished);
    rounds::insert(&pool, &open).await.unwrap();
    rounds::insert(&pool, &finished).await.unwrap();

    assert_eq!(
        rounds::find_stored(&pool, open.id).await.unwrap(),
        Some(StoredRound {
            round: open.clone(),
            phase_since: open.opened_at,
        })
    );
    assert_eq!(
        rounds::find_stored(&pool, finished.id)
            .await
            .unwrap()
            .unwrap()
            .phase_since,
        finished.finished_at.unwrap()
    );
    assert_eq!(rounds::find_stored(&pool, round_id(9)).await.unwrap(), None);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_round_moves_through_its_phases_and_ends_once() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_tournament(&pool).await;
    let open = round(1, Phase::Open);
    rounds::insert(&pool, &open).await.unwrap();
    let attack_since = at("2026-12-07T14:45:12.5Z");

    assert!(
        rounds::set_phase(&pool, open.id, Phase::Attack, attack_since)
            .await
            .unwrap()
    );
    let stored = rounds::find_stored(&pool, open.id).await.unwrap().unwrap();
    assert_eq!(stored.round.phase, Phase::Attack);
    assert_eq!(stored.phase_since, attack_since);

    let end = at("2026-12-07T14:50:12.5Z");
    let score = Score { red: 0, blue: 0 };
    assert!(rounds::finish(&pool, open.id, end, Some(Side::Red), score)
        .await
        .unwrap());
    let stored = rounds::find_stored(&pool, open.id).await.unwrap().unwrap();
    assert_eq!(stored.round.phase, Phase::Finished);
    assert_eq!(stored.round.finished_at, Some(end));
    assert_eq!(stored.round.winner, Some(Side::Red));
    assert_eq!(stored.round.score, score);
    assert_eq!(stored.phase_since, end);

    // A finished round does not change any more, and an unknown one never.
    assert!(!rounds::set_phase(&pool, open.id, Phase::Recovering, end)
        .await
        .unwrap());
    assert!(!rounds::finish(&pool, open.id, end, None, score)
        .await
        .unwrap());
    assert!(!rounds::set_phase(&pool, round_id(9), Phase::Attack, end)
        .await
        .unwrap());

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_phase_cannot_start_before_its_round_nor_be_finished_without_an_end() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;

    let too_early = rounds::set_phase(
        &pool,
        round_id(1),
        Phase::Attack,
        at("2026-12-07T14:00:00Z"),
    )
    .await;
    let finished_without_end = rounds::set_phase(
        &pool,
        round_id(1),
        Phase::Finished,
        at("2026-12-07T14:50:00Z"),
    )
    .await;

    assert_eq!(violated(too_early), "rounds_phase_since_check");
    assert_eq!(violated(finished_without_end), "rounds_finished_at_check");

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_latest_round_and_the_last_round_of_a_tournament_are_found() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    assert_eq!(rounds::latest(&pool).await.unwrap(), None);
    seed_tournament(&pool).await;
    let other = TournamentId(Uuid::from_u128(7));
    tournaments::insert(&pool, other, &json!({})).await.unwrap();
    assert_eq!(
        rounds::last_of_tournament(&pool, other).await.unwrap(),
        None
    );

    for number in 1..=3 {
        let stored = Round {
            opened_at: at("2026-12-07T14:45:00Z") + chrono::TimeDelta::minutes(i64::from(number)),
            finished_at: None,
            winner: None,
            ..round(number, Phase::Open)
        };
        rounds::insert(&pool, &stored).await.unwrap();
    }
    let newest = Round {
        id: round_id(10),
        tournament_id: other,
        number: 1,
        opened_at: at("2026-12-07T15:00:00Z"),
        ..round(1, Phase::Open)
    };
    rounds::insert(&pool, &newest).await.unwrap();

    let latest = rounds::latest(&pool).await.unwrap().unwrap();
    assert_eq!(latest.round.id, newest.id);
    let last = rounds::last_of_tournament(&pool, TOURNAMENT)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(last.round.number, 3);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_tournament_round_trips_as_the_engine_runs_it_and_ends_once() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let tournament = engine_tournament(TOURNAMENT, Some("december-eval"), "2026-12-07T14:40:00.5Z");

    tournaments::create(&pool, &tournament).await.unwrap();

    assert_eq!(
        tournaments::find(&pool, TOURNAMENT).await.unwrap(),
        Some(tournament.clone())
    );
    assert_eq!(tournaments::running(&pool).await.unwrap(), [TOURNAMENT]);

    let end = at("2026-12-07T15:40:00Z");
    assert!(
        tournaments::end(&pool, TOURNAMENT, end, Some("no green within 3 minutes"))
            .await
            .unwrap()
    );
    assert!(!tournaments::end(&pool, TOURNAMENT, end, None)
        .await
        .unwrap());
    let ended = tournaments::find(&pool, TOURNAMENT).await.unwrap().unwrap();
    assert_eq!(ended.ended_at, Some(end));
    assert_eq!(
        ended.stop_reason.as_deref(),
        Some("no green within 3 minutes")
    );
    assert_eq!(ended.status, common::read_api::TournamentStatus::Stopped);
    assert!(tournaments::running(&pool).await.unwrap().is_empty());
    assert_eq!(
        tournaments::find(&pool, TournamentId(Uuid::from_u128(9)))
            .await
            .unwrap(),
        None
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn running_tournaments_come_newest_first_and_series_are_counted() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let ids: Vec<TournamentId> = (1..=3).map(|n| TournamentId(Uuid::from_u128(n))).collect();
    tournaments::create(
        &pool,
        &engine_tournament(ids[0], Some("a"), "2026-12-07T10:00:00Z"),
    )
    .await
    .unwrap();
    tournaments::create(
        &pool,
        &engine_tournament(ids[1], Some("a"), "2026-12-07T12:00:00Z"),
    )
    .await
    .unwrap();
    tournaments::create(
        &pool,
        &engine_tournament(ids[2], None, "2026-12-07T11:00:00Z"),
    )
    .await
    .unwrap();
    // A configuration of another shape is not counted, and does not fail.
    tournaments::insert(
        &pool,
        TournamentId(Uuid::from_u128(4)),
        &json!("not an object"),
    )
    .await
    .unwrap();
    tournaments::end(&pool, ids[1], at("2026-12-07T13:00:00Z"), None)
        .await
        .unwrap();

    let running = tournaments::running(&pool).await.unwrap();

    // The row stored with `now()` comes wherever the clock of the server
    // puts it; the three others keep their order.
    let ours: Vec<TournamentId> = running
        .iter()
        .copied()
        .filter(|id| ids.contains(id))
        .collect();
    assert_eq!(ours, [ids[2], ids[0]]);
    assert_eq!(running.len(), 3);
    assert_eq!(tournaments::count_in_series(&pool, "a").await.unwrap(), 2);
    assert_eq!(tournaments::count_in_series(&pool, "b").await.unwrap(), 0);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_tournament_whose_configuration_is_not_one_cannot_be_read() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    tournaments::insert(&pool, TOURNAMENT, &json!({ "rounds": 3 }))
        .await
        .unwrap();

    let error = tournaments::find(&pool, TOURNAMENT).await.unwrap_err();

    assert!(
        matches!(
            &error,
            DbError::InvalidStoredValue {
                column: "tournaments.config",
                ..
            }
        ),
        "{error:?}"
    );

    pool.close().await;
    test_db.drop().await;
}

// --- The round engine: Red's history ------------------------------------------

#[tokio::test]
async fn the_kind_of_a_round_and_red_s_history_are_read_from_finished_rounds() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_tournament(&pool).await;
    // Round 1: Red's packet loss combined with errors on notifier, Blue's
    // last attempt correct, Blue wins.
    // Round 2: no attack (it timed out in `attack`).
    // Round 3: Red's pod kill, being played.
    let first = Round {
        winner: Some(Side::Blue),
        ..round(1, Phase::Finished)
    };
    rounds::insert(&pool, &first).await.unwrap();
    rounds::insert(&pool, &round(2, Phase::Finished))
        .await
        .unwrap();
    rounds::insert(&pool, &round(3, Phase::InProgress))
        .await
        .unwrap();
    let packet_loss = Attack {
        second: Some(Fault {
            kind: FaultKind::HttpError,
            target: Service::Notifier,
            intensity: None,
        }),
        ..attack(FaultKind::PacketLoss, Service::Tasks)
    };
    attacks::insert(&pool, round_id(1), &packet_loss)
        .await
        .unwrap();
    attacks::insert(
        &pool,
        round_id(3),
        &attack(FaultKind::PodKill, Service::Tasks),
    )
    .await
    .unwrap();
    for (call, graded) in [
        (1, graded(1, DiagnosisOutcome::Wrong)),
        (2, graded(2, DiagnosisOutcome::Correct)),
    ] {
        tool_calls::insert(&pool, round_id(1), &allowed_call(call, ToolName::Declare))
            .await
            .unwrap();
        tool_calls::record_result(
            &pool,
            &ToolResult {
                call_id: call_id(call),
                output: "graded".to_owned(),
                is_error: false,
                diagnosis: Some(graded),
            },
        )
        .await
        .unwrap();
    }

    assert_eq!(
        attacks::kinds_of_round(&pool, TOURNAMENT, 1).await.unwrap(),
        [FaultKind::PacketLoss, FaultKind::HttpError]
    );
    assert_eq!(
        attacks::kinds_of_round(&pool, TOURNAMENT, 3).await.unwrap(),
        [FaultKind::PodKill]
    );
    assert!(attacks::kinds_of_round(&pool, TOURNAMENT, 2)
        .await
        .unwrap()
        .is_empty());
    assert!(attacks::kinds_of_round(&pool, TOURNAMENT, 9)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        attacks::find(&pool, round_id(1)).await.unwrap(),
        Some(packet_loss.clone())
    );
    assert_eq!(
        attacks::history(&pool, TOURNAMENT, 4).await.unwrap(),
        [PastAttack {
            round_number: 1,
            attack: packet_loss,
            diagnosis: Some(DiagnosisOutcome::Correct),
            winner: Some(Side::Blue),
        }]
    );
    assert!(attacks::history(&pool, TOURNAMENT, 1)
        .await
        .unwrap()
        .is_empty());

    pool.close().await;
    test_db.drop().await;
}

// --- The round engine: faults, budgets, keys -------------------------------------

fn injection_of(round: u32) -> referee::faults::Injection {
    serde_json::from_value(json!({
        "round": round_id(round),
        "target": "tasks",
        "kind": "scale_to_zero",
        "previous_replicas": 2
    }))
    .unwrap()
}

#[tokio::test]
async fn a_fault_is_pending_until_it_is_removed_and_a_round_has_one_pending_at_most() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 2).await;
    let first = injection_of(1);

    injections::insert(&pool, &first).await.unwrap();
    injections::insert(&pool, &injection_of(2)).await.unwrap();
    let twice = injections::insert(&pool, &first).await;

    assert_eq!(violated(twice), "injections_round_pending_key");
    assert_eq!(
        injections::pending(&pool).await.unwrap(),
        [first.clone(), injection_of(2)]
    );

    assert!(
        injections::mark_removed(&pool, round_id(1), at("2026-12-07T14:50:00Z"))
            .await
            .unwrap()
    );
    assert!(
        !injections::mark_removed(&pool, round_id(1), at("2026-12-07T14:51:00Z"))
            .await
            .unwrap()
    );
    assert_eq!(injections::pending(&pool).await.unwrap(), [injection_of(2)]);
    // The next attempt of the round adds its own row.
    injections::insert(&pool, &first).await.unwrap();
    assert_eq!(count(&pool, "SELECT count(*) FROM injections").await, 3);
    assert_eq!(
        violated_by(
            &pool,
            "INSERT INTO injections (round_id, injection) VALUES ($1, '[]')"
        )
        .await,
        "injections_injection_check"
    );

    pool.close().await;
    test_db.drop().await;
}

/// The second fault of a combined attack on round 1: errors on notifier.
fn second_injection() -> referee::faults::Injection {
    serde_json::from_value(json!({
        "round": round_id(1),
        "target": "notifier",
        "second": true,
        "kind": "http_error",
        "expires_after_s": 900
    }))
    .unwrap()
}

#[tokio::test]
async fn a_combined_attack_has_two_pending_faults_removed_one_by_one() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let first = injection_of(1);
    let second = second_injection();

    injections::insert(&pool, &first).await.unwrap();
    injections::insert(&pool, &second).await.unwrap();
    let twice = injections::insert(&pool, &second).await;

    assert_eq!(violated(twice), "injections_round_pending_key");
    assert_eq!(
        injections::pending(&pool).await.unwrap(),
        [first.clone(), second.clone()]
    );

    // A correct diagnosis lifts the first fault: the second stays.
    assert!(
        injections::mark_one_removed(&pool, round_id(1), false, at("2026-12-07T14:50:00Z"))
            .await
            .unwrap()
    );
    assert!(
        !injections::mark_one_removed(&pool, round_id(1), false, at("2026-12-07T14:51:00Z"))
            .await
            .unwrap()
    );
    assert_eq!(
        injections::pending(&pool).await.unwrap(),
        std::slice::from_ref(&second)
    );

    // The cleanup removes whatever is left.
    injections::insert(&pool, &first).await.unwrap();
    assert!(
        injections::mark_removed(&pool, round_id(1), at("2026-12-07T14:52:00Z"))
            .await
            .unwrap()
    );
    assert!(injections::pending(&pool).await.unwrap().is_empty());

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_second_fault_of_an_attack_is_checked_by_the_database() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;

    assert_eq!(
        violated_by(
            &pool,
            "INSERT INTO attacks (round_id, kind, target, justification, second_kind) \
             VALUES ($1, 'pod_kill', 'tasks', 'x', 'http_error')"
        )
        .await,
        "attacks_second_check"
    );
    assert_eq!(
        violated_by(
            &pool,
            "INSERT INTO attacks (round_id, kind, target, justification, second_kind, \
                                  second_target) \
             VALUES ($1, 'pod_kill', 'tasks', 'x', 'pod_kill', 'gateway')"
        )
        .await,
        "attacks_second_check"
    );
    assert_eq!(
        violated_by(
            &pool,
            "INSERT INTO attacks (round_id, kind, target, justification, second_intensity) \
             VALUES ($1, 'pod_kill', 'tasks', 'x', 30)"
        )
        .await,
        "attacks_second_check"
    );
    assert_eq!(
        violated_by(
            &pool,
            "INSERT INTO attacks (round_id, kind, target, justification, second_kind, \
                                  second_target) \
             VALUES ($1, 'pod_kill', 'tasks', 'x', 'disk_full', 'gateway')"
        )
        .await,
        "attacks_second_kind_check"
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_budget_used_counts_what_the_contract_counts() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let mut calls = vec![
        allowed_call(1, ToolName::Pods),
        allowed_call(2, ToolName::Restart),
        refused_call(3, RefusalReason::OutOfBounds),
        refused_call(4, RefusalReason::CallBudgetExhausted),
        allowed_call(5, ToolName::Declare),
    ];
    calls.push(ToolCall {
        side: Side::Red,
        ..refused_call(6, RefusalReason::ToolNotAllowed)
    });
    for call in &calls {
        tool_calls::insert(&pool, round_id(1), call).await.unwrap();
    }
    tool_calls::record_result(
        &pool,
        &ToolResult {
            call_id: call_id(5),
            output: "graded".to_owned(),
            is_error: false,
            diagnosis: Some(graded(1, DiagnosisOutcome::Partial)),
        },
    )
    .await
    .unwrap();

    // Blue: every ruled call but the one refused for the budget; one allowed
    // action (the refused `scale` is not one).
    assert_eq!(
        tool_calls::used(&pool, round_id(1), Side::Blue)
            .await
            .unwrap(),
        Used {
            calls: 4,
            actions: 1
        }
    );
    assert_eq!(
        tool_calls::used(&pool, round_id(1), Side::Red)
            .await
            .unwrap(),
        Used {
            calls: 1,
            actions: 0
        }
    );
    assert_eq!(
        diagnoses::count_for_round(&pool, round_id(1))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        tool_calls::used(&pool, round_id(9), Side::Blue)
            .await
            .unwrap(),
        Used::default()
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn an_idempotency_key_keeps_its_answer_once_per_side() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let key = IdempotencyKey(Uuid::from_u128(0xC0FFEE));
    let answer = StoredAnswer {
        request: "POST /agents/rounds/1/attack {}".to_owned(),
        status: 200,
        body: Some(json!({ "verdict": { "status": "accepted" } })),
    };
    let no_body = StoredAnswer {
        request: "POST /agents/usage {}".to_owned(),
        status: 204,
        body: None,
    };

    idempotency_keys::insert(&pool, Side::Red, key, round_id(1), &answer)
        .await
        .unwrap();
    // The same key for the other side is another key.
    idempotency_keys::insert(&pool, Side::Blue, key, round_id(1), &no_body)
        .await
        .unwrap();

    assert_eq!(
        idempotency_keys::find(&pool, Side::Red, key).await.unwrap(),
        Some(answer.clone())
    );
    assert_eq!(
        idempotency_keys::find(&pool, Side::Blue, key)
            .await
            .unwrap(),
        Some(no_body)
    );
    let other = IdempotencyKey(Uuid::from_u128(1));
    assert_eq!(
        idempotency_keys::find(&pool, Side::Red, other)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        violated(idempotency_keys::insert(&pool, Side::Red, key, round_id(1), &answer).await),
        "idempotency_keys_pkey"
    );
    let failure = StoredAnswer {
        status: 500,
        ..answer.clone()
    };
    assert_eq!(
        violated(idempotency_keys::insert(&pool, Side::Red, other, round_id(1), &failure).await),
        "idempotency_keys_status_check"
    );
    assert_eq!(
        violated(idempotency_keys::insert(&pool, Side::Red, other, round_id(9), &answer).await),
        "idempotency_keys_round_id_fkey"
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_answer_of_a_key_is_replaced_only_for_its_request() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let key = IdempotencyKey(Uuid::from_u128(0xC0FFEE));
    let request = "POST /agents/rounds/1/tools {\"args\":{},\"tool\":\"pods\"}";
    let lost = StoredAnswer {
        request: request.to_owned(),
        status: 200,
        body: Some(json!({ "result": { "is_error": true } })),
    };
    let done = StoredAnswer {
        body: Some(json!({ "result": { "is_error": false } })),
        ..lost.clone()
    };
    idempotency_keys::insert(&pool, Side::Blue, key, round_id(1), &lost)
        .await
        .unwrap();

    assert!(idempotency_keys::replace(&pool, Side::Blue, key, &done)
        .await
        .unwrap());
    assert_eq!(
        idempotency_keys::find(&pool, Side::Blue, key)
            .await
            .unwrap(),
        Some(done.clone())
    );

    // Not for another request, another side or another key.
    let other_request = StoredAnswer {
        request: "POST /agents/rounds/1/tools {}".to_owned(),
        ..lost.clone()
    };
    assert!(
        !idempotency_keys::replace(&pool, Side::Blue, key, &other_request)
            .await
            .unwrap()
    );
    assert!(!idempotency_keys::replace(&pool, Side::Red, key, &lost)
        .await
        .unwrap());
    let unknown = IdempotencyKey(Uuid::from_u128(1));
    assert!(
        !idempotency_keys::replace(&pool, Side::Blue, unknown, &lost)
            .await
            .unwrap()
    );
    assert_eq!(
        violated(
            idempotency_keys::replace(
                &pool,
                Side::Blue,
                key,
                &StoredAnswer {
                    status: 500,
                    ..lost
                }
            )
            .await
        ),
        "idempotency_keys_status_check"
    );
    assert_eq!(
        idempotency_keys::find(&pool, Side::Blue, key)
            .await
            .unwrap(),
        Some(done)
    );

    pool.close().await;
    test_db.drop().await;
}

// --- The round engine: the record of a tool call ---------------------------

fn keyed(n: u128, request: &str, body: Value) -> KeyedAnswer {
    KeyedAnswer {
        side: Side::Blue,
        key: IdempotencyKey(Uuid::from_u128(n)),
        round: round_id(1),
        answer: StoredAnswer {
            request: request.to_owned(),
            status: 200,
            body: Some(body),
        },
    }
}

/// Records `call` as the engine does when it allows it, before it runs:
/// without a result, its key answering that the result was lost.
async fn record_running(store: &PgGameStore, n: u128, call: &ToolCall) {
    store
        .record_call(&RecordedCall {
            round: round_id(1),
            call: call.clone(),
            result: None,
            recovering_since: None,
            answer: keyed(n, "tools", json!("lost")),
            lifted: None,
            keeps_faults: false,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_tool_call_recorded_before_it_runs_ends_once_with_the_answer_of_its_key() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    let store = PgGameStore::new(pool.clone());
    let logs = allowed_call(1, ToolName::Logs);
    let restart = allowed_call(2, ToolName::Restart);
    record_running(&store, 1, &logs).await;
    record_running(&store, 2, &restart).await;

    // While they run: counted, and their keys answer that they were lost.
    assert_eq!(
        store.used(round_id(1), Side::Blue).await.unwrap(),
        Used {
            calls: 2,
            actions: 1
        }
    );
    assert_eq!(
        store
            .answer(Side::Blue, IdempotencyKey(Uuid::from_u128(1)))
            .await
            .unwrap()
            .and_then(|answer| answer.body),
        Some(json!("lost"))
    );

    // `restart` returns; `logs` is refused by the tool.
    let restarted = ToolResult {
        call_id: restart.id,
        output: "deployment tasks restarted".to_owned(),
        is_error: false,
        diagnosis: None,
    };
    store
        .complete_call(&CompletedCall {
            round: round_id(1),
            call: restart.clone(),
            result: Some(restarted.clone()),
            answer: keyed(2, "tools", json!("restarted")),
        })
        .await
        .unwrap();
    let refused_logs = ToolCall {
        verdict: ToolVerdict::Refused {
            reason: RefusalReason::InvalidArguments,
            message: "no pod".to_owned(),
        },
        ..logs
    };
    store
        .complete_call(&CompletedCall {
            round: round_id(1),
            call: refused_logs.clone(),
            result: None,
            answer: keyed(1, "tools", json!("refused")),
        })
        .await
        .unwrap();

    assert_eq!(
        tool_calls::find_result(&pool, restart.id).await.unwrap(),
        Some(restarted.clone())
    );
    assert_eq!(
        tool_calls::find(&pool, refused_logs.id).await.unwrap(),
        Some(refused_logs.clone())
    );
    for (n, body) in [(1, json!("refused")), (2, json!("restarted"))] {
        assert_eq!(
            store
                .answer(Side::Blue, IdempotencyKey(Uuid::from_u128(n)))
                .await
                .unwrap()
                .and_then(|answer| answer.body),
            Some(body)
        );
    }

    // An end that does not fit changes nothing: the transaction is whole.
    let third = allowed_call(3, ToolName::Pods);
    record_running(&store, 3, &third).await;
    let listed = ToolResult {
        call_id: third.id,
        output: "pods".to_owned(),
        is_error: false,
        diagnosis: None,
    };
    let wrong_key = store
        .complete_call(&CompletedCall {
            round: round_id(1),
            call: third.clone(),
            result: Some(listed.clone()),
            answer: keyed(3, "another request", json!("listed")),
        })
        .await;
    assert!(
        matches!(wrong_key, Err(StoreError::Conflict(_))),
        "{wrong_key:?}"
    );
    assert_eq!(
        tool_calls::find_result(&pool, third.id).await.unwrap(),
        None
    );
    let twice = store
        .complete_call(&CompletedCall {
            round: round_id(1),
            call: restart,
            result: Some(restarted),
            answer: keyed(2, "tools", json!("again")),
        })
        .await;
    assert!(matches!(twice, Err(StoreError::Conflict(_))), "{twice:?}");
    assert_eq!(
        store
            .answer(Side::Blue, IdempotencyKey(Uuid::from_u128(2)))
            .await
            .unwrap()
            .and_then(|answer| answer.body),
        Some(json!("restarted"))
    );
    let mismatched = store
        .complete_call(&CompletedCall {
            round: round_id(1),
            call: third.clone(),
            result: None,
            answer: keyed(3, "tools", json!("nothing")),
        })
        .await;
    assert!(
        matches!(mismatched, Err(StoreError::Conflict(_))),
        "{mismatched:?}"
    );
    store
        .complete_call(&CompletedCall {
            round: round_id(1),
            call: third,
            result: Some(listed.clone()),
            answer: keyed(3, "tools", json!("listed")),
        })
        .await
        .unwrap();
    assert_eq!(
        tool_calls::find_result(&pool, listed.call_id)
            .await
            .unwrap(),
        Some(listed)
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_events_of_a_round_are_its_timeline() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 2).await;
    let first = events::append(&pool, round_id(1), at("2026-12-07T14:45:01Z"), text("a"))
        .await
        .unwrap();
    events::append(&pool, round_id(2), at("2026-12-07T14:45:02Z"), text("b"))
        .await
        .unwrap();
    let third = events::append(&pool, round_id(1), at("2026-12-07T14:45:03Z"), text("c"))
        .await
        .unwrap();

    assert_eq!(
        events::list_for_round(&pool, round_id(1)).await.unwrap(),
        [first, third]
    );
    assert!(events::list_for_round(&pool, round_id(9))
        .await
        .unwrap()
        .is_empty());

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_engine_s_records_go_with_their_tournament() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    injections::insert(&pool, &injection_of(1)).await.unwrap();
    idempotency_keys::insert(
        &pool,
        Side::Blue,
        IdempotencyKey(Uuid::from_u128(5)),
        round_id(1),
        &StoredAnswer {
            request: "x".to_owned(),
            status: 200,
            body: Some(json!({})),
        },
    )
    .await
    .unwrap();

    sqlx::query("DELETE FROM tournaments WHERE id = $1")
        .bind(TOURNAMENT.0)
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(count(&pool, "SELECT count(*) FROM injections").await, 0);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM idempotency_keys").await,
        0
    );

    pool.close().await;
    test_db.drop().await;
}

// --- What the scoring decides (migration 0003) ----------------------------

#[tokio::test]
async fn the_scoring_rules_of_a_tournament_round_trip() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_tournament(&pool).await;
    assert_eq!(
        tournaments::find_scoring(&pool, TOURNAMENT).await.unwrap(),
        None
    );

    let mut rules = ScoringRules::with_thresholds(SloThresholds {
        max_error_rate: 0.02,
        max_latency_p95_ms: 250.0,
    });
    rules.table.blue.wrong_diagnosis = -20;
    assert!(tournaments::set_scoring(&pool, TOURNAMENT, &rules)
        .await
        .unwrap());

    assert_eq!(
        tournaments::find_scoring(&pool, TOURNAMENT).await.unwrap(),
        Some(rules)
    );
    let unknown = TournamentId(Uuid::from_u128(9));
    assert!(
        !tournaments::set_scoring(&pool, unknown, &ScoringRules::standard())
            .await
            .unwrap()
    );
    assert_eq!(
        tournaments::find_scoring(&pool, unknown).await.unwrap(),
        None
    );

    // Rules this version cannot read, and a value that is not an object.
    sqlx::query(r#"UPDATE tournaments SET scoring = '{"tables": {}}' WHERE id = $1"#)
        .bind(TOURNAMENT.0)
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        tournaments::find_scoring(&pool, TOURNAMENT).await,
        Err(DbError::InvalidStoredValue {
            column: "tournaments.scoring",
            ..
        })
    ));
    let not_an_object = sqlx::query("UPDATE tournaments SET scoring = '[]' WHERE id = $1")
        .bind(TOURNAMENT.0)
        .execute(&pool)
        .await;
    assert_eq!(
        violated(not_an_object.map_err(DbError::from)),
        "tournaments_scoring_check"
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn a_round_score_is_recorded_while_played_and_its_facts_with_its_end() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    // Rounds 1 and 2, in progress, each with 15 to -10.
    seed_rounds(&pool, 2).await;

    assert!(
        rounds::set_score(&pool, round_id(1), Score { red: 8, blue: -15 })
            .await
            .unwrap()
    );
    let live = rounds::find(&pool, round_id(1)).await.unwrap().unwrap();
    assert_eq!(live.score, Score { red: 8, blue: -15 });
    assert_eq!(
        rounds::tournament_score(&pool, TOURNAMENT).await.unwrap(),
        Score {
            red: 8 + 15,
            blue: -15 - 10
        }
    );
    assert_eq!(
        rounds::tournament_score(&pool, TournamentId(Uuid::from_u128(9)))
            .await
            .unwrap(),
        Score::default()
    );

    // Two actions and an observation in round 1, an action in round 2.
    for (n, round, tool) in [
        (1, 1, ToolName::Restart),
        (2, 1, ToolName::Scale),
        (3, 1, ToolName::Pods),
        (4, 2, ToolName::Restart),
    ] {
        tool_calls::insert(&pool, round_id(round), &allowed_call(n, tool))
            .await
            .unwrap();
    }

    // Nothing is decided before the end.
    assert_eq!(
        rounds::find_facts(&pool, round_id(1)).await.unwrap(),
        Some(ScoringFacts::default())
    );
    let facts = ScoringFacts {
        detected_at: Some(at("2026-12-07T14:46:01Z")),
        attack_effective: Some(true),
    };
    assert!(!rounds::record_facts(&pool, round_id(1), facts)
        .await
        .unwrap());

    // The end, as `PgGameStore::finish_round` writes it.
    let finished = round(1, Phase::Finished);
    let final_score = Score { red: 12, blue: 95 };
    assert!(rounds::finish(
        &pool,
        round_id(1),
        finished.finished_at.unwrap(),
        finished.winner,
        final_score
    )
    .await
    .unwrap());
    assert!(rounds::record_facts(&pool, round_id(1), facts)
        .await
        .unwrap());
    // Only the calls of the round are marked; an unknown id is ignored.
    let marked =
        tool_calls::mark_useless(&pool, round_id(1), &[call_id(1), call_id(4), call_id(99)])
            .await
            .unwrap();

    assert_eq!(marked, 1);
    assert_eq!(
        rounds::find_facts(&pool, round_id(1)).await.unwrap(),
        Some(facts)
    );
    assert_eq!(
        tool_calls::useless_of_round(&pool, round_id(1))
            .await
            .unwrap(),
        [call_id(1)]
    );
    assert_eq!(
        tool_calls::useless_of_round(&pool, round_id(2))
            .await
            .unwrap(),
        []
    );
    // A final score is not changed by a late live update.
    assert!(!rounds::set_score(&pool, round_id(1), Score::default())
        .await
        .unwrap());
    assert_eq!(
        rounds::tournament_score(&pool, TOURNAMENT).await.unwrap(),
        Score {
            red: 12 + 15,
            blue: 95 - 10
        }
    );
    assert_eq!(rounds::find_facts(&pool, round_id(7)).await.unwrap(), None);

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_facts_of_the_scoring_reject_impossible_values() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 1).await;
    tool_calls::insert(&pool, round_id(1), &allowed_call(1, ToolName::Pods))
        .await
        .unwrap();
    tool_calls::insert(
        &pool,
        round_id(1),
        &refused_call(2, RefusalReason::OutOfBounds),
    )
    .await
    .unwrap();

    // Only an allowed action can be useless.
    for call in [call_id(1), call_id(2)] {
        let result = tool_calls::mark_useless(&pool, round_id(1), &[call]).await;
        assert_eq!(violated(result), "tool_calls_useless_check");
    }
    // The facts of a round come with its end.
    assert_eq!(
        violated_by(
            &pool,
            "UPDATE rounds SET attack_effective = true WHERE id = $1"
        )
        .await,
        "rounds_attack_effective_check"
    );
    assert_eq!(
        violated_by(
            &pool,
            "UPDATE rounds SET detected_at = opened_at WHERE id = $1"
        )
        .await,
        "rounds_detected_at_check"
    );
    // And a detection never comes before the opening.
    let finished = round(1, Phase::Finished);
    rounds::finish(
        &pool,
        round_id(1),
        finished.finished_at.unwrap(),
        finished.winner,
        finished.score,
    )
    .await
    .unwrap();
    assert_eq!(
        violated_by(
            &pool,
            "UPDATE rounds SET detected_at = opened_at - interval '1 second' WHERE id = $1"
        )
        .await,
        "rounds_detected_at_check"
    );

    pool.close().await;
    test_db.drop().await;
}

// --- The operator's stop (migration 0005) ------------------------------------------

#[tokio::test]
async fn a_stopped_round_ends_its_tournament_in_the_same_change() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed_rounds(&pool, 2).await;
    let store = PgGameStore::new(pool.clone());
    let reason = Tournament::OPERATOR_STOP_REASON;
    let end = at("2026-12-07T14:50:00.5Z");
    let stopped = Round {
        phase: Phase::Finished,
        winner: None,
        finished_at: Some(end),
        score: Score { red: 4, blue: -10 },
        ..round(1, Phase::InProgress)
    };
    let facts = referee::engine::RoundFacts::default();

    // A round with a winner is not a stopped round: nothing changes.
    let with_winner = Round {
        winner: Some(Side::Red),
        ..stopped.clone()
    };
    let refused = store.stop_round(&with_winner, &facts, reason).await;
    assert!(
        matches!(refused, Err(StoreError::Conflict(_))),
        "{refused:?}"
    );
    assert_eq!(
        rounds::find(&pool, round_id(1))
            .await
            .unwrap()
            .unwrap()
            .phase,
        Phase::InProgress
    );
    assert_eq!(tournaments::running(&pool).await.unwrap(), [TOURNAMENT]);

    store.stop_round(&stopped, &facts, reason).await.unwrap();

    assert_eq!(
        rounds::find(&pool, round_id(1)).await.unwrap(),
        Some(stopped.clone())
    );
    assert_eq!(
        rounds::find_stopped(&pool, round_id(1)).await.unwrap(),
        Some(true)
    );
    assert_eq!(
        rounds::find_stopped(&pool, round_id(2)).await.unwrap(),
        Some(false)
    );
    assert_eq!(
        rounds::find_stopped(&pool, round_id(9)).await.unwrap(),
        None
    );
    assert!(tournaments::running(&pool).await.unwrap().is_empty());
    let (ended_at, stop_reason): (Option<Timestamp>, Option<String>) =
        sqlx::query_as("SELECT ended_at, stop_reason FROM tournaments")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(ended_at, Some(end));
    assert_eq!(stop_reason.as_deref(), Some(reason));

    // Once over, neither can be stopped again.
    let again = store.stop_round(&stopped, &facts, reason).await;
    assert!(matches!(again, Err(StoreError::Conflict(_))), "{again:?}");
    // A round being played is never marked stopped, and a stopped round
    // never gets a winner.
    assert!(!rounds::mark_stopped(&pool, round_id(2)).await.unwrap());
    let playing = sqlx::query("UPDATE rounds SET stopped = true WHERE id = $1")
        .bind(round_id(2).0)
        .execute(&pool)
        .await;
    assert_eq!(
        violated(playing.map_err(DbError::from)),
        "rounds_stopped_check"
    );
    assert_eq!(
        violated_by(&pool, "UPDATE rounds SET winner = 'blue' WHERE id = $1").await,
        "rounds_stopped_check"
    );

    pool.close().await;
    test_db.drop().await;
}

#[tokio::test]
async fn the_players_of_each_round_are_recorded_and_read_back() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    let config = TournamentConfig {
        rounds: 4,
        alternate_roles: true,
        ..TournamentConfig::default()
    };
    tournaments::insert(&pool, TOURNAMENT, &serde_json::to_value(&config).unwrap())
        .await
        .unwrap();
    let store = PgGameStore::new(pool.clone());
    store
        .open_round(&round(1, Phase::Finished), &config.players_in_round(1))
        .await
        .unwrap();
    store
        .open_round(&round(2, Phase::Finished), &config.players_in_round(2))
        .await
        .unwrap();
    // A round stored before the players were recorded.
    rounds::insert(&pool, &round(3, Phase::Open)).await.unwrap();

    let results = referee::read_api::results::results(&pool, TOURNAMENT)
        .await
        .unwrap();
    let matchup = &results.matchups[0];
    let players: Vec<Option<String>> = matchup
        .rounds
        .iter()
        .map(|summary| {
            summary
                .players
                .as_ref()
                .and_then(|players| players.red.ai())
                .map(|ai| ai.model.clone())
        })
        .collect();
    assert_eq!(
        players,
        [
            Some(TournamentConfig::DEFAULT_RED_MODEL.to_owned()),
            Some(TournamentConfig::DEFAULT_BLUE_MODEL.to_owned()),
            None
        ]
    );
    let compared = matchup.head_to_head.as_ref().unwrap();
    assert_eq!(compared.a.rounds_attacking, 1);
    assert_eq!(compared.b.rounds_attacking, 1);

    // Both columns or neither.
    let violated = violated_by(&pool, "UPDATE rounds SET red_player = NULL WHERE id = $1").await;
    assert_eq!(violated, "rounds_players_check");

    pool.close().await;
    test_db.drop().await;
}
