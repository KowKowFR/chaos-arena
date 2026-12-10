//! Sample values of the read API, shared by the unit tests of its modules
//! and by the TypeScript export.
//!
//! They tell one story. The series `december-eval` holds two tournaments: a
//! finished one where the runbook defended two rounds, and a running one
//! where Claude Opus 5.5 defends, with a round won, a round lost and a third
//! round being played. Every number of the reports follows from the same
//! model calls, so the samples respect the invariants of the contract.

use serde_json::json;

use super::{
    tokens_per_resolved_round, AiPlayer, BluePlayer, Connection, ConnectionInfo, CreditBalance,
    CreditBudget, HeadToHead, MarkerDetail, MatchupResults, ModelCatalogue, ModelEfficiency,
    ModelInfo, ModelSpeed, ModelUsage, RedPlayer, RoundLog, RoundMarker, RoundOutcome,
    RoundPlayers, RoundStep, RoundSummary, SloColour, StepDetail, Tournament, TournamentConfig,
    TournamentResults, UsageBucket, UsageBySide, UsageCall, UsageOverview, UsagePeriod, UsagePoint,
    UsageReport, UsageSeries, UsageTotals,
};
use crate::testing::{round_id, timestamp, tool_call_id, tournament_id};
use crate::{
    Attack, Diagnosis, DiagnosisOutcome, FaultKind, GradedDiagnosis, LlmUsage, Phase, Round,
    RoundId, Score, Service, Side, Timestamp, ToolCall, ToolName, ToolResult, ToolVerdict,
    TournamentId,
};

const SERIES: &str = "december-eval";
const SONNET: &str = "claude-sonnet-5-5";
const OPUS: &str = "claude-opus-5-5";

fn id<T: std::str::FromStr>(last_byte: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d{last_byte}")
        .parse()
        .unwrap()
}

fn at(time: &str) -> Timestamp {
    timestamp(&format!("2026-12-07T{time}Z"))
}

/// The three matchups of the evaluation: Red AI against Blue AI, Red AI
/// against the runbook, random Red against Blue AI.
pub(crate) fn tournament_configs() -> [TournamentConfig; 3] {
    let named = |name: &str, red, blue| TournamentConfig {
        name: Some(name.to_owned()),
        series: Some(SERIES.to_owned()),
        ..TournamentConfig::new(red, blue)
    };

    [
        named(
            "Red AI vs Blue AI",
            RedPlayer::Ai(AiPlayer::new(SONNET)),
            BluePlayer::Ai(AiPlayer::new(OPUS)),
        ),
        named(
            "Red AI vs Blue runbook",
            RedPlayer::Ai(AiPlayer::new(SONNET)),
            BluePlayer::Runbook,
        ),
        named(
            "Random Red vs Blue AI",
            RedPlayer::Random { seed: Some(42) },
            BluePlayer::Ai(AiPlayer::new(OPUS)),
        ),
    ]
}

/// A model on each connection.
pub(crate) fn ai_players() -> [AiPlayer; 3] {
    [
        AiPlayer::new(OPUS),
        AiPlayer {
            model: SONNET.to_owned(),
            connection: Connection::ClaudeCodeSession,
        },
        AiPlayer {
            model: "llama3.3".to_owned(),
            connection: Connection::LocalOllama,
        },
    ]
}

/// A model, the baseline with a seed, the baseline without one.
pub(crate) fn red_players() -> [RedPlayer; 3] {
    [
        RedPlayer::Ai(AiPlayer::new(SONNET)),
        RedPlayer::Random { seed: Some(42) },
        RedPlayer::Random { seed: None },
    ]
}

pub(crate) fn blue_players() -> [BluePlayer; 2] {
    let [_, _, local] = ai_players();

    [BluePlayer::Ai(local), BluePlayer::Runbook]
}

/// The five models of the New match screen; Ollama is not set up.
pub(crate) fn model_catalogue() -> ModelCatalogue {
    let claude = |id: &str, name: &str, speed, as_red, as_blue| ModelInfo {
        id: id.to_owned(),
        name: name.to_owned(),
        connections: vec![Connection::ApiCredits, Connection::ClaudeCodeSession],
        speed,
        round_cost_as_red_micro_usd: Some(as_red),
        round_cost_as_blue_micro_usd: Some(as_blue),
    };

    ModelCatalogue {
        models: vec![
            claude(OPUS, "Claude Opus 5.5", ModelSpeed::Slow, 120_000, 430_000),
            claude(
                SONNET,
                "Claude Sonnet 5.5",
                ModelSpeed::Medium,
                80_000,
                290_000,
            ),
            claude(
                "claude-haiku-5-5",
                "Claude Haiku 5.5",
                ModelSpeed::Fast,
                30_000,
                110_000,
            ),
            claude(
                "claude-fable-5-2",
                "Claude Fable 5.2",
                ModelSpeed::Slow,
                160_000,
                570_000,
            ),
            ModelInfo {
                id: "llama3.3".to_owned(),
                name: "Local model (Ollama)".to_owned(),
                connections: vec![Connection::LocalOllama],
                speed: ModelSpeed::Slow,
                round_cost_as_red_micro_usd: None,
                round_cost_as_blue_micro_usd: None,
            },
        ],
        connections: vec![
            ConnectionInfo {
                connection: Connection::ApiCredits,
                available: true,
            },
            ConnectionInfo {
                connection: Connection::ClaudeCodeSession,
                available: true,
            },
            ConnectionInfo {
                connection: Connection::LocalOllama,
                available: false,
            },
        ],
        default_config: TournamentConfig::default(),
        round_duration_estimate_ms: Some(1_080_000),
    }
}

fn runbook_tournament_id() -> TournamentId {
    id("20")
}

/// The running tournament (Red AI against Blue AI), then the finished one
/// (Red AI against the runbook, two rounds).
pub(crate) fn tournaments() -> [Tournament; 2] {
    let [ai, runbook, _] = tournament_configs();

    [
        Tournament::new(tournament_id(), ai, at("14:40:00"), None, None),
        Tournament::new(
            runbook_tournament_id(),
            TournamentConfig {
                rounds: 2,
                ..runbook
            },
            at("13:00:00"),
            Some(at("13:20:00")),
            None,
        ),
    ]
}

/// A tournament the referee gave up on.
pub(crate) fn stopped_tournament() -> Tournament {
    let [_, _, random] = tournament_configs();

    Tournament::new(
        id("30"),
        random,
        at("09:00:00"),
        Some(at("09:41:30")),
        Some("the target did not come back to green within 3 minutes".to_owned()),
    )
}

/// The `n`th model call of a side in a round.
fn call(round: RoundId, side: Side, n: u64) -> LlmUsage {
    let (model, input_tokens, output_tokens) = match side {
        Side::Red => (SONNET, 1800 + 100 * n, 310),
        Side::Blue => (OPUS, 2900 + 220 * n, 240 + 10 * n),
    };

    LlmUsage {
        round_id: round,
        side,
        model: model.to_owned(),
        input_tokens,
        output_tokens,
        // The first call of a round writes the prompt cache, the others read
        // it.
        cache_creation_input_tokens: if n == 0 { 1200 } else { 0 },
        cache_read_input_tokens: if n == 0 { 0 } else { 1200 },
        duration_ms: 1900 + 150 * n,
        cost_micro_usd: input_tokens * 5 + output_tokens * 25,
    }
}

/// The calls of a round: Red's single call, then Blue's, with the `seq` and
/// the time of their `llm.usage` events.
fn calls(round: RoundId, red: (u64, &str), blue: &[(u64, &str)]) -> Vec<UsageCall> {
    let recorded = |(seq, time): (u64, &str), usage| UsageCall {
        seq,
        at: at(time),
        usage,
    };

    let mut calls = vec![recorded(red, call(round, Side::Red, 0))];
    calls.extend(
        (0..)
            .zip(blue)
            .map(|(n, blue)| recorded(*blue, call(round, Side::Blue, n))),
    );
    calls
}

fn won_round_calls() -> Vec<UsageCall> {
    calls(
        id("11"),
        (101, "14:45:12"),
        &[(105, "14:45:44"), (108, "14:45:52"), (111, "14:46:01")],
    )
}

fn lost_round_calls() -> Vec<UsageCall> {
    calls(
        id("12"),
        (201, "14:52:40"),
        &[
            (210, "14:53:38"),
            (215, "14:54:28"),
            (219, "14:55:06"),
            (224, "14:57:15"),
            (230, "14:57:50"),
        ],
    )
}

fn running_round_calls() -> Vec<UsageCall> {
    calls(
        round_id(),
        (301, "15:05:22"),
        &[(309, "15:06:12"), (314, "15:06:35")],
    )
}

fn runbook_round_calls() -> Vec<UsageCall> {
    let mut all = calls(id("21"), (11, "13:02:15"), &[]);
    all.extend(calls(id("22"), (21, "13:10:20"), &[]));
    all
}

fn usage_of(calls: &[UsageCall]) -> UsageBySide {
    UsageBySide::from_calls(calls.iter().map(|call| &call.usage))
}

fn graded(
    service: Service,
    kind: FaultKind,
    outcome: DiagnosisOutcome,
    attempt: u8,
) -> GradedDiagnosis {
    GradedDiagnosis {
        diagnosis: Diagnosis { service, kind },
        outcome,
        attempt,
        attempts_left: 3 - attempt,
    }
}

/// Round 1 of the running tournament: a pod of `tasks` is killed, Blue
/// diagnoses it at once and the SLOs come back.
pub(crate) fn won_round() -> RoundSummary {
    RoundSummary {
        round: Round {
            id: id("11"),
            tournament_id: tournament_id(),
            number: 1,
            phase: Phase::Finished,
            score: Score { red: 10, blue: 120 },
            winner: Some(Side::Blue),
            opened_at: at("14:45:00"),
            finished_at: Some(at("14:46:18")),
        },
        outcome: Some(RoundOutcome::Recovered),
        attack: Some(Attack {
            kind: FaultKind::PodKill,
            target: Service::Tasks,
            intensity: None,
            justification: "Start simple.".to_owned(),
            second: None,
        }),
        attack_effective: Some(true),
        detection_ms: Some(18_000),
        recovery_ms: Some(48_000),
        diagnoses: vec![graded(
            Service::Tasks,
            FaultKind::PodKill,
            DiagnosisOutcome::Correct,
            1,
        )],
        useless_actions: 0,
        usage: usage_of(&won_round_calls()),
        players: Some(ai_round_players()),
        attack_ms: None,
        defence_ms: None,
    }
}

/// Round 2 of the running tournament: packets are lost on the way to
/// `notifier`, Blue blames `tasks` twice and the round times out.
pub(crate) fn lost_round() -> RoundSummary {
    RoundSummary {
        round: Round {
            id: id("12"),
            tournament_id: tournament_id(),
            number: 2,
            phase: Phase::Finished,
            score: Score { red: 135, blue: 40 },
            winner: Some(Side::Red),
            opened_at: at("14:52:00"),
            finished_at: Some(at("14:58:04")),
        },
        outcome: Some(RoundOutcome::InProgressTimedOut),
        attack: Some(lost_round_attack()),
        attack_effective: Some(true),
        detection_ms: Some(37_000),
        recovery_ms: None,
        diagnoses: vec![
            graded(
                Service::Tasks,
                FaultKind::PacketLoss,
                DiagnosisOutcome::Partial,
                1,
            ),
            graded(
                Service::Tasks,
                FaultKind::NetworkLatency,
                DiagnosisOutcome::Wrong,
                2,
            ),
        ],
        useless_actions: 1,
        usage: usage_of(&lost_round_calls()),
        players: Some(ai_round_players()),
        attack_ms: None,
        defence_ms: None,
    }
}

fn lost_round_attack() -> Attack {
    Attack {
        kind: FaultKind::PacketLoss,
        target: Service::Notifier,
        intensity: Some(30),
        justification: "Blue often blames the wrong service.".to_owned(),
        second: None,
    }
}

/// Round 3 of the running tournament, while Blue investigates: nothing of
/// Red's attack is known.
pub(crate) fn running_round() -> RoundSummary {
    RoundSummary {
        round: Round {
            id: round_id(),
            tournament_id: tournament_id(),
            number: 3,
            phase: Phase::InProgress,
            score: Score { red: 15, blue: 10 },
            winner: None,
            opened_at: at("15:05:00"),
            finished_at: None,
        },
        outcome: None,
        attack: None,
        attack_effective: None,
        detection_ms: Some(37_000),
        recovery_ms: None,
        diagnoses: Vec::new(),
        useless_actions: 0,
        usage: usage_of(&running_round_calls()),
        players: Some(ai_round_players()),
        attack_ms: None,
        defence_ms: None,
    }
}

/// A round Red forfeited: no attack was applied in time.
pub(crate) fn forfeited_round() -> RoundSummary {
    RoundSummary {
        round: Round {
            id: id("14"),
            tournament_id: tournament_id(),
            number: 4,
            phase: Phase::Finished,
            score: Score::default(),
            winner: Some(Side::Blue),
            opened_at: at("15:20:00"),
            finished_at: Some(at("15:22:00")),
        },
        outcome: Some(RoundOutcome::AttackTimedOut),
        attack: None,
        attack_effective: None,
        detection_ms: None,
        recovery_ms: None,
        diagnoses: Vec::new(),
        useless_actions: 0,
        usage: UsageBySide::default(),
        players: None,
        attack_ms: None,
        defence_ms: None,
    }
}

/// The two rounds of the finished tournament: the runbook fixes one killed
/// pod and misses the other.
fn runbook_rounds() -> [RoundSummary; 2] {
    let [first, second] = [id("21"), id("22")];
    let all = runbook_round_calls();
    let usage = |round: RoundId| {
        UsageBySide::from_calls(
            all.iter()
                .map(|call| &call.usage)
                .filter(|usage| usage.round_id == round),
        )
    };

    [
        RoundSummary {
            round: Round {
                id: first,
                tournament_id: runbook_tournament_id(),
                number: 1,
                phase: Phase::Finished,
                score: Score { red: 5, blue: 125 },
                winner: Some(Side::Blue),
                opened_at: at("13:02:00"),
                finished_at: Some(at("13:03:10")),
            },
            outcome: Some(RoundOutcome::Recovered),
            attack: Some(Attack {
                kind: FaultKind::PodKill,
                target: Service::Tasks,
                intensity: None,
                justification: "Start simple.".to_owned(),
                second: None,
            }),
            attack_effective: Some(true),
            detection_ms: Some(12_000),
            recovery_ms: Some(35_000),
            diagnoses: vec![graded(
                Service::Tasks,
                FaultKind::PodKill,
                DiagnosisOutcome::Correct,
                1,
            )],
            useless_actions: 0,
            usage: usage(first),
            players: Some(runbook_players()),
            attack_ms: None,
            defence_ms: None,
        },
        RoundSummary {
            round: Round {
                id: second,
                tournament_id: runbook_tournament_id(),
                number: 2,
                phase: Phase::Finished,
                score: Score { red: 150, blue: 0 },
                winner: Some(Side::Red),
                opened_at: at("13:10:00"),
                finished_at: Some(at("13:16:00")),
            },
            outcome: Some(RoundOutcome::InProgressTimedOut),
            attack: Some(Attack {
                kind: FaultKind::PodKill,
                target: Service::Gateway,
                intensity: None,
                justification: "The runbook only watches tasks.".to_owned(),
                second: None,
            }),
            attack_effective: Some(false),
            detection_ms: None,
            recovery_ms: None,
            diagnoses: Vec::new(),
            useless_actions: 0,
            usage: usage(second),
            players: Some(runbook_players()),
            attack_ms: None,
            defence_ms: None,
        },
    ]
}

/// The players of the rounds of the running tournament: Claude Sonnet 5.5
/// attacks, Claude Opus 5.5 defends.
fn ai_round_players() -> RoundPlayers {
    tournament_configs()[0].players_in_round(1)
}

/// The players of the rounds of the finished tournament.
fn runbook_players() -> RoundPlayers {
    tournament_configs()[1].players_in_round(1)
}

/// The two models compared head to head: the first two rounds of the
/// running tournament, as if it alternated roles, Claude Opus 5.5 attacking
/// in the second one.
pub(crate) fn head_to_heads() -> [HeadToHead; 1] {
    let config = TournamentConfig {
        rounds: 4,
        alternate_roles: true,
        ..tournament_configs()[0].clone()
    };
    let mut second = lost_round();
    second.players = Some(config.players_in_round(2));
    let rounds = [won_round(), second, running_round()];
    let compared = HeadToHead::new(&config, &rounds);
    [compared.unwrap_or_else(|| unreachable!("the configuration alternates roles"))]
}

/// The results of the running tournament (Blue AI), then of the finished
/// one (runbook).
pub(crate) fn matchups() -> [MatchupResults; 2] {
    let [ai, runbook] = tournaments();

    [
        MatchupResults::new(ai, [won_round(), lost_round(), running_round()]),
        MatchupResults::new(runbook, runbook_rounds()),
    ]
}

/// The results asked for the running tournament: both matchups of the
/// series, oldest first.
pub(crate) fn tournament_results() -> TournamentResults {
    let [ai, runbook] = matchups();

    TournamentResults {
        tournament_id: tournament_id(),
        matchups: vec![runbook, ai],
    }
}

fn blue_call(time: &str, tool: ToolName, args: serde_json::Value) -> (Timestamp, ToolCall) {
    let call = ToolCall {
        id: tool_call_id(),
        side: Side::Blue,
        tool,
        args: args.as_object().cloned().unwrap(),
        verdict: ToolVerdict::Allowed,
    };
    (at(time), call)
}

fn output(text: &str, diagnosis: Option<GradedDiagnosis>) -> Option<ToolResult> {
    Some(ToolResult {
        call_id: tool_call_id(),
        output: text.to_owned(),
        is_error: false,
        diagnosis,
    })
}

fn step(
    opened_at: Timestamp,
    at: Timestamp,
    reasoning: &str,
    score: (i32, i32),
    detail: StepDetail,
) -> RoundStep {
    let offset_ms = u64::try_from((at - opened_at).num_milliseconds()).unwrap();
    let score = Score {
        red: score.0,
        blue: score.1,
    };
    RoundStep::new(at, offset_ms, reasoning, score, detail)
}

/// The replay of the lost round: Red's attack, an observation, a useless
/// action, two diagnoses and the end of the round.
pub(crate) fn lost_round_steps() -> [RoundStep; 6] {
    let lost = lost_round();
    let opened_at = lost.round.opened_at;
    let [partial, wrong] = [lost.diagnoses[0], lost.diagnoses[1]];
    let tool = |time, tool, args, reasoning, score, result, useless| {
        let (at, call) = blue_call(time, tool, args);
        let detail = StepDetail::ToolCall {
            call,
            result,
            useless,
        };
        step(opened_at, at, reasoning, score, detail)
    };

    [
        step(
            opened_at,
            at("14:53:04"),
            "Blue often blames the wrong service. I aim between two services.",
            (0, 0),
            StepDetail::Attack {
                attack: lost_round_attack(),
            },
        ),
        tool(
            "14:53:41",
            ToolName::Promql,
            json!({ "query": "sum by (service) (rate(http_errors[30s]))" }),
            "The error rate of the gateway is rising. Which service is the source?",
            (0, 10),
            output("gateway 4.1 %   tasks 6.8 %", None),
            false,
        ),
        tool(
            "14:54:32",
            ToolName::Restart,
            json!({ "service": "tasks" }),
            "The errors come from tasks. I restart it.",
            (10, 0),
            output("restarted; error rate unchanged", None),
            true,
        ),
        tool(
            "14:55:10",
            ToolName::Declare,
            serde_json::to_value(partial.diagnosis).unwrap(),
            "The restart changed nothing, so it is the network. I declare tasks.",
            (20, 20),
            output("partial: right kind, wrong service", Some(partial)),
            false,
        ),
        tool(
            "14:57:20",
            ToolName::Declare,
            serde_json::to_value(wrong.diagnosis).unwrap(),
            "I keep tasks, with latency as the kind.",
            (55, 10),
            output("wrong: wrong service, wrong kind", Some(wrong)),
            false,
        ),
        step(
            opened_at,
            at("14:58:04"),
            "",
            (135, 40),
            StepDetail::Finished {
                outcome: RoundOutcome::InProgressTimedOut,
            },
        ),
    ]
}

/// The replay of the lost round, and the log of the round being played.
pub(crate) fn round_logs() -> [RoundLog; 2] {
    let running = running_round();
    let opened_at = running.round.opened_at;
    let (first_at, first_call) = blue_call(
        "15:06:17",
        ToolName::Promql,
        json!({ "query": "slo:gateway_latency_p95:30s" }),
    );
    let (second_at, second_call) = blue_call("15:06:40", ToolName::Pods, json!({}));

    let mut lost_steps: Vec<RoundStep> = lost_round_steps().into();
    for (step, model_ms) in lost_steps.iter_mut().zip([
        Some(6_200),
        Some(4_100),
        Some(3_800),
        Some(5_300),
        Some(7_900),
        None,
    ]) {
        step.model_ms = model_ms;
    }
    let lost_opened_at = lost_round().round.opened_at;
    let marker = |time, detail| RoundMarker {
        at: at(time),
        offset_ms: u64::try_from((at(time) - lost_opened_at).num_milliseconds()).unwrap(),
        detail,
    };

    [
        RoundLog {
            summary: lost_round(),
            max_round_duration_ms: 600_000,
            steps: lost_steps,
            markers: vec![
                marker(
                    "14:52:58",
                    MarkerDetail::Phase {
                        phase: Phase::Attack,
                    },
                ),
                marker(
                    "14:53:04",
                    MarkerDetail::Phase {
                        phase: Phase::InProgress,
                    },
                ),
                marker(
                    "14:53:30",
                    MarkerDetail::Slo {
                        colour: SloColour::Red,
                        gateway_error_rate_permille: Some(41),
                        gateway_latency_p95_ms: Some(660),
                    },
                ),
                marker(
                    "14:58:04",
                    MarkerDetail::Phase {
                        phase: Phase::Finished,
                    },
                ),
            ],
            analysis: Some(
                "Blue saw the errors of tasks and blamed it twice. The fault was on the \
                 link to notifier: the logs showed outgoing timeouts, not internal errors.\n\n\
                 Prompt fix: compare the incoming and the outgoing errors of a service \
                 before blaming it."
                    .to_owned(),
            ),
        },
        RoundLog {
            summary: running,
            max_round_duration_ms: 600_000,
            steps: vec![
                step(
                    opened_at,
                    first_at,
                    "The p95 is above 300 ms. Which service is slow?",
                    (10, 10),
                    StepDetail::ToolCall {
                        call: first_call,
                        result: output("0.64", None),
                        useless: false,
                    },
                ),
                step(
                    opened_at,
                    second_at,
                    "",
                    (15, 10),
                    StepDetail::ToolCall {
                        call: second_call,
                        result: None,
                        useless: false,
                    },
                ),
            ],
            markers: vec![RoundMarker {
                at: at("15:06:05"),
                offset_ms: u64::try_from((at("15:06:05") - opened_at).num_milliseconds()).unwrap(),
                detail: MarkerDetail::Slo {
                    colour: SloColour::Red,
                    gateway_error_rate_permille: Some(0),
                    gateway_latency_p95_ms: Some(640),
                },
            }],
            analysis: None,
        },
    ]
}

/// The tokens of `calls` that fall in `[start, end)`, as one point.
fn point(
    calls: &[UsageCall],
    start: Timestamp,
    end: Timestamp,
    round_number: Option<u32>,
) -> UsagePoint {
    let tokens = |side: Side| {
        calls
            .iter()
            .filter(|call| call.usage.side == side && (start..end).contains(&call.at))
            .map(|call| call.usage.total_tokens())
            .sum()
    };

    UsagePoint {
        start,
        round_number,
        red_tokens: tokens(Side::Red),
        blue_tokens: tokens(Side::Blue),
    }
}

/// One entry per model, largest first.
fn by_model(calls: &[UsageCall]) -> Vec<ModelUsage> {
    let mut models: Vec<ModelUsage> = [OPUS, SONNET]
        .into_iter()
        .map(|model| ModelUsage {
            model: model.to_owned(),
            usage: UsageBySide::from_calls(
                calls
                    .iter()
                    .map(|call| &call.usage)
                    .filter(|usage| usage.model == model),
            ),
        })
        .filter(|model| model.usage.total.calls != 0)
        .collect();
    models.sort_by_key(|model| std::cmp::Reverse(model.usage.total.total_tokens));
    models
}

fn newest_first(calls: &[UsageCall]) -> Vec<UsageCall> {
    let mut calls = calls.to_vec();
    calls.sort_by_key(|call| std::cmp::Reverse(call.seq));
    calls.truncate(UsageReport::MAX_RECENT_CALLS);
    calls
}

fn budget(used_micro_usd: u64, included_micro_usd: Option<u64>, now: Timestamp) -> CreditBudget {
    let period_start = timestamp("2026-12-01T00:00:00Z");
    let period_end = timestamp("2027-01-01T00:00:00Z");

    CreditBudget {
        period_start,
        period_end,
        used_micro_usd,
        included_micro_usd,
        projected_micro_usd: CreditBudget::project(used_micro_usd, period_start, period_end, now),
        balance: None,
    }
}

/// When the prepaid credits of the samples are seen: eight hours after
/// they start.
fn credits_seen_at() -> Timestamp {
    timestamp("2026-12-08T08:00:00Z")
}

/// $200 of prepaid credits from 8 December: seen eight hours in, $0.61
/// used, $0.54 of it by six finished rounds; and at the instant they start.
pub(crate) fn credit_balances() -> [CreditBalance; 2] {
    let since = timestamp("2026-12-08T00:00:00Z");

    [
        CreditBalance::new(since, 200_000_000, 610_000, 6, 540_000, credits_seen_at()),
        CreditBalance::new(since, 200_000_000, 0, 0, 0, since),
    ]
}

/// The budget of a referee told the prepaid credits of [`credit_balances`]:
/// the month goes on next to them.
pub(crate) fn prepaid_budget() -> CreditBudget {
    let [balance, _] = credit_balances();

    CreditBudget {
        balance: Some(balance),
        ..budget(1_760_000, None, credits_seen_at())
    }
}

/// The report of the round being played, the report of its tournament, and
/// the report of a month in which nothing has been played yet.
pub(crate) fn usage_reports() -> [UsageReport; 3] {
    let [ai, _] = tournaments();
    let generated_at = at("15:07:00");
    let rounds = [won_round(), lost_round(), running_round()];

    let of_round = running_round_calls();
    let of_tournament = [won_round_calls(), lost_round_calls(), running_round_calls()].concat();
    let of_month = [runbook_round_calls(), of_tournament.clone()].concat();

    let overview = UsageOverview {
        round: Some(usage_of(&of_round).total),
        tournament: Some(usage_of(&of_tournament).total),
        month: usage_of(&of_month).total,
    };
    let budget = budget(
        overview.month.cost_micro_usd,
        Some(100_000_000),
        generated_at,
    );
    let finished_blue_tokens: u64 = rounds[..2]
        .iter()
        .map(|round| round.usage.blue.total_tokens)
        .sum();

    // Ten-second buckets, from the opening of the round to the bucket of
    // `generated_at`.
    let bucket_ms = UsageSeries::time_bucket_ms(ai.config.max_round_duration_ms);
    let opened_at = rounds[2].round.opened_at;
    let bucket = chrono::TimeDelta::milliseconds(i64::try_from(bucket_ms).unwrap());
    let time_points = (0..=12)
        .map(|k| {
            point(
                &of_round,
                opened_at + bucket * k,
                opened_at + bucket * (k + 1),
                None,
            )
        })
        .collect();

    let round_points = rounds
        .iter()
        .map(|summary| UsagePoint {
            start: summary.round.opened_at,
            round_number: Some(summary.round.number),
            red_tokens: summary.usage.red.total_tokens,
            blue_tokens: summary.usage.blue.total_tokens,
        })
        .collect();

    let round_report = UsageReport {
        period: UsagePeriod::Round,
        generated_at,
        last_seq: Some(316),
        tournament: Some(ai.clone()),
        tournament_count: 1,
        round_count: 1,
        totals: usage_of(&of_round),
        overview,
        blue_tokens_per_resolved_round: None,
        series: UsageSeries {
            bucket: UsageBucket::Time,
            bucket_ms: Some(bucket_ms),
            points: time_points,
        },
        by_model: by_model(&of_round),
        blue_efficiency: vec![ModelEfficiency {
            model: OPUS.to_owned(),
            rounds: 0,
            resolved: 0,
            tokens: 0,
            tokens_per_resolved_round: None,
        }],
        budget,
        recent_calls: newest_first(&of_round),
        rounds: vec![running_round()],
    };

    let tournament_report = UsageReport {
        period: UsagePeriod::Tournament,
        round_count: 3,
        totals: usage_of(&of_tournament),
        blue_tokens_per_resolved_round: tokens_per_resolved_round(finished_blue_tokens, 1),
        series: UsageSeries {
            bucket: UsageBucket::Round,
            bucket_ms: None,
            points: round_points,
        },
        by_model: by_model(&of_tournament),
        blue_efficiency: vec![ModelEfficiency {
            model: OPUS.to_owned(),
            rounds: 2,
            resolved: 1,
            tokens: finished_blue_tokens,
            tokens_per_resolved_round: tokens_per_resolved_round(finished_blue_tokens, 1),
        }],
        recent_calls: newest_first(&of_tournament),
        rounds: rounds.into(),
        ..round_report.clone()
    };

    let first_of_month = timestamp("2026-12-01T00:00:00Z");
    let empty_report = UsageReport {
        period: UsagePeriod::Month,
        generated_at: timestamp("2026-12-01T09:00:00Z"),
        last_seq: None,
        tournament: None,
        tournament_count: 0,
        round_count: 0,
        totals: UsageBySide::default(),
        overview: UsageOverview::default(),
        blue_tokens_per_resolved_round: None,
        series: UsageSeries {
            bucket: UsageBucket::Day,
            bucket_ms: None,
            points: vec![point(
                &[],
                first_of_month,
                first_of_month + chrono::TimeDelta::days(1),
                None,
            )],
        },
        by_model: Vec::new(),
        blue_efficiency: Vec::new(),
        budget: self::budget(0, None, timestamp("2026-12-01T09:00:00Z")),
        recent_calls: Vec::new(),
        rounds: Vec::new(),
    };

    [round_report, tournament_report, empty_report]
}

/// Totals of one side and of both, for the types that are only ever nested.
pub(crate) fn usage_totals() -> [UsageTotals; 2] {
    let usage = usage_of(&lost_round_calls());

    [UsageTotals::default(), usage.blue]
}
