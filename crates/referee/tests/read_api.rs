//! The read API against a real PostgreSQL: the queries of
//! `referee::db::read_api`, the responses of `referee::read_api` and the
//! endpoints that serve them.
//!
//! Every test works in a schema of its own (see `support`). Without
//! `DATABASE_URL` they are skipped with a message, except in CI where that
//! is a failure.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::env::VarError;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use common::agent_api::IdempotencyKey;
use common::read_api::{
    Actor, AiPlayer, BluePlayer, Connection, CreditBalance, CreditBudget, RedPlayer, RoundLog,
    RoundOutcome, RoundsWon, StepDetail, Tournament, TournamentConfig, TournamentResults,
    UsageBucket, UsageBySide, UsagePeriod, UsageQuery, UsageReport, UsageSeries,
};
use common::{
    AgentText, Attack, Diagnosis, DiagnosisOutcome, EventPayload, FaultKind, GradedDiagnosis,
    LlmUsage, Phase, PhaseChange, Round, RoundId, Score, Service, Side, Timestamp, ToolCall,
    ToolCallId, ToolName, ToolResult, ToolVerdict, TournamentId,
};
use referee::bus::EventBus;
use referee::db::rounds::ScoringFacts;
use referee::db::{attacks, events, llm_calls, rounds, tool_calls, tournaments};
use referee::read_api::usage::ApiCredits;
use referee::read_api::{log, results, usage, ReadError};
use referee::scoring::ScoringRules;
use referee::{AppState, Config};
use serde_json::{json, Value};
use sqlx::types::Uuid;
use sqlx::PgPool;
use support::TestDb;
use tower::ServiceExt;

const SONNET: &str = "claude-sonnet-5-5";
const OPUS: &str = "claude-opus-5-5";
const SERIES: &str = "december-eval";

/// The justification of the attack of the round being played: it must never
/// be served.
const SECRET: &str = "The secret attack of the round being played.";

/// What Red thought before the attack of the round being played: it must
/// never be served either.
const RED_PLAN: &str = "Red's plan for round 3.";

fn at(rfc_3339: &str) -> Timestamp {
    rfc_3339.parse().unwrap()
}

/// An instant of 7 December 2026.
fn dec7(time: &str) -> Timestamp {
    at(&format!("2026-12-07T{time}Z"))
}

/// When the reports of these tests are computed.
fn now() -> Timestamp {
    dec7("15:07:00")
}

fn tournament_id(n: u128) -> TournamentId {
    TournamentId(Uuid::from_u128(
        0x0193_a0c2_0000_0000_0000_0000_0000_0000 + n,
    ))
}

fn round_id(n: u128) -> RoundId {
    RoundId(Uuid::from_u128(
        0x0193_a0c2_0000_0000_0001_0000_0000_0000 + n,
    ))
}

fn call_id(n: u128) -> ToolCallId {
    ToolCallId(Uuid::from_u128(
        0x0193_a0c2_0000_0000_0002_0000_0000_0000 + n,
    ))
}

/// Red AI on Sonnet against Blue AI on Opus, on the API credits. Scored.
fn ai_tournament() -> Tournament {
    Tournament::new(
        tournament_id(1),
        TournamentConfig {
            name: Some("Red AI vs Blue AI".to_owned()),
            series: Some(SERIES.to_owned()),
            ..TournamentConfig::new(
                RedPlayer::Ai(AiPlayer::new(SONNET)),
                BluePlayer::Ai(AiPlayer::new(OPUS)),
            )
        },
        dec7("14:40:00"),
        None,
        None,
    )
}

/// Red AI on a `claude -p` session against the runbook, in the same series:
/// its calls use no credits. Finished.
fn runbook_tournament() -> Tournament {
    Tournament::new(
        tournament_id(2),
        TournamentConfig {
            series: Some(SERIES.to_owned()),
            ..TournamentConfig::new(
                RedPlayer::Ai(AiPlayer {
                    model: SONNET.to_owned(),
                    connection: Connection::ClaudeCodeSession,
                }),
                BluePlayer::Runbook,
            )
        },
        dec7("13:00:00"),
        Some(dec7("13:20:00")),
        None,
    )
}

/// A tournament of November, alone, whose round ends in December.
fn november_tournament() -> Tournament {
    Tournament::new(
        tournament_id(3),
        TournamentConfig::default(),
        at("2026-11-30T23:00:00Z"),
        Some(at("2026-12-01T00:10:00Z")),
        None,
    )
}

fn attack(target: Service, justification: &str) -> Attack {
    Attack {
        kind: FaultKind::PacketLoss,
        target,
        intensity: Some(30),
        justification: justification.to_owned(),
        second: None,
    }
}

fn usage(round: RoundId, side: Side, model: &str, tokens: u64) -> LlmUsage {
    LlmUsage {
        round_id: round,
        side,
        model: model.to_owned(),
        input_tokens: tokens / 2,
        output_tokens: tokens / 4,
        cache_creation_input_tokens: tokens / 8,
        cache_read_input_tokens: tokens - tokens / 2 - tokens / 4 - tokens / 8,
        duration_ms: 1000,
        cost_micro_usd: tokens * 10,
    }
}

/// Builds the record of the tests the way the engine, the tools and the
/// usage endpoint write it: the rows, and the events of the stream.
struct Seed<'a> {
    pool: &'a PgPool,
    /// The tool calls stored so far, which numbers their ids.
    calls: u128,
    /// The diagnoses of the current round.
    attempts: u8,
    /// The model calls stored so far, which numbers their keys.
    usages: u128,
}

impl<'a> Seed<'a> {
    fn new(pool: &'a PgPool) -> Self {
        Self {
            pool,
            calls: 0,
            attempts: 0,
            usages: 0,
        }
    }

    /// A tournament, with the standard scoring rules when `scored`.
    async fn tournament(&self, tournament: &Tournament, scored: bool) {
        tournaments::create(self.pool, tournament).await.unwrap();
        if scored {
            tournaments::set_scoring(self.pool, tournament.id, &ScoringRules::standard())
                .await
                .unwrap();
        }
    }

    async fn event(&self, round: RoundId, at: Timestamp, payload: EventPayload) {
        events::append(self.pool, round, at, payload).await.unwrap();
    }

    /// Opens round `number` of `tournament` at `opened_at`.
    async fn open(
        &mut self,
        id: RoundId,
        tournament: TournamentId,
        number: u32,
        opened_at: Timestamp,
    ) {
        let round = Round {
            id,
            tournament_id: tournament,
            number,
            phase: Phase::Open,
            score: Score::default(),
            winner: None,
            opened_at,
            finished_at: None,
        };
        rounds::insert(self.pool, &round).await.unwrap();
        self.event(id, opened_at, EventPayload::RoundOpened(round))
            .await;
        self.attempts = 0;
    }

    /// Reasoning of an agent.
    async fn text(&self, round: RoundId, at: Timestamp, side: Side, text: &str) {
        let text = AgentText {
            side,
            text: text.to_owned(),
        };
        self.event(round, at, EventPayload::AgentText(text)).await;
    }

    /// Red's attack, applied at `at`: the answer sheet and the two events.
    async fn attack(&self, round: RoundId, at: Timestamp, attack: Attack) {
        attacks::insert(self.pool, round, &attack).await.unwrap();
        rounds::set_phase(self.pool, round, Phase::InProgress, at)
            .await
            .unwrap();
        self.event(round, at, EventPayload::RedAttack(attack)).await;
        self.event(
            round,
            at,
            EventPayload::RoundPhase(PhaseChange {
                phase: Phase::InProgress,
            }),
        )
        .await;
    }

    /// An allowed call of Blue at `at` and its result: the row and the two
    /// events.
    async fn blue_call(
        &mut self,
        round: RoundId,
        at: Timestamp,
        tool: ToolName,
        args: Value,
        graded: Option<GradedDiagnosis>,
    ) -> ToolCallId {
        self.calls += 1;
        let call = ToolCall {
            id: call_id(self.calls),
            side: Side::Blue,
            tool,
            args: args.as_object().cloned().unwrap(),
            verdict: ToolVerdict::Allowed,
        };
        let result = ToolResult {
            call_id: call.id,
            output: "done".to_owned(),
            is_error: false,
            diagnosis: graded,
        };
        tool_calls::insert(self.pool, round, &call).await.unwrap();
        tool_calls::record_result(self.pool, &result).await.unwrap();
        self.event(round, at, EventPayload::ToolCall(call.clone()))
            .await;
        self.event(round, at, EventPayload::ToolResult(result))
            .await;
        call.id
    }

    /// A graded diagnosis of Blue at `at`.
    async fn diagnosis(
        &mut self,
        round: RoundId,
        at: Timestamp,
        service: Service,
        kind: FaultKind,
        outcome: DiagnosisOutcome,
    ) {
        self.attempts += 1;
        let graded = GradedDiagnosis {
            diagnosis: Diagnosis { service, kind },
            outcome,
            attempt: self.attempts,
            attempts_left: 3 - self.attempts,
        };
        self.blue_call(
            round,
            at,
            ToolName::Declare,
            json!({ "service": service, "kind": kind }),
            Some(graded),
        )
        .await;
    }

    /// Ends a round at `at` with what the scoring decided: the row, the
    /// facts and the two events.
    async fn finish(
        &self,
        round: RoundId,
        at: Timestamp,
        winner: Option<Side>,
        facts: ScoringFacts,
        useless: &[ToolCallId],
    ) {
        rounds::finish(self.pool, round, at, winner, Score { red: 5, blue: 7 })
            .await
            .unwrap();
        rounds::record_facts(self.pool, round, facts).await.unwrap();
        tool_calls::mark_useless(self.pool, round, useless)
            .await
            .unwrap();
        let finished = rounds::find(self.pool, round).await.unwrap().unwrap();
        self.event(
            round,
            at,
            EventPayload::RoundPhase(PhaseChange {
                phase: Phase::Finished,
            }),
        )
        .await;
        self.event(round, at, EventPayload::RoundFinished(finished))
            .await;
    }

    /// One model call, received at `at`: its row, under the key the agent
    /// reported it with, and its `llm.usage` event.
    async fn call(&mut self, usage: &LlmUsage, at: Timestamp) {
        self.usages += 1;
        let key = IdempotencyKey(Uuid::from_u128(
            0x0193_a0c2_0000_0000_0003_0000_0000_0000 + self.usages,
        ));
        llm_calls::insert(self.pool, key, usage, at).await.unwrap();
        self.event(usage.round_id, at, EventPayload::LlmUsage(usage.clone()))
            .await;
    }
}

fn facts(detected_at: Option<Timestamp>) -> ScoringFacts {
    ScoringFacts {
        detected_at,
        attack_effective: Some(true),
    }
}

/// The record of the tests, as of 15:07 on 7 December 2026:
///
/// - a tournament of November whose round got one call on 1 December;
/// - the runbook tournament of the series (13:00, finished): one round lost
///   by Blue;
/// - the AI tournament of the series (14:40, scored): round 1 recovered,
///   round 2 lost after a useless restart, round 3 being played with its
///   attack applied and a `partial` diagnosis that names the attacked
///   service.
async fn seed(pool: &PgPool) {
    let mut seed = Seed::new(pool);
    let (ai, runbook, november) = (ai_tournament(), runbook_tournament(), november_tournament());
    seed.tournament(&november, false).await;
    seed.tournament(&runbook, false).await;
    seed.tournament(&ai, true).await;

    let n1 = round_id(31);
    seed.open(n1, november.id, 1, at("2026-11-30T23:55:00Z"))
        .await;
    seed.attack(
        n1,
        at("2026-11-30T23:56:00Z"),
        attack(Service::Tasks, "Nov."),
    )
    .await;
    seed.call(
        &usage(n1, Side::Blue, OPUS, 700),
        at("2026-11-30T23:58:00Z"),
    )
    .await;
    seed.call(
        &usage(n1, Side::Blue, OPUS, 800),
        at("2026-12-01T00:02:00Z"),
    )
    .await;
    seed.finish(
        n1,
        at("2026-12-01T00:05:00Z"),
        Some(Side::Red),
        facts(None),
        &[],
    )
    .await;

    let q1 = round_id(21);
    seed.open(q1, runbook.id, 1, dec7("13:05:00")).await;
    seed.call(&usage(q1, Side::Red, SONNET, 500), dec7("13:05:30"))
        .await;
    seed.attack(q1, dec7("13:06:00"), attack(Service::Gateway, "Runbook."))
        .await;
    seed.finish(q1, dec7("13:15:00"), Some(Side::Red), facts(None), &[])
        .await;

    let (r1, r2, r3) = (round_id(11), round_id(12), round_id(13));
    seed.open(r1, ai.id, 1, dec7("14:45:00")).await;
    seed.call(&usage(r1, Side::Red, SONNET, 100), dec7("14:45:30"))
        .await;
    seed.attack(r1, dec7("14:46:00"), attack(Service::Tasks, "Round 1."))
        .await;
    seed.call(&usage(r1, Side::Blue, OPUS, 1000), dec7("14:46:30"))
        .await;
    seed.call(&usage(r1, Side::Blue, OPUS, 2000), dec7("14:47:10"))
        .await;
    seed.diagnosis(
        r1,
        dec7("14:47:20"),
        Service::Tasks,
        FaultKind::PacketLoss,
        DiagnosisOutcome::Correct,
    )
    .await;
    seed.finish(
        r1,
        dec7("14:50:00"),
        Some(Side::Blue),
        facts(Some(dec7("14:47:20"))),
        &[],
    )
    .await;

    seed.open(r2, ai.id, 2, dec7("14:52:00")).await;
    seed.attack(r2, dec7("14:52:04"), attack(Service::Notifier, "Round 2."))
        .await;
    seed.call(&usage(r2, Side::Red, SONNET, 200), dec7("14:52:30"))
        .await;
    seed.text(r2, dec7("14:52:50"), Side::Blue, "I restart tasks.")
        .await;
    let restart = seed
        .blue_call(
            r2,
            dec7("14:53:00"),
            ToolName::Restart,
            json!({ "service": "tasks" }),
            None,
        )
        .await;
    seed.call(&usage(r2, Side::Blue, OPUS, 3000), dec7("14:54:00"))
        .await;
    seed.diagnosis(
        r2,
        dec7("14:54:10"),
        Service::Notifier,
        FaultKind::NetworkLatency,
        DiagnosisOutcome::Partial,
    )
    .await;
    seed.diagnosis(
        r2,
        dec7("14:55:00"),
        Service::Gateway,
        FaultKind::CpuStress,
        DiagnosisOutcome::Wrong,
    )
    .await;
    // The bus holds Red's reasoning until the end of the round, then stores
    // it dated when it was written.
    seed.text(r2, dec7("14:52:02"), Side::Red, "Aim between two services.")
        .await;
    seed.finish(
        r2,
        dec7("14:58:04"),
        Some(Side::Red),
        facts(Some(dec7("14:54:10"))),
        &[restart],
    )
    .await;

    seed.open(r3, ai.id, 3, dec7("15:05:00")).await;
    seed.call(&usage(r3, Side::Red, SONNET, 300), dec7("15:05:10"))
        .await;
    // The bus would hold it until the end of the round: stored anyway, it
    // must not be served.
    seed.text(r3, dec7("15:05:20"), Side::Red, RED_PLAN).await;
    seed.attack(r3, dec7("15:05:30"), attack(Service::Notifier, SECRET))
        .await;
    seed.diagnosis(
        r3,
        dec7("15:06:00"),
        Service::Notifier,
        FaultKind::NetworkLatency,
        DiagnosisOutcome::Partial,
    )
    .await;
    seed.call(&usage(r3, Side::Blue, OPUS, 4000), dec7("15:06:40"))
        .await;
}

/// Nothing of the answer sheet of the round being played is in `json`.
fn assert_secret_kept(json: &str) {
    assert!(!json.contains(SECRET), "the attack of round 3 is served");
    assert!(
        !json.contains(RED_PLAN),
        "Red's reasoning of round 3 is served"
    );
}

/// The invariants of the contract every report keeps.
fn assert_consistent(report: &UsageReport) {
    let UsageReport { totals, series, .. } = report;

    let mut sum = totals.red;
    sum.merge(&totals.blue);
    assert_eq!(totals.total, sum, "total is red plus blue");

    let red: u64 = series.points.iter().map(|point| point.red_tokens).sum();
    let blue: u64 = series.points.iter().map(|point| point.blue_tokens).sum();
    assert_eq!(red, totals.red.total_tokens, "the series adds up");
    assert_eq!(blue, totals.blue.total_tokens, "the series adds up");
    assert!(series.points.len() as u64 <= UsageSeries::MAX_POINTS);
    assert_eq!(
        series.bucket_ms.is_some(),
        series.bucket == UsageBucket::Time
    );

    let mut by_model = UsageBySide::default();
    for model in &report.by_model {
        by_model.merge(&model.usage);
    }
    assert_eq!(&by_model, totals, "the models add up to the totals");

    assert!(report.recent_calls.len() <= UsageReport::MAX_RECENT_CALLS);
    assert!(report
        .recent_calls
        .windows(2)
        .all(|pair| pair[0].seq > pair[1].seq));
    assert!(report
        .recent_calls
        .iter()
        .all(|call| Some(call.seq) <= report.last_seq));
    assert!(report.rounds.iter().all(|round| round.keeps_the_secret()));
    assert_secret_kept(&serde_json::to_string(report).unwrap());
}

/// The usage of the calls of `tokens`, by side, as `usage` writes them.
fn tokens(red: &[u64], blue: &[u64]) -> (u64, u64) {
    (red.iter().sum(), blue.iter().sum())
}

// --- GET /api/usage --------------------------------------------------------

#[tokio::test]
async fn the_report_of_the_month_counts_the_calls_received_in_it() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;

    let report = usage::report(&pool, UsageQuery::latest(UsagePeriod::Month), now(), None)
        .await
        .unwrap();

    assert_consistent(&report);
    assert_eq!(report.period, UsagePeriod::Month);
    assert_eq!(report.generated_at, now());
    // The latest tournament created in the month.
    assert_eq!(report.tournament, Some(ai_tournament()));
    assert_eq!(report.tournament_count, 2);
    // The rounds opened in December: three of the AI tournament, one of the
    // runbook; the November round is not one of them.
    assert_eq!(report.round_count, 4);

    // Every call received in December, the one of 1 December included.
    let (red, blue) = tokens(&[100, 200, 300, 500], &[1000, 2000, 3000, 4000, 800]);
    assert_eq!(report.totals.red.total_tokens, red);
    assert_eq!(report.totals.blue.total_tokens, blue);
    assert_eq!(report.totals.total.calls, 9);
    assert_eq!(report.overview.month, report.totals.total);
    assert_eq!(
        report.overview.tournament.unwrap().total_tokens,
        100 + 200 + 300 + 1000 + 2000 + 3000 + 4000
    );
    assert_eq!(report.overview.round.unwrap().total_tokens, 300 + 4000);

    // One point per day, from the 1st to the 7th.
    assert_eq!(report.series.bucket, UsageBucket::Day);
    assert_eq!(report.series.points.len(), 7);
    assert_eq!(report.series.points[0].start, at("2026-12-01T00:00:00Z"));
    assert_eq!(report.series.points[0].blue_tokens, 800);
    assert_eq!(report.series.points[6].start, at("2026-12-07T00:00:00Z"));
    assert!(report.series.points[1..6]
        .iter()
        .all(|point| point.red_tokens + point.blue_tokens == 0));

    // Opus first: it answered the most tokens.
    let models: Vec<&str> = report.by_model.iter().map(|m| m.model.as_str()).collect();
    assert_eq!(models, [OPUS, SONNET]);

    // Credits: the calls of sides played on the API credits; the runbook
    // tournament's Red plays on a `claude -p` session.
    assert_eq!(report.budget.period_start, at("2026-12-01T00:00:00Z"));
    assert_eq!(report.budget.period_end, at("2027-01-01T00:00:00Z"));
    assert_eq!(
        report.budget.used_micro_usd,
        10 * (100 + 200 + 300 + 1000 + 2000 + 3000 + 4000 + 800)
    );
    assert_eq!(report.budget.included_micro_usd, None);
    assert!(report.budget.projected_micro_usd.unwrap() > report.budget.used_micro_usd);

    // Blue's efficiency over the rounds opened in December that count:
    // rounds 1 and 2 of the AI tournament for Opus; the runbook round
    // counts for no model, but in the card.
    assert_eq!(report.blue_efficiency.len(), 1);
    let opus = &report.blue_efficiency[0];
    assert_eq!(
        (opus.model.as_str(), opus.rounds, opus.resolved),
        (OPUS, 2, 1)
    );
    assert_eq!(opus.tokens, 1000 + 2000 + 3000);
    assert_eq!(opus.tokens_per_resolved_round, Some(6000));
    assert_eq!(report.blue_tokens_per_resolved_round, Some(6000));

    // The calls received in December, newest first.
    assert_eq!(report.recent_calls.len(), 9);
    assert_eq!(report.recent_calls[0].at, dec7("15:06:40"));
    assert_eq!(report.recent_calls[8].at, at("2026-12-01T00:02:00Z"));
    assert_eq!(report.last_seq, events::newest_seq(&pool).await.unwrap());

    // The rounds of the tournament in scope.
    let numbers: Vec<u32> = report.rounds.iter().map(|r| r.round.number).collect();
    assert_eq!(numbers, [1, 2, 3]);

    test_db.drop().await;
}

#[tokio::test]
async fn the_report_of_a_tournament_summarises_its_rounds_and_keeps_the_secret() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;

    for query in [
        UsageQuery::latest(UsagePeriod::Tournament),
        UsageQuery::tournament(tournament_id(1)),
    ] {
        let report = usage::report(&pool, query, now(), None).await.unwrap();

        assert_consistent(&report);
        assert_eq!(report.tournament, Some(ai_tournament()));
        assert_eq!((report.tournament_count, report.round_count), (1, 3));
        let (red, blue) = tokens(&[100, 200, 300], &[1000, 2000, 3000, 4000]);
        assert_eq!(report.totals.red.total_tokens, red);
        assert_eq!(report.totals.blue.total_tokens, blue);
        assert_eq!(report.overview.tournament, Some(report.totals.total));

        // One point per round.
        assert_eq!(report.series.bucket, UsageBucket::Round);
        let points: Vec<(Option<u32>, u64, u64)> = report
            .series
            .points
            .iter()
            .map(|point| (point.round_number, point.red_tokens, point.blue_tokens))
            .collect();
        assert_eq!(
            points,
            [
                (Some(1), 100, 3000),
                (Some(2), 200, 3000),
                (Some(3), 300, 4000)
            ]
        );
        assert_eq!(report.series.points[2].start, dec7("15:05:00"));

        // Round 1 recovered four minutes after the attack, round 2 was
        // lost after a useless restart, round 3 is being played and shows
        // nothing of Red but its live values.
        let [won, lost, running] = &report.rounds[..] else {
            panic!("three rounds: {:?}", report.rounds);
        };
        assert_eq!(won.outcome, Some(RoundOutcome::Recovered));
        assert_eq!(won.attack.as_ref().unwrap().justification, "Round 1.");
        assert_eq!(won.recovery_ms, Some(4 * 60 * 1000));
        assert_eq!(won.detection_ms, Some(80_000));
        assert_eq!(won.attack_effective, Some(true));
        assert_eq!(won.usage.blue.total_tokens, 3000);
        assert_eq!(lost.outcome, Some(RoundOutcome::InProgressTimedOut));
        assert_eq!(lost.recovery_ms, None);
        assert_eq!(lost.detection_ms, Some(126_000));
        assert_eq!(lost.useless_actions, 1);
        let grades: Vec<DiagnosisOutcome> =
            lost.diagnoses.iter().map(|graded| graded.outcome).collect();
        assert_eq!(grades, [DiagnosisOutcome::Partial, DiagnosisOutcome::Wrong]);
        assert_eq!(running.round.phase, Phase::InProgress);
        assert_eq!(running.outcome, None);
        assert_eq!(running.attack, None);
        assert_eq!(running.attack_effective, None);
        // Live: the `partial` diagnosis named the attacked service 30 s
        // after the attack.
        assert_eq!(running.detection_ms, Some(30_000));
        assert_eq!(running.useless_actions, 0);
        assert_eq!(running.diagnoses.len(), 1);
        assert_eq!(running.usage.total.total_tokens, 4300);

        assert_eq!(report.blue_efficiency.len(), 1);
        assert_eq!(report.blue_efficiency[0].rounds, 2);
        assert_eq!(report.blue_tokens_per_resolved_round, Some(6000));
        assert_eq!(report.recent_calls.len(), 7);
        assert!(report
            .recent_calls
            .iter()
            .all(|call| [round_id(11), round_id(12), round_id(13)].contains(&call.usage.round_id)));
    }

    test_db.drop().await;
}

#[tokio::test]
async fn the_report_of_a_round_has_a_point_per_slice_of_the_round() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;

    let report = usage::report(&pool, UsageQuery::round(round_id(12)), now(), None)
        .await
        .unwrap();

    assert_consistent(&report);
    assert_eq!(report.tournament, Some(ai_tournament()));
    assert_eq!((report.tournament_count, report.round_count), (1, 1));
    assert_eq!(report.totals.total.total_tokens, 200 + 3000);
    assert_eq!(report.overview.round, Some(report.totals.total));
    assert_eq!(report.rounds.len(), 1);
    assert_eq!(
        report.rounds[0].attack.as_ref().unwrap().justification,
        "Round 2."
    );

    // Ten-second slices from 14:52:00 to the slice of the end, 14:58:04.
    assert_eq!(report.series.bucket_ms, Some(10_000));
    assert_eq!(report.series.points.len(), 37);
    assert_eq!(report.series.points[3].red_tokens, 200);
    assert_eq!(report.series.points[12].blue_tokens, 3000);
    assert_eq!(report.series.points[36].start, dec7("14:58:00"));

    // The round counts for Opus; it was lost.
    assert_eq!(report.blue_efficiency.len(), 1);
    assert_eq!(report.blue_efficiency[0].rounds, 1);
    assert_eq!(report.blue_efficiency[0].tokens_per_resolved_round, None);
    assert_eq!(report.blue_tokens_per_resolved_round, None);

    test_db.drop().await;
}

#[tokio::test]
async fn the_report_of_the_round_being_played_shows_nothing_of_red() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;

    // The latest round opened: round 3, being played.
    let report = usage::report(&pool, UsageQuery::latest(UsagePeriod::Round), now(), None)
        .await
        .unwrap();

    assert_consistent(&report);
    assert_eq!(report.rounds.len(), 1);
    let round = &report.rounds[0];
    assert_eq!(round.round.id, round_id(13));
    assert_eq!(round.attack, None);
    assert_eq!(round.outcome, None);
    assert_eq!(round.attack_effective, None);
    assert_eq!(round.detection_ms, Some(30_000));
    // From the opening to the slice of `now`, two minutes later.
    assert_eq!(report.series.points.len(), 13);
    assert_eq!(report.series.points[1].red_tokens, 300);
    assert_eq!(report.series.points[10].blue_tokens, 4000);
    // The round does not count yet, but Blue's model is listed.
    assert_eq!(report.blue_efficiency.len(), 1);
    assert_eq!(report.blue_efficiency[0].rounds, 0);

    test_db.drop().await;
}

#[tokio::test]
async fn an_id_that_names_nothing_is_reported() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;

    let round = usage::report(&pool, UsageQuery::round(round_id(99)), now(), None).await;
    let tournament = usage::report(
        &pool,
        UsageQuery::tournament(tournament_id(99)),
        now(),
        None,
    )
    .await;
    let results = results::results(&pool, tournament_id(99)).await;
    let log = log::log(&pool, round_id(99)).await;

    assert!(matches!(round, Err(ReadError::RoundNotFound(id)) if id == round_id(99)));
    assert!(
        matches!(tournament, Err(ReadError::TournamentNotFound(id)) if id == tournament_id(99))
    );
    assert!(matches!(results, Err(ReadError::TournamentNotFound(id)) if id == tournament_id(99)));
    assert!(matches!(log, Err(ReadError::RoundNotFound(id)) if id == round_id(99)));

    test_db.drop().await;
}

#[tokio::test]
async fn before_anything_is_played_the_reports_are_empty() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };

    for period in [
        UsagePeriod::Round,
        UsagePeriod::Tournament,
        UsagePeriod::Month,
    ] {
        let report = usage::report(&pool, UsageQuery::latest(period), now(), None)
            .await
            .unwrap();

        assert_consistent(&report);
        assert_eq!(report.tournament, None, "{period:?}");
        assert_eq!((report.tournament_count, report.round_count), (0, 0));
        assert_eq!(report.totals, UsageBySide::default());
        assert_eq!(report.last_seq, None);
        assert!(report.by_model.is_empty() && report.blue_efficiency.is_empty());
        assert!(report.recent_calls.is_empty() && report.rounds.is_empty());
        assert_eq!(report.overview.round, None);
        assert_eq!(report.overview.tournament, None);
        assert_eq!(report.budget.used_micro_usd, 0);
        assert_eq!(report.budget.projected_micro_usd, Some(0));
        assert_eq!(report.budget.balance, None);
    }
    let month = usage::report(&pool, UsageQuery::latest(UsagePeriod::Month), now(), None)
        .await
        .unwrap();
    assert_eq!(month.series.points.len(), 7);

    // Prepaid credits with nothing played: all of them are left.
    let credited = usage::report(
        &pool,
        UsageQuery::latest(UsagePeriod::Month),
        now(),
        Some(credits(dec7("14:40:00"))),
    )
    .await
    .unwrap();
    let balance = credited.budget.balance.unwrap();
    assert_eq!(
        (balance.used_micro_usd, balance.left_micro_usd),
        (0, 1_000_000)
    );
    assert_eq!(balance.rounds_finished, 0);
    assert_eq!(balance.rounds_left, None);

    test_db.drop().await;
}

// --- The prepaid credits of GET /api/usage -----------------------------------

/// One dollar of prepaid credits, from `since`.
fn credits(since: Timestamp) -> ApiCredits {
    ApiCredits {
        amount_micro_usd: 1_000_000,
        since,
    }
}

#[tokio::test]
async fn the_balance_counts_the_calls_on_the_api_credits_since_they_start() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;
    let since = at("2026-11-30T00:00:00Z");

    let without = usage::report(&pool, UsageQuery::latest(UsagePeriod::Month), now(), None)
        .await
        .unwrap();
    let report = usage::report(
        &pool,
        UsageQuery::latest(UsagePeriod::Month),
        now(),
        Some(credits(since)),
    )
    .await
    .unwrap();

    assert_consistent(&report);
    let balance = report.budget.balance.unwrap();
    assert_eq!(balance.since, since);
    assert_eq!(balance.amount_micro_usd, 1_000_000);
    // Every call since the end of November from a side on the API credits:
    // the November round, across the month, and the three rounds of the AI
    // tournament. Not the runbook tournament's Red, on a `claude -p`
    // session.
    let used = 10 * (700 + 800 + 100 + 1000 + 2000 + 200 + 3000 + 300 + 4000);
    assert_eq!(balance.used_micro_usd, used);
    assert_eq!(balance.left_micro_usd, 1_000_000 - used);
    assert_eq!(
        balance.used_per_day_micro_usd,
        CreditBalance::per_day(used, since, now())
    );
    // The finished rounds with calls on the credits: November's and rounds 1
    // and 2. Not round 3, being played; not the runbook round, which used
    // no credits and does not lower the average.
    let finished = 10 * ((700 + 800) + (100 + 1000 + 2000) + (200 + 3000));
    assert_eq!(balance.rounds_finished, 3);
    assert_eq!(balance.used_per_round_micro_usd, Some(finished / 3));
    assert_eq!(balance.rounds_left, Some((1_000_000 - used) * 3 / finished));
    // The month is the one of the report without credits.
    assert_eq!(
        CreditBudget {
            balance: None,
            ..report.budget
        },
        without.budget
    );

    // The same balance whatever the period.
    for query in [
        UsageQuery::round(round_id(12)),
        UsageQuery::tournament(tournament_id(2)),
    ] {
        let other = usage::report(&pool, query, now(), Some(credits(since)))
            .await
            .unwrap();
        assert_eq!(other.budget, report.budget, "{query:?}");
    }

    test_db.drop().await;
}

#[tokio::test]
async fn the_balance_leaves_out_the_calls_before_the_credits_start() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;
    // The instant of Blue's first call of round 1, which counts; Red's call
    // of 14:45:30 does not.
    let since = dec7("14:46:30");

    let report = usage::report(
        &pool,
        UsageQuery::latest(UsagePeriod::Tournament),
        now(),
        Some(credits(since)),
    )
    .await
    .unwrap();

    let balance = report.budget.balance.unwrap();
    let used = 10 * (1000 + 2000 + 200 + 3000 + 300 + 4000);
    assert_eq!(balance.used_micro_usd, used);
    // Rounds 1 and 2, with what they used since then.
    let finished = 10 * ((1000 + 2000) + (200 + 3000));
    assert_eq!(balance.rounds_finished, 2);
    assert_eq!(balance.used_per_round_micro_usd, Some(finished / 2));
    assert_eq!(balance.rounds_left, Some((1_000_000 - used) * 2 / finished));

    // Credits that start after the report: nothing used yet, no pace.
    let ahead = usage::report(
        &pool,
        UsageQuery::latest(UsagePeriod::Month),
        now(),
        Some(credits(at("2026-12-08T00:00:00Z"))),
    )
    .await
    .unwrap()
    .budget
    .balance
    .unwrap();
    assert_eq!((ahead.used_micro_usd, ahead.left_micro_usd), (0, 1_000_000));
    assert_eq!(ahead.used_per_day_micro_usd, None);
    assert_eq!(ahead.rounds_finished, 0);
    assert_eq!(ahead.used_per_round_micro_usd, None);
    assert_eq!(ahead.rounds_left, None);

    test_db.drop().await;
}

// --- GET /api/tournaments/{id}/results --------------------------------------

#[tokio::test]
async fn the_results_hold_every_matchup_of_the_series_oldest_first() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;

    let results = results::results(&pool, tournament_id(1)).await.unwrap();

    assert_eq!(results.tournament_id, tournament_id(1));
    let ids: Vec<TournamentId> = results
        .matchups
        .iter()
        .map(|matchup| matchup.tournament.id)
        .collect();
    assert_eq!(ids, [tournament_id(2), tournament_id(1)]);
    // Asked for by the other tournament of the series: the same matchups.
    let other = results::results(&pool, tournament_id(2)).await.unwrap();
    assert_eq!(other.tournament_id, tournament_id(2));
    assert_eq!(other.matchups, results.matchups);
    // A tournament without a series is alone.
    let alone = results::results(&pool, tournament_id(3)).await.unwrap();
    assert_eq!(alone.matchups.len(), 1);
    assert_eq!(alone.matchups[0].tournament, november_tournament());

    let ai = results.requested().unwrap();
    assert_eq!(ai.tournament, ai_tournament());
    assert_eq!(ai.rounds_finished, 2);
    assert_eq!(
        ai.rounds_won,
        RoundsWon {
            red: 1,
            blue: 1,
            none: 0
        }
    );
    // The running round counts in the score, at its live score.
    assert_eq!(ai.score, Score { red: 10, blue: 14 });
    // The statistics count the two finished rounds, from the stored facts.
    assert_eq!(ai.overall.rounds, 2);
    assert_eq!(ai.overall.resolved, 1);
    assert_eq!(ai.overall.detected, 2);
    assert_eq!(ai.overall.detection_median_ms, Some(103_000));
    assert_eq!(ai.overall.diagnosed, 1);
    assert_eq!(ai.overall.recovery_median_ms, Some(240_000));
    assert_eq!(ai.overall.useless_actions, 1);
    assert_eq!(ai.overall.blue_tokens_per_resolved_round, Some(6000));
    assert_eq!(ai.by_fault.len(), 8);
    assert_eq!(ai.fault(FaultKind::PacketLoss).unwrap().rounds, 2);
    assert_eq!(ai.red.attacks_by_target.len(), 2);
    assert_eq!(ai.red.favourite_target, Some(Service::Tasks));
    assert_eq!(ai.red.ineffective_attacks, 0);
    assert_eq!(ai.rounds.len(), 3);
    assert_eq!(ai.rounds[2].attack, None);
    assert_eq!(ai.rounds[2].detection_ms, Some(30_000));
    assert!(ai.rounds.iter().all(|round| round.keeps_the_secret()));

    let runbook = results.matchup(tournament_id(2)).unwrap();
    assert_eq!(runbook.rounds_finished, 1);
    assert_eq!(runbook.overall.rounds, 1);
    assert_eq!(runbook.overall.resolved, 0);
    assert_eq!(runbook.overall.detected, 0);

    assert_secret_kept(&serde_json::to_string(&results).unwrap());

    test_db.drop().await;
}

// --- GET /api/rounds/{id}/log ------------------------------------------------

#[tokio::test]
async fn the_log_of_a_finished_round_holds_both_sides_and_the_stored_facts() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;

    let log = log::log(&pool, round_id(12)).await.unwrap();

    assert!(log.keeps_the_secret());
    assert_eq!(log.max_round_duration_ms, 600_000);
    assert_eq!(log.analysis, None);
    assert_eq!(log.summary.outcome, Some(RoundOutcome::InProgressTimedOut));
    assert_eq!(
        log.summary.attack.as_ref().unwrap().justification,
        "Round 2."
    );
    assert_eq!(log.summary.detection_ms, Some(126_000));
    assert_eq!(log.summary.useless_actions, 1);

    let actors: Vec<Actor> = log.steps.iter().map(|step| step.actor).collect();
    assert_eq!(
        actors,
        [
            Actor::Red,
            Actor::Blue,
            Actor::Blue,
            Actor::Blue,
            Actor::Referee
        ]
    );
    assert_eq!(log.steps[0].reasoning, "Aim between two services.");
    assert_eq!(log.steps[0].offset_ms, 4000);
    assert_eq!(log.steps[1].reasoning, "I restart tasks.");
    assert!(matches!(
        log.steps[1].detail,
        StepDetail::ToolCall { useless: true, .. }
    ));
    assert!(matches!(
        log.steps[2].detail,
        StepDetail::ToolCall { useless: false, .. }
    ));
    assert_eq!(
        log.steps[4].detail,
        StepDetail::Finished {
            outcome: RoundOutcome::InProgressTimedOut
        }
    );
    // The final step carries the final score.
    assert_eq!(log.steps[4].score, Score { red: 5, blue: 7 });
    assert_eq!(log.steps[4].offset_ms, 364_000);

    test_db.drop().await;
}

#[tokio::test]
async fn the_log_of_the_round_being_played_holds_blue_s_steps_only() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;

    let log = log::log(&pool, round_id(13)).await.unwrap();

    assert!(log.keeps_the_secret());
    assert_eq!(log.summary.attack, None);
    assert_eq!(log.summary.outcome, None);
    assert_eq!(log.analysis, None);
    // The live detection, scored from the events of the round.
    assert_eq!(log.summary.detection_ms, Some(30_000));
    assert_eq!(log.steps.len(), 1);
    assert_eq!(log.steps[0].actor, Actor::Blue);
    assert_eq!(log.steps[0].offset_ms, 60_000);
    assert_secret_kept(&serde_json::to_string(&log).unwrap());

    test_db.drop().await;
}

// --- The endpoints, served on the database ----------------------------------

/// The application on `test_db`, the way `main` serves it.
async fn app(test_db: &TestDb, pool: &PgPool) -> axum::Router {
    app_with(test_db, pool, &[]).await
}

/// [`app`], configured with the variables of `vars` besides `DATABASE_URL`.
async fn app_with(test_db: &TestDb, pool: &PgPool, vars: &[(&str, &str)]) -> axum::Router {
    let url = test_db.url().to_owned();
    let config = Config::from_lookup(|name| match name {
        "DATABASE_URL" => Ok(url.clone()),
        _ => vars
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
            .ok_or(VarError::NotPresent),
    })
    .unwrap();
    let events = EventBus::in_memory().0;
    let engine = support::idle_engine(events.clone()).await;
    referee::app(AppState::new(config, pool.clone(), events, engine))
}

async fn get(app: axum::Router, path: &str) -> (StatusCode, Value) {
    let request = Request::builder().uri(path).body(Body::empty()).unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn the_endpoints_serve_the_responses_and_their_errors() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;

    let (status, body) = get(
        app(&test_db, &pool).await,
        &format!(
            "/api/usage?period=tournament&tournament_id={}",
            tournament_id(1)
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let report: UsageReport = serde_json::from_value(body).unwrap();
    assert_eq!(report.tournament, Some(ai_tournament()));
    assert_eq!(report.round_count, 3);

    let (status, body) = get(
        app(&test_db, &pool).await,
        &format!("/api/tournaments/{}/results", tournament_id(1)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_secret_kept(&body.to_string());
    let results: TournamentResults = serde_json::from_value(body).unwrap();
    assert_eq!(results.matchups.len(), 2);

    for round in [round_id(12), round_id(13)] {
        let (status, body) = get(
            app(&test_db, &pool).await,
            &format!("/api/rounds/{round}/log"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_secret_kept(&body.to_string());
        let log: RoundLog = serde_json::from_value(body).unwrap();
        assert!(log.keeps_the_secret());
    }

    for (path, code) in [
        (
            format!("/api/usage?period=round&round_id={}", round_id(99)),
            "round_not_found",
        ),
        (
            format!(
                "/api/usage?period=tournament&tournament_id={}",
                tournament_id(99)
            ),
            "tournament_not_found",
        ),
        (
            format!("/api/tournaments/{}/results", tournament_id(99)),
            "tournament_not_found",
        ),
        (
            format!("/api/rounds/{}/log", round_id(99)),
            "round_not_found",
        ),
    ] {
        let (status, body) = get(app(&test_db, &pool).await, &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(body["error"]["code"], code, "{path}");
    }

    let (status, body) = get(app(&test_db, &pool).await, "/api/usage?period=month").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["period"], "month");
    // Without the variables of the prepaid credits, the month alone.
    assert_eq!(body["budget"]["balance"], Value::Null);

    test_db.drop().await;
}

#[tokio::test]
async fn the_usage_endpoint_serves_the_balance_of_the_configured_credits() {
    let Some((test_db, pool)) = TestDb::migrated().await else {
        return;
    };
    seed(&pool).await;
    let configured = app_with(
        &test_db,
        &pool,
        &[
            ("API_CREDITS_USD", "1"),
            ("API_CREDITS_SINCE", "2026-11-30T00:00:00Z"),
        ],
    )
    .await;

    let (status, body) = get(configured, "/api/usage?period=round").await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let report: UsageReport = serde_json::from_value(body).unwrap();
    let balance = report.budget.balance.unwrap();
    // Read on the referee's clock: what depends on it is the pace only.
    let used = 10 * (700 + 800 + 100 + 1000 + 2000 + 200 + 3000 + 300 + 4000);
    assert_eq!(balance.since, at("2026-11-30T00:00:00Z"));
    assert_eq!(balance.amount_micro_usd, 1_000_000);
    assert_eq!(balance.used_micro_usd, used);
    assert_eq!(balance.left_micro_usd, 1_000_000 - used);
    assert_eq!(balance.rounds_finished, 3);
    assert!(balance.used_per_day_micro_usd.is_some());

    test_db.drop().await;
}
