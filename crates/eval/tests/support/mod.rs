//! Test support shared by the unit tests of the library (which include this
//! file as `crate::testing`) and by the integration tests: a temporary
//! directory and sample values of the read API.
//!
//! The samples of `common::read_api` are private to that crate, so the ones
//! here are built with its public constructors: every derived number comes
//! from the shared functions, as in a response of the referee.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::TimeDelta;

use common::read_api::{
    AiPlayer, BluePlayer, Connection, ConnectionInfo, CreditBudget, MatchupResults, ModelCatalogue,
    ModelInfo, ModelSpeed, RedPlayer, RoundOutcome, RoundSummary, Tournament, TournamentConfig,
    TournamentResults, UsageBucket, UsageBySide, UsageOverview, UsagePeriod, UsageReport,
    UsageSeries, UsageTotals,
};
use common::{
    Attack, Diagnosis, DiagnosisOutcome, FaultKind, GradedDiagnosis, Phase, Round, RoundId, Score,
    Service, Side, Timestamp, TournamentId,
};

pub const SERIES: &str = "december-eval";
pub const SONNET: &str = "claude-sonnet-5-5";
pub const OPUS: &str = "claude-opus-5-5";

/// A directory of its own under the system's temporary directory, removed
/// when the value is dropped.
#[derive(Debug)]
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);

        let unique = format!(
            "arena-eval-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `2026-12-07T<time>Z`.
pub fn at(time: &str) -> Timestamp {
    format!("2026-12-07T{time}Z").parse().unwrap()
}

/// The id of tournament number `n`.
pub fn tournament_id(n: u8) -> TournamentId {
    format!("0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c{n:02x}00")
        .parse()
        .unwrap()
}

/// The id of round `number` of `tournament`.
pub fn round_id(tournament: TournamentId, number: u32) -> RoundId {
    let prefix = &tournament.to_string()[..34];
    format!("{prefix}{number:02x}").parse().unwrap()
}

fn named(name: &str, red: RedPlayer, blue: BluePlayer) -> TournamentConfig {
    TournamentConfig {
        name: Some(name.to_owned()),
        series: Some(SERIES.to_owned()),
        ..TournamentConfig::new(red, blue)
    }
}

/// Red AI against Blue AI.
pub fn ai_vs_ai() -> TournamentConfig {
    named(
        "Red AI vs Blue AI",
        RedPlayer::Ai(AiPlayer::new(SONNET)),
        BluePlayer::Ai(AiPlayer::new(OPUS)),
    )
}

/// Red AI against the runbook.
pub fn ai_vs_runbook() -> TournamentConfig {
    named(
        "Red AI vs Blue runbook",
        RedPlayer::Ai(AiPlayer::new(SONNET)),
        BluePlayer::Runbook,
    )
}

/// Random Red against Blue AI.
pub fn random_vs_ai() -> TournamentConfig {
    named(
        "Random Red vs Blue AI",
        RedPlayer::Random { seed: Some(42) },
        BluePlayer::Ai(AiPlayer::new(OPUS)),
    )
}

/// The TOML of a configuration, with every field written.
pub fn toml_of(config: &TournamentConfig) -> String {
    let text = |value: &Option<String>, key: &str| {
        value
            .as_ref()
            .map(|value| format!("{key} = \"{value}\"\n"))
            .unwrap_or_default()
    };
    let ai = |player: &AiPlayer| {
        format!(
            "{{ kind = \"ai\", model = \"{}\", connection = \"{}\" }}",
            player.model, player.connection
        )
    };
    let red = match &config.red {
        RedPlayer::Ai(player) => ai(player),
        RedPlayer::Random { seed: Some(seed) } => format!("{{ kind = \"random\", seed = {seed} }}"),
        RedPlayer::Random { seed: None } => "{ kind = \"random\" }".to_owned(),
    };
    let blue = match &config.blue {
        BluePlayer::Ai(player) => ai(player),
        BluePlayer::Runbook => "{ kind = \"runbook\" }".to_owned(),
    };
    let faults: Vec<String> = config
        .faults
        .iter()
        .map(|kind| format!("\"{kind}\""))
        .collect();

    format!(
        "{}{}red = {red}\nblue = {blue}\nrounds = {}\nmax_round_duration_ms = {}\n\
         blue_budget = {{ tool_calls = {}, actions = {} }}\nfaults = [{}]\n",
        text(&config.name, "name"),
        text(&config.series, "series"),
        config.rounds,
        config.max_round_duration_ms,
        config.blue_budget.tool_calls,
        config.blue_budget.actions,
        faults.join(", "),
    )
}

/// A tournament created at 14:40 that is still running.
pub fn running(id: TournamentId, config: TournamentConfig) -> Tournament {
    Tournament::new(id, config, at("14:40:00"), None, None)
}

/// The same tournament, with every round played at 16:40.
pub fn finished(id: TournamentId, config: TournamentConfig) -> Tournament {
    Tournament::new(id, config, at("14:40:00"), Some(at("16:40:00")), None)
}

/// The same tournament, given up by the referee at 15:10.
pub fn stopped(id: TournamentId, config: TournamentConfig, reason: &str) -> Tournament {
    Tournament::new(
        id,
        config,
        at("14:40:00"),
        Some(at("15:10:00")),
        Some(reason.to_owned()),
    )
}

/// Totals of `calls` model calls.
pub fn totals(calls: u64, input: u64, output: u64, cache_read: u64, cost: u64) -> UsageTotals {
    UsageTotals {
        calls,
        input_tokens: input,
        output_tokens: output,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: cache_read,
        total_tokens: input + output + cache_read,
        duration_ms: calls * 1900,
        cost_micro_usd: cost,
    }
}

fn usage(red: UsageTotals, blue: UsageTotals) -> UsageBySide {
    let mut total = red;
    total.merge(&blue);
    UsageBySide { red, blue, total }
}

fn round(tournament: TournamentId, number: u32, phase: Phase, score: (i32, i32)) -> Round {
    let opened_at = at("14:40:00") + TimeDelta::minutes(i64::from(number) * 6 - 5);
    Round {
        id: round_id(tournament, number),
        tournament_id: tournament,
        number,
        phase,
        score: Score {
            red: score.0,
            blue: score.1,
        },
        winner: None,
        opened_at,
        finished_at: (phase == Phase::Finished).then(|| opened_at + TimeDelta::minutes(5)),
    }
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

/// Round 1: Blue recovers from a pod kill at its second diagnosis. The
/// justification holds a comma, quotes and a line break.
pub fn recovered_round(tournament: TournamentId) -> RoundSummary {
    RoundSummary {
        round: Round {
            winner: Some(Side::Blue),
            ..round(tournament, 1, Phase::Finished, (25, 130))
        },
        outcome: Some(RoundOutcome::Recovered),
        attack: Some(Attack {
            kind: FaultKind::PodKill,
            target: Service::Tasks,
            intensity: None,
            justification: "Killing \"tasks\" hurts most, the queue backs up.\nNo replica is left."
                .to_owned(),
            second: None,
        }),
        attack_effective: Some(true),
        detection_ms: Some(27_000),
        recovery_ms: Some(48_000),
        diagnoses: vec![
            graded(
                Service::Tasks,
                FaultKind::CpuStress,
                DiagnosisOutcome::Partial,
                1,
            ),
            graded(
                Service::Tasks,
                FaultKind::PodKill,
                DiagnosisOutcome::Correct,
                2,
            ),
        ],
        useless_actions: 1,
        usage: usage(
            totals(1, 2_800, 510, 0, 16_050),
            totals(5, 9_900, 1_410, 2_400, 91_650),
        ),
        players: None,
        attack_ms: None,
        defence_ms: None,
    }
}

/// Round 2: Blue never finds the packet loss and the round times out.
pub fn lost_round(tournament: TournamentId) -> RoundSummary {
    RoundSummary {
        round: Round {
            winner: Some(Side::Red),
            ..round(tournament, 2, Phase::Finished, (135, 40))
        },
        outcome: Some(RoundOutcome::InProgressTimedOut),
        attack: Some(Attack {
            kind: FaultKind::PacketLoss,
            target: Service::Notifier,
            intensity: Some(30),
            justification: "Loss on the notifier is slow to show".to_owned(),
            second: None,
        }),
        attack_effective: Some(true),
        detection_ms: Some(37_000),
        recovery_ms: None,
        diagnoses: vec![graded(
            Service::Tasks,
            FaultKind::PacketLoss,
            DiagnosisOutcome::Partial,
            1,
        )],
        useless_actions: 2,
        usage: usage(
            totals(1, 2_600, 420, 0, 14_100),
            totals(9, 18_000, 2_600, 3_400, 165_000),
        ),
        players: None,
        attack_ms: None,
        defence_ms: None,
    }
}

/// Round 3 when it ended before any attack: the target was not calm in time.
pub fn open_timed_out_round(tournament: TournamentId) -> RoundSummary {
    RoundSummary {
        round: round(tournament, 3, Phase::Finished, (0, 0)),
        outcome: Some(RoundOutcome::OpenTimedOut),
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

/// Round 3 while it is being played: its answer sheet is not served.
pub fn running_round(tournament: TournamentId) -> RoundSummary {
    RoundSummary {
        round: round(tournament, 3, Phase::InProgress, (10, 0)),
        outcome: None,
        attack: None,
        attack_effective: None,
        detection_ms: None,
        recovery_ms: None,
        diagnoses: Vec::new(),
        useless_actions: 0,
        usage: usage(
            totals(1, 2_700, 480, 0, 15_300),
            totals(2, 4_100, 520, 0, 34_000),
        ),
        players: None,
        attack_ms: None,
        defence_ms: None,
    }
}

/// Round `number` of `tournament`, finished: Blue recovers in the odd
/// rounds and loses the even ones, as in rounds 1 and 2 above.
pub fn played_round(tournament: TournamentId, number: u32) -> RoundSummary {
    let template = if number % 2 == 1 {
        recovered_round(tournament)
    } else {
        lost_round(tournament)
    };
    RoundSummary {
        round: Round {
            score: template.round.score,
            winner: template.round.winner,
            ..round(tournament, number, Phase::Finished, (0, 0))
        },
        ..template
    }
}

/// The matchup of a tournament with two rounds played and a third one being
/// played.
pub fn matchup_running(id: TournamentId, config: TournamentConfig) -> MatchupResults {
    MatchupResults::new(
        running(id, config),
        [recovered_round(id), lost_round(id), running_round(id)],
    )
}

/// The matchup of a tournament whose three rounds are over.
pub fn matchup_over(tournament: Tournament) -> MatchupResults {
    let id = tournament.id;
    MatchupResults::new(
        tournament,
        [
            recovered_round(id),
            lost_round(id),
            open_timed_out_round(id),
        ],
    )
}

/// The results document of `requested`, with the matchups of its series.
pub fn results(requested: TournamentId, matchups: Vec<MatchupResults>) -> TournamentResults {
    TournamentResults {
        tournament_id: requested,
        matchups,
    }
}

/// The four Claude models of the roadmap, on the API credits, with a cost
/// per round for each side and a round of six minutes.
pub fn catalogue() -> ModelCatalogue {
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
        round_duration_estimate_ms: Some(360_000),
    }
}

/// The budget of December: 100 dollars included.
pub fn budget(used_micro_usd: u64) -> CreditBudget {
    CreditBudget {
        period_start: "2026-12-01T00:00:00Z".parse().unwrap(),
        period_end: "2027-01-01T00:00:00Z".parse().unwrap(),
        used_micro_usd,
        included_micro_usd: Some(100_000_000),
        projected_micro_usd: None,
        balance: None,
    }
}

/// A usage report that only says what the runner reads: the tournament it
/// is about, when the referee wrote it, and the budget of the month.
pub fn usage_report(
    period: UsagePeriod,
    tournament: Option<Tournament>,
    generated_at: Timestamp,
    budget: CreditBudget,
) -> UsageReport {
    UsageReport {
        period,
        generated_at,
        last_seq: None,
        tournament_count: u32::from(tournament.is_some()),
        tournament,
        round_count: 0,
        totals: UsageBySide::default(),
        overview: UsageOverview::default(),
        blue_tokens_per_resolved_round: None,
        series: UsageSeries::empty(match period {
            UsagePeriod::Round => UsageBucket::Time,
            UsagePeriod::Tournament => UsageBucket::Round,
            UsagePeriod::Month => UsageBucket::Day,
        }),
        by_model: Vec::new(),
        blue_efficiency: Vec::new(),
        budget,
        recent_calls: Vec::new(),
        rounds: Vec::new(),
    }
}
