//! The exports of a matchup and of a series.
//!
//! Each matchup gets a folder named after its label, published at once
//! ([`publish_folder`]) and never overwritten:
//!
//! | File | Content |
//! | --- | --- |
//! | `results.json` | The results document of the referee, byte for byte as received, inside an envelope that says which run produced it |
//! | `rounds.csv` | One row per round, in the order they were played |
//! | `faults.csv` | One row per kind of fault the configuration allows, in the order of the catalogue: the per-fault statistics of M6-03 |
//! | `matchups.csv` | One row: the matchup, how it ended and its overall statistics |
//! | `models.csv` | For a tournament that alternates roles with two models, one row per model: its points, the rounds it won attacking and defending, how it defended and what it spent on both sides. Only the header otherwise |
//!
//! A series also gets a `series` folder with the four CSV files of its
//! matchups one after the other, so that a spreadsheet opens one file.
//!
//! # CSV
//!
//! UTF-8 without a byte order mark, a header row, `,` between fields, `\n`
//! at the end of each row. A field that holds a comma, a quote or a line
//! break is quoted, its quotes doubled (RFC 4180); text is never altered
//! otherwise. Column names are stable and say their unit: `_ms` for
//! milliseconds, `_micro_usd` for millionths of a dollar, `_tokens`,
//! `_points`. A value the contract defines as `null` is an empty cell, never
//! a zero. Rates are the two integers of the contract and, next to them, the
//! quotient written with four decimals by the functions of the contract.
//!
//! The statistics columns are the [`DefenceStats`] of the contract, in the
//! same order in `faults.csv` and `matchups.csv`: they count the finished
//! rounds in which an attack was applied (`rounds_counted`), and
//! `blue_tokens` is what Blue spent in those rounds. The `usage_` columns
//! count every model call of the tournament.

use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};

use common::read_api::{
    BluePlayer, Contender, DefenceStats, MatchupResults, ModelRecord, RedPlayer, RoundSummary,
    TournamentConfig, UsageTotals,
};
use common::{DiagnosisOutcome, Timestamp, TournamentId};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use thiserror::Error;

use crate::api::ResultsDocument;
use crate::cost::credits_micro_usd;
use crate::files::{folder_holds, publish_folder, FilesError};
use crate::format::rfc3339;

/// The JSON export of a matchup.
pub const RESULTS_FILE: &str = "results.json";
/// The rounds of a matchup.
pub const ROUNDS_FILE: &str = "rounds.csv";
/// The per-fault statistics of a matchup.
pub const FAULTS_FILE: &str = "faults.csv";
/// The summary of a matchup.
pub const MATCHUPS_FILE: &str = "matchups.csv";
/// The two models of a matchup that alternates roles, compared head to head.
pub const MODELS_FILE: &str = "models.csv";
/// The folder of the exports of a whole series.
pub const SERIES_FOLDER: &str = crate::config::SERIES_LABEL;

/// Name of the runner in the exports.
pub const RUNNER_NAME: &str = "eval";
/// Version of the runner in the exports.
pub const RUNNER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Columns of `rounds.csv`.
pub const ROUND_COLUMNS: [&str; 40] = [
    "matchup",
    "tournament_id",
    "round_number",
    "round_id",
    "phase",
    "outcome",
    "winner",
    "red_score_points",
    "blue_score_points",
    "fault_kind",
    "fault_target",
    "fault_intensity",
    "second_fault_kind",
    "second_fault_target",
    "second_fault_intensity",
    "attack_effective",
    "detection_ms",
    "recovery_ms",
    "diagnosis_attempts",
    "correct_diagnosis_attempt",
    "useless_actions",
    "opened_at",
    "finished_at",
    "usage_red_calls",
    "usage_red_input_tokens",
    "usage_red_output_tokens",
    "usage_red_cache_creation_input_tokens",
    "usage_red_cache_read_input_tokens",
    "usage_red_total_tokens",
    "usage_red_duration_ms",
    "usage_red_cost_micro_usd",
    "usage_blue_calls",
    "usage_blue_input_tokens",
    "usage_blue_output_tokens",
    "usage_blue_cache_creation_input_tokens",
    "usage_blue_cache_read_input_tokens",
    "usage_blue_total_tokens",
    "usage_blue_duration_ms",
    "usage_blue_cost_micro_usd",
    "attack_justification",
];

/// The statistics columns, shared by `faults.csv` and `matchups.csv`.
const STATS_COLUMNS: [&str; 11] = [
    "rounds_counted",
    "resolved",
    "resolution_rate",
    "detected",
    "detection_median_ms",
    "diagnosed",
    "diagnosis_rate",
    "recovery_median_ms",
    "useless_actions",
    "blue_tokens",
    "blue_tokens_per_resolved_round",
];

/// Columns of `faults.csv`.
pub const FAULT_COLUMNS: [&str; 14] = [
    "matchup",
    "tournament_id",
    "fault_kind",
    STATS_COLUMNS[0],
    STATS_COLUMNS[1],
    STATS_COLUMNS[2],
    STATS_COLUMNS[3],
    STATS_COLUMNS[4],
    STATS_COLUMNS[5],
    STATS_COLUMNS[6],
    STATS_COLUMNS[7],
    STATS_COLUMNS[8],
    STATS_COLUMNS[9],
    STATS_COLUMNS[10],
];

/// Columns of `matchups.csv`.
pub const MATCHUP_COLUMNS: [&str; 48] = [
    "matchup",
    "tournament_id",
    "tournament_name",
    "series",
    "red_kind",
    "red_model",
    "red_connection",
    "red_seed",
    "blue_kind",
    "blue_model",
    "blue_connection",
    "rounds_configured",
    "max_round_duration_ms",
    "blue_budget_tool_calls",
    "blue_budget_actions",
    "faults_allowed",
    "status",
    "stop_reason",
    "created_at",
    "ended_at",
    "rounds_finished",
    "red_rounds_won",
    "blue_rounds_won",
    "rounds_without_winner",
    "red_score_points",
    "blue_score_points",
    STATS_COLUMNS[0],
    STATS_COLUMNS[1],
    STATS_COLUMNS[2],
    STATS_COLUMNS[3],
    STATS_COLUMNS[4],
    STATS_COLUMNS[5],
    STATS_COLUMNS[6],
    STATS_COLUMNS[7],
    STATS_COLUMNS[8],
    STATS_COLUMNS[9],
    STATS_COLUMNS[10],
    "favourite_target",
    "ineffective_attacks",
    "usage_red_calls",
    "usage_red_total_tokens",
    "usage_red_cost_micro_usd",
    "usage_blue_calls",
    "usage_blue_total_tokens",
    "usage_blue_cost_micro_usd",
    "usage_total_tokens",
    "usage_total_cost_micro_usd",
    "credits_micro_usd",
];

/// The usage columns of a model in `models.csv`: every call it made, on
/// both sides.
const MODEL_USAGE_COLUMNS: [&str; 8] = [
    "usage_calls",
    "usage_input_tokens",
    "usage_output_tokens",
    "usage_cache_creation_input_tokens",
    "usage_cache_read_input_tokens",
    "usage_total_tokens",
    "usage_duration_ms",
    "usage_cost_micro_usd",
];

/// Columns of `models.csv`. The statistics columns describe the rounds the
/// model defended.
pub const MODEL_COLUMNS: [&str; 32] = [
    "matchup",
    "tournament_id",
    "contender",
    "model",
    "connection",
    "head_to_head_winner",
    "points",
    "rounds_won",
    "rounds_attacking",
    "won_attacking",
    "combined_attacks",
    "rounds_defending",
    "won_defending",
    STATS_COLUMNS[0],
    STATS_COLUMNS[1],
    STATS_COLUMNS[2],
    STATS_COLUMNS[3],
    STATS_COLUMNS[4],
    STATS_COLUMNS[5],
    STATS_COLUMNS[6],
    STATS_COLUMNS[7],
    STATS_COLUMNS[8],
    STATS_COLUMNS[9],
    STATS_COLUMNS[10],
    MODEL_USAGE_COLUMNS[0],
    MODEL_USAGE_COLUMNS[1],
    MODEL_USAGE_COLUMNS[2],
    MODEL_USAGE_COLUMNS[3],
    MODEL_USAGE_COLUMNS[4],
    MODEL_USAGE_COLUMNS[5],
    MODEL_USAGE_COLUMNS[6],
    MODEL_USAGE_COLUMNS[7],
];

/// Why an export cannot be written.
#[derive(Debug, Error)]
pub enum ExportError {
    /// The document of the referee does not hold the tournament it was
    /// asked for.
    #[error("the results of tournament {0} do not hold that tournament")]
    Missing(TournamentId),
    /// The envelope cannot be written.
    #[error("cannot write the JSON export: {0}")]
    Json(#[from] serde_json::Error),
    /// The output directory refused a write.
    #[error(transparent)]
    Files(#[from] FilesError),
    /// A CSV file of a matchup does not start with the header of this
    /// version of the runner, so it cannot be joined to the others.
    #[error("{} does not start with the header of this version of the runner", path.display())]
    Header {
        /// The file.
        path: PathBuf,
    },
}

/// Where a results document comes from: what the envelope of the JSON
/// export says next to it.
#[derive(Debug, Clone, Copy)]
pub struct Provenance<'a> {
    /// Label of the matchup.
    pub label: &'a str,
    /// The configuration file, as given on the command line.
    pub config_file: &'a Path,
    /// The configuration the runner sent, overrides applied.
    pub config: &'a TournamentConfig,
    /// The referee, as the runner reached it.
    pub referee: &'a str,
    /// When the document was received.
    pub fetched_at: Timestamp,
}

#[derive(Serialize)]
struct Runner {
    name: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
struct Envelope<'a> {
    runner: Runner,
    label: &'a str,
    config_file: String,
    config_sent: &'a TournamentConfig,
    referee: &'a str,
    tournament_id: TournamentId,
    fetched_at: String,
    results: &'a RawValue,
}

/// `results.json`: the envelope, pretty-printed, with the document of the
/// referee inside as it was received.
///
/// # Errors
///
/// [`ExportError::Json`] when the document is not JSON.
pub fn results_json(
    provenance: &Provenance<'_>,
    document: &ResultsDocument,
) -> Result<Vec<u8>, ExportError> {
    let raw = RawValue::from_string(document.raw.clone())?;
    let envelope = Envelope {
        runner: Runner {
            name: RUNNER_NAME,
            version: RUNNER_VERSION,
        },
        label: provenance.label,
        config_file: provenance.config_file.display().to_string(),
        config_sent: provenance.config,
        referee: provenance.referee,
        tournament_id: document.results.tournament_id,
        fetched_at: rfc3339(provenance.fetched_at),
        results: &raw,
    };
    let mut bytes = serde_json::to_vec_pretty(&envelope)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// The tournament an existing `results.json` is about, when it is one.
#[must_use]
pub fn exported_tournament(folder: &Path) -> Option<TournamentId> {
    #[derive(Deserialize)]
    struct Head {
        tournament_id: TournamentId,
    }

    let bytes = fs::read(folder.join(RESULTS_FILE)).ok()?;
    serde_json::from_slice::<Head>(&bytes)
        .ok()
        .map(|head| head.tournament_id)
}

/// The four files of the export of the tournament the document was asked
/// for.
///
/// # Errors
///
/// [`ExportError::Missing`] or [`ExportError::Json`].
pub fn matchup_files(
    provenance: &Provenance<'_>,
    document: &ResultsDocument,
) -> Result<Vec<(&'static str, Vec<u8>)>, ExportError> {
    let id = document.results.tournament_id;
    let matchup = document
        .results
        .requested()
        .ok_or(ExportError::Missing(id))?;
    let label = provenance.label;

    Ok(vec![
        (RESULTS_FILE, results_json(provenance, document)?),
        (ROUNDS_FILE, rounds_csv(label, matchup).into_bytes()),
        (FAULTS_FILE, faults_csv(label, matchup).into_bytes()),
        (MATCHUPS_FILE, matchups_csv(label, matchup).into_bytes()),
        (MODELS_FILE, models_csv(label, matchup).into_bytes()),
    ])
}

/// What [`export_matchup`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exported {
    /// The folder was written.
    Written(PathBuf),
    /// The folder was already there, written for the same tournament by an
    /// earlier run that ended before it could record it.
    AlreadyThere(PathBuf),
}

/// Writes the export folder of a matchup in `dir`, unless an export of the
/// same tournament is already there.
///
/// # Errors
///
/// [`FilesError::InTheWay`] (inside [`ExportError::Files`]) when the folder
/// holds another tournament, or anything else.
pub fn export_matchup(
    dir: &Path,
    provenance: &Provenance<'_>,
    document: &ResultsDocument,
) -> Result<Exported, ExportError> {
    let folder = dir.join(provenance.label);
    if folder.exists() {
        return if exported_tournament(&folder) == Some(document.results.tournament_id) {
            Ok(Exported::AlreadyThere(folder))
        } else {
            Err(FilesError::InTheWay { path: folder }.into())
        };
    }
    let files = matchup_files(provenance, document)?;
    Ok(Exported::Written(publish_folder(
        dir,
        provenance.label,
        &files,
    )?))
}

/// Writes the `series` folder of `dir`: the CSV files of the matchups of
/// `labels`, in that order, under one header.
///
/// # Errors
///
/// [`FilesError::InTheWay`] (inside [`ExportError::Files`]) when a `series`
/// folder with another content is there, [`ExportError::Header`] when a file
/// of a matchup was not written by this version of the runner.
pub fn export_series(dir: &Path, labels: &[&str]) -> Result<Exported, ExportError> {
    let mut files = Vec::new();
    for (name, columns) in [
        (ROUNDS_FILE, &ROUND_COLUMNS[..]),
        (FAULTS_FILE, &FAULT_COLUMNS[..]),
        (MATCHUPS_FILE, &MATCHUP_COLUMNS[..]),
        (MODELS_FILE, &MODEL_COLUMNS[..]),
    ] {
        let header = header_line(columns);
        let mut joined = header.clone();
        for label in labels {
            let path = dir.join(label).join(name);
            // A matchup exported by a runner older than `models.csv` has no
            // model rows to add.
            if name == MODELS_FILE && !path.exists() {
                continue;
            }
            let content = fs::read_to_string(&path).map_err(|source| FilesError::Io {
                action: "cannot read",
                path: path.clone(),
                source,
            })?;
            let body = content
                .strip_prefix(&header)
                .ok_or(ExportError::Header { path })?;
            joined.push_str(body);
        }
        files.push((name, joined.into_bytes()));
    }

    let folder = dir.join(SERIES_FOLDER);
    if folder.exists() {
        return if folder_holds(dir, SERIES_FOLDER, &files)? {
            Ok(Exported::AlreadyThere(folder))
        } else {
            Err(FilesError::InTheWay { path: folder }.into())
        };
    }
    Ok(Exported::Written(publish_folder(
        dir,
        SERIES_FOLDER,
        &files,
    )?))
}

/// `rounds.csv` of a matchup.
#[must_use]
pub fn rounds_csv(label: &str, matchup: &MatchupResults) -> String {
    let mut csv = header_line(&ROUND_COLUMNS);
    for round in &matchup.rounds {
        push_row(&mut csv, &round_row(label, matchup.tournament.id, round));
    }
    csv
}

/// `faults.csv` of a matchup.
#[must_use]
pub fn faults_csv(label: &str, matchup: &MatchupResults) -> String {
    let mut csv = header_line(&FAULT_COLUMNS);
    for fault in &matchup.by_fault {
        let mut row = vec![
            label.to_owned(),
            matchup.tournament.id.to_string(),
            fault.kind.to_string(),
        ];
        row.extend(stats_cells(&fault.stats));
        push_row(&mut csv, &row);
    }
    csv
}

/// `matchups.csv` of a matchup: the header and one row.
#[must_use]
pub fn matchups_csv(label: &str, matchup: &MatchupResults) -> String {
    let mut csv = header_line(&MATCHUP_COLUMNS);
    push_row(&mut csv, &matchup_row(label, matchup));
    csv
}

/// `models.csv` of a matchup: the header, and one row per model when the
/// tournament alternates roles with two models.
#[must_use]
pub fn models_csv(label: &str, matchup: &MatchupResults) -> String {
    let mut csv = header_line(&MODEL_COLUMNS);
    if let Some(head_to_head) = &matchup.head_to_head {
        for (contender, record) in [
            (Contender::A, &head_to_head.a),
            (Contender::B, &head_to_head.b),
        ] {
            let winner = head_to_head.winner == Some(contender);
            push_row(
                &mut csv,
                &model_row(label, matchup, contender, winner, record),
            );
        }
    }
    csv
}

fn model_row(
    label: &str,
    matchup: &MatchupResults,
    contender: Contender,
    winner: bool,
    record: &ModelRecord,
) -> Vec<String> {
    let mut row = vec![
        label.to_owned(),
        matchup.tournament.id.to_string(),
        contender.to_string(),
        record.player.model.clone(),
        record.player.connection.to_string(),
        winner.to_string(),
        record.points.to_string(),
        record.rounds_won().to_string(),
        record.rounds_attacking.to_string(),
        record.won_attacking.to_string(),
        record.combined_attacks.to_string(),
        record.rounds_defending.to_string(),
        record.won_defending.to_string(),
    ];
    row.extend(stats_cells(&record.defence));
    row.extend(usage_cells(&record.usage));
    row
}

fn round_row(label: &str, tournament: TournamentId, summary: &RoundSummary) -> Vec<String> {
    let round = &summary.round;
    let attack = summary.attack.as_ref();
    let correct = summary
        .diagnoses
        .iter()
        .find(|graded| graded.outcome == DiagnosisOutcome::Correct)
        .map(|graded| graded.attempt);

    let mut row = vec![
        label.to_owned(),
        tournament.to_string(),
        round.number.to_string(),
        round.id.to_string(),
        round.phase.to_string(),
        opt(summary.outcome),
        opt(round.winner),
        round.score.red.to_string(),
        round.score.blue.to_string(),
        opt(attack.map(|attack| attack.kind)),
        opt(attack.map(|attack| attack.target)),
        opt(attack.and_then(|attack| attack.intensity)),
        opt(attack
            .and_then(|attack| attack.second)
            .map(|second| second.kind)),
        opt(attack
            .and_then(|attack| attack.second)
            .map(|second| second.target)),
        opt(attack
            .and_then(|attack| attack.second)
            .and_then(|second| second.intensity)),
        opt(summary.attack_effective),
        opt(summary.detection_ms),
        opt(summary.recovery_ms),
        summary.diagnoses.len().to_string(),
        opt(correct),
        summary.useless_actions.to_string(),
        rfc3339(round.opened_at),
        opt(round.finished_at.map(rfc3339)),
    ];
    row.extend(usage_cells(&summary.usage.red));
    row.extend(usage_cells(&summary.usage.blue));
    row.push(
        attack
            .map(|attack| attack.justification.clone())
            .unwrap_or_default(),
    );
    row
}

fn usage_cells(usage: &UsageTotals) -> [String; 8] {
    [
        usage.calls.to_string(),
        usage.input_tokens.to_string(),
        usage.output_tokens.to_string(),
        usage.cache_creation_input_tokens.to_string(),
        usage.cache_read_input_tokens.to_string(),
        usage.total_tokens.to_string(),
        usage.duration_ms.to_string(),
        usage.cost_micro_usd.to_string(),
    ]
}

fn stats_cells(stats: &DefenceStats) -> [String; 11] {
    [
        stats.rounds.to_string(),
        stats.resolved.to_string(),
        rate(stats.resolution_rate()),
        stats.detected.to_string(),
        opt(stats.detection_median_ms),
        stats.diagnosed.to_string(),
        rate(stats.diagnosis_rate()),
        opt(stats.recovery_median_ms),
        stats.useless_actions.to_string(),
        stats.blue_tokens.to_string(),
        opt(stats.blue_tokens_per_resolved_round),
    ]
}

fn matchup_row(label: &str, matchup: &MatchupResults) -> Vec<String> {
    let tournament = &matchup.tournament;
    let config = &tournament.config;
    let (red_kind, red_model, red_connection, red_seed) = match &config.red {
        RedPlayer::Ai(ai) => ("ai", ai.model.clone(), ai.connection.to_string(), None),
        RedPlayer::Random { seed } => ("random", String::new(), String::new(), *seed),
    };
    let (blue_kind, blue_model, blue_connection) = match &config.blue {
        BluePlayer::Ai(ai) => ("ai", ai.model.clone(), ai.connection.to_string()),
        BluePlayer::Runbook => ("runbook", String::new(), String::new()),
    };
    let faults: Vec<String> = config.faults.iter().map(ToString::to_string).collect();
    let usage = &matchup.usage;

    let mut row = vec![
        label.to_owned(),
        tournament.id.to_string(),
        config.name.clone().unwrap_or_default(),
        config.series.clone().unwrap_or_default(),
        red_kind.to_owned(),
        red_model,
        red_connection,
        opt(red_seed),
        blue_kind.to_owned(),
        blue_model,
        blue_connection,
        config.rounds.to_string(),
        config.max_round_duration_ms.to_string(),
        config.blue_budget.tool_calls.to_string(),
        config.blue_budget.actions.to_string(),
        faults.join(";"),
        tournament.status.to_string(),
        tournament.stop_reason.clone().unwrap_or_default(),
        rfc3339(tournament.created_at),
        opt(tournament.ended_at.map(rfc3339)),
        matchup.rounds_finished.to_string(),
        matchup.rounds_won.red.to_string(),
        matchup.rounds_won.blue.to_string(),
        matchup.rounds_won.none.to_string(),
        matchup.score.red.to_string(),
        matchup.score.blue.to_string(),
    ];
    row.extend(stats_cells(&matchup.overall));
    row.extend([
        opt(matchup.red.favourite_target),
        matchup.red.ineffective_attacks.to_string(),
        usage.red.calls.to_string(),
        usage.red.total_tokens.to_string(),
        usage.red.cost_micro_usd.to_string(),
        usage.blue.calls.to_string(),
        usage.blue.total_tokens.to_string(),
        usage.blue.cost_micro_usd.to_string(),
        usage.total.total_tokens.to_string(),
        usage.total.cost_micro_usd.to_string(),
        credits_micro_usd(config, usage).to_string(),
    ]);
    row
}

/// An optional value: empty when absent.
fn opt<T: Display>(value: Option<T>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

/// A rate between 0 and 1 with four decimals; empty when there is none.
fn rate(value: Option<f64>) -> String {
    value.map(|value| format!("{value:.4}")).unwrap_or_default()
}

fn header_line(columns: &[&str]) -> String {
    let mut line = columns.join(",");
    line.push('\n');
    line
}

fn push_row(csv: &mut String, cells: &[String]) {
    for (index, cell) in cells.iter().enumerate() {
        if index != 0 {
            csv.push(',');
        }
        csv.push_str(&escape(cell));
    }
    csv.push('\n');
}

/// A field as RFC 4180 writes it: quoted, with its quotes doubled, when it
/// holds a comma, a quote or a line break; as it is otherwise.
#[must_use]
pub fn escape(field: &str) -> std::borrow::Cow<'_, str> {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\"")).into()
    } else {
        field.into()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use common::read_api::{MatchupResults, TournamentResults};
    use serde_json::Value;

    use super::{
        escape, export_matchup, export_series, exported_tournament, faults_csv, matchup_files,
        matchup_row, matchups_csv, models_csv, results_json, round_row, rounds_csv, ExportError,
        Exported, Provenance, FAULTS_FILE, FAULT_COLUMNS, MATCHUPS_FILE, MATCHUP_COLUMNS,
        MODELS_FILE, MODEL_COLUMNS, RESULTS_FILE, ROUNDS_FILE, ROUND_COLUMNS, SERIES_FOLDER,
    };
    use crate::api::ResultsDocument;
    use crate::files::FilesError;
    use crate::testing::{
        ai_vs_ai, ai_vs_runbook, at, finished, matchup_over, matchup_running, results,
        tournament_id, TempDir,
    };

    /// Golden files of the exports of the samples of the contract. Run the
    /// tests with `UPDATE_GOLDEN=1` to write them again after a deliberate
    /// change, then review the difference.
    fn golden_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
    }

    /// The `TournamentResults` samples of `common::read_api`, as the
    /// TypeScript export of `common` writes them: the same values the
    /// contract tests use.
    fn shared_samples() -> Vec<String> {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/types/generated/samples.ts");
        let text = fs::read_to_string(&path).unwrap();
        let start = text
            .find("\n  TournamentResults: [\n")
            .expect("samples.ts lists TournamentResults samples");
        let block = &text[start..];
        let block = &block[block.find('\n').unwrap() + 1..];
        let block = &block[block.find('\n').unwrap() + 1..];
        let end = block.find("\n  ],\n").expect("the list of samples ends");
        let block = &block[..end];

        let mut samples = Vec::new();
        let mut current = String::new();
        for line in block.lines() {
            let line = line.strip_prefix("    ").expect("samples are indented");
            if line == "}," {
                current.push('}');
                samples.push(std::mem::take(&mut current));
            } else {
                current.push_str(line);
                current.push('\n');
            }
        }
        assert!(current.is_empty(), "a sample is not closed");
        assert!(!samples.is_empty());
        samples
    }

    fn check_golden(name: &str, actual: &str) {
        let path = golden_dir().join(name);
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            fs::create_dir_all(golden_dir()).unwrap();
            fs::write(&path, actual).unwrap();
        }
        let expected = fs::read_to_string(&path).unwrap();
        assert!(
            expected == actual,
            "{name} differs from the golden file; run with UPDATE_GOLDEN=1 if the change is \
             deliberate\n--- expected\n{expected}\n--- actual\n{actual}"
        );
    }

    fn provenance<'a>(
        label: &'a str,
        config: &'a common::read_api::TournamentConfig,
    ) -> Provenance<'a> {
        Provenance {
            label,
            config_file: Path::new("crates/eval/configs/m.toml"),
            config,
            referee: "http://127.0.0.1:8080/",
            fetched_at: at("16:40:05"),
        }
    }

    fn document(results: &TournamentResults) -> ResultsDocument {
        ResultsDocument::from_slice(serde_json::to_string(results).unwrap().as_bytes()).unwrap()
    }

    #[test]
    fn the_samples_of_the_contract_export_byte_for_byte() {
        let mut rounds = String::new();
        let mut faults = String::new();
        let mut matchups = String::new();
        let mut models = String::new();

        let mut first = true;
        for (index, sample) in shared_samples().iter().enumerate() {
            let document = ResultsDocument::from_slice(sample.as_bytes()).unwrap();
            for (position, matchup) in document.results.matchups.iter().enumerate() {
                let label = format!("sample-{}-{}", index + 1, position + 1);
                for (out, csv) in [
                    (&mut rounds, rounds_csv(&label, matchup)),
                    (&mut faults, faults_csv(&label, matchup)),
                    (&mut matchups, matchups_csv(&label, matchup)),
                    (&mut models, models_csv(&label, matchup)),
                ] {
                    let body = if first {
                        csv.as_str()
                    } else {
                        &csv[csv.find('\n').unwrap() + 1..]
                    };
                    out.push_str(body);
                }
                first = false;
            }
        }

        check_golden("samples.rounds.csv", &rounds);
        check_golden("samples.faults.csv", &faults);
        check_golden("samples.matchups.csv", &matchups);
        check_golden("samples.models.csv", &models);
    }

    /// A tournament of Sonnet against Opus that alternates roles.
    fn head_to_head() -> common::read_api::TournamentConfig {
        common::read_api::TournamentConfig {
            alternate_roles: true,
            ..ai_vs_ai()
        }
    }

    #[test]
    fn a_matchup_exported_before_models_csv_adds_no_model_rows_to_the_series() {
        let temp = TempDir::new("export-series-old");
        let id = tournament_id(1);
        let config = head_to_head();
        let matchup = matchup_over(finished(id, config.clone()));
        let document = document(&results(id, vec![matchup]));
        export_matchup(temp.path(), &provenance("old", &config), &document).unwrap();
        fs::remove_file(temp.path().join("old").join(MODELS_FILE)).unwrap();

        export_series(temp.path(), &["old"]).unwrap();

        assert_eq!(
            fs::read_to_string(temp.path().join(SERIES_FOLDER).join(MODELS_FILE)).unwrap(),
            format!("{}\n", MODEL_COLUMNS.join(","))
        );
    }

    #[test]
    fn a_head_to_head_exports_one_row_per_model() {
        let id = tournament_id(1);
        let matchup = matchup_over(finished(id, head_to_head()));
        let record = matchup.head_to_head.clone().unwrap();

        let csv = models_csv("h2h", &matchup);
        let rows: Vec<Vec<&str>> = csv.lines().map(|line| line.split(',').collect()).collect();

        assert_eq!(rows.len(), 3, "{csv}");
        assert_eq!(rows[0], MODEL_COLUMNS);
        for row in &rows[1..] {
            assert_eq!(row.len(), MODEL_COLUMNS.len(), "{row:?}");
            assert_eq!(row[0], "h2h");
            assert_eq!(row[1], id.to_string());
        }
        assert_eq!(rows[1][2], "a");
        assert_eq!(rows[1][3], record.a.player.model);
        assert_eq!(rows[2][2], "b");
        assert_eq!(rows[2][3], record.b.player.model);
        let winners: Vec<&str> = rows[1..].iter().map(|row| row[5]).collect();
        let expected = |contender| (record.winner == Some(contender)).to_string();
        assert_eq!(
            winners,
            [
                expected(common::read_api::Contender::A),
                expected(common::read_api::Contender::B)
            ]
        );
        assert_eq!(rows[1][6], record.a.points.to_string());
        assert_eq!(rows[2][7], record.b.rounds_won().to_string());
    }

    #[test]
    fn a_matchup_with_fixed_roles_exports_only_the_header_of_models() {
        let id = tournament_id(1);
        let matchup = matchup_over(finished(id, ai_vs_ai()));
        assert!(matchup.head_to_head.is_none());
        assert_eq!(
            models_csv("m", &matchup),
            format!("{}\n", MODEL_COLUMNS.join(","))
        );
    }

    #[test]
    fn the_json_export_carries_the_document_as_received() {
        let sample = &shared_samples()[0];
        let document = ResultsDocument::from_slice(sample.as_bytes()).unwrap();
        let config = ai_vs_ai();

        let bytes = results_json(&provenance("m", &config), &document).unwrap();
        let text = String::from_utf8(bytes).unwrap();

        // Byte for byte: the indentation of the referee is kept.
        assert!(text.contains(sample.as_str()), "{text}");
        assert!(text.ends_with("}\n"));
        let envelope: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            envelope["results"],
            serde_json::from_str::<Value>(sample).unwrap()
        );
        assert_eq!(
            envelope["runner"],
            serde_json::json!({ "name": "eval", "version": env!("CARGO_PKG_VERSION") })
        );
        assert_eq!(envelope["label"], "m");
        assert_eq!(envelope["config_file"], "crates/eval/configs/m.toml");
        assert_eq!(
            envelope["config_sent"],
            serde_json::to_value(&config).unwrap()
        );
        assert_eq!(envelope["referee"], "http://127.0.0.1:8080/");
        assert_eq!(
            envelope["tournament_id"],
            document.results.tournament_id.to_string()
        );
        assert_eq!(envelope["fetched_at"], "2026-12-07T16:40:05Z");
    }

    #[test]
    fn every_row_has_a_cell_per_column() {
        let id = tournament_id(1);
        let matchup = matchup_running(id, ai_vs_ai());

        for round in &matchup.rounds {
            assert_eq!(round_row("m", id, round).len(), ROUND_COLUMNS.len());
        }
        assert_eq!(matchup_row("m", &matchup).len(), MATCHUP_COLUMNS.len());
        for line in faults_csv("m", &matchup).lines() {
            assert_eq!(line.split(',').count(), FAULT_COLUMNS.len(), "{line}");
        }
    }

    #[test]
    fn nulls_are_empty_cells_and_text_is_escaped() {
        let id = tournament_id(1);
        let matchup = matchup_running(id, ai_vs_ai());
        let csv = rounds_csv("m", &matchup);

        // The justification of round 1 holds a comma, quotes and a line
        // break; round 3 is being played: its answer sheet is not served.
        assert!(csv.contains(
            ",\"Killing \"\"tasks\"\" hurts most, the queue backs up.\nNo replica is left.\"\n"
        ));
        let running = csv.lines().last().unwrap();
        let cells: Vec<&str> = running.split(',').collect();
        assert_eq!(cells[4], "in_progress");
        assert_eq!(&cells[5..7], ["", ""]);
        assert_eq!(&cells[9..18], ["", "", "", "", "", "", "", "", ""]);
        assert_eq!(cells[22], "");
        assert_eq!(cells[39], "");
    }

    #[test]
    fn escape_follows_rfc_4180() {
        assert_eq!(escape("plain text"), "plain text");
        assert_eq!(escape(""), "");
        assert_eq!(escape("a,b"), "\"a,b\"");
        assert_eq!(escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(escape("two\nlines"), "\"two\nlines\"");
        assert_eq!(escape("cr\r"), "\"cr\r\"");
    }

    #[test]
    fn a_matchup_is_exported_once_per_tournament() {
        let temp = TempDir::new("export-matchup");
        let id = tournament_id(1);
        let config = ai_vs_ai();
        let results = results(id, vec![matchup_over(finished(id, config.clone()))]);
        let document = document(&results);
        let provenance = provenance("1-ai", &config);

        let written = export_matchup(temp.path(), &provenance, &document).unwrap();
        let folder = temp.path().join("1-ai");
        assert_eq!(written, Exported::Written(folder.clone()));
        let names = {
            let mut names: Vec<_> = fs::read_dir(&folder)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(
            names,
            [
                FAULTS_FILE,
                MATCHUPS_FILE,
                MODELS_FILE,
                RESULTS_FILE,
                ROUNDS_FILE
            ]
        );
        assert_eq!(exported_tournament(&folder), Some(id));
        let files = matchup_files(&provenance, &document).unwrap();
        for (name, content) in &files {
            assert_eq!(&fs::read(folder.join(name)).unwrap(), content, "{name}");
        }

        // Again for the same tournament, fetched later: nothing is rewritten.
        let later = Provenance {
            fetched_at: at("18:00:00"),
            ..provenance
        };
        assert_eq!(
            export_matchup(temp.path(), &later, &document).unwrap(),
            Exported::AlreadyThere(folder.clone())
        );
        assert_eq!(
            fs::read(folder.join(RESULTS_FILE)).unwrap(),
            files[0].1,
            "the first export is kept"
        );

        // Another tournament under the same label: refused.
        let other = tournament_id(2);
        let other = document_of(other);
        let refused = export_matchup(temp.path(), &provenance, &other).unwrap_err();
        assert!(
            matches!(refused, ExportError::Files(FilesError::InTheWay { .. })),
            "{refused:?}"
        );
    }

    fn document_of(id: common::TournamentId) -> ResultsDocument {
        document(&results(id, vec![matchup_over(finished(id, ai_vs_ai()))]))
    }

    #[test]
    fn a_document_without_the_tournament_cannot_be_exported() {
        let id = tournament_id(1);
        let mut results = results(id, vec![matchup_over(finished(id, ai_vs_ai()))]);
        results.tournament_id = tournament_id(2);
        let config = ai_vs_ai();

        let error = matchup_files(&provenance("m", &config), &document(&results)).unwrap_err();

        assert!(matches!(error, ExportError::Missing(_)), "{error:?}");
    }

    #[test]
    fn the_series_folder_joins_the_matchups_under_one_header() {
        let temp = TempDir::new("export-series");
        let first = tournament_id(1);
        let second = tournament_id(2);
        let configs = [head_to_head(), ai_vs_runbook()];
        let matchups: Vec<MatchupResults> = [first, second]
            .into_iter()
            .zip(configs.iter())
            .map(|(id, config)| matchup_over(finished(id, config.clone())))
            .collect();
        for (label, (matchup, config)) in ["1-a", "2-b"]
            .into_iter()
            .zip(matchups.iter().zip(&configs))
        {
            let id = matchup.tournament.id;
            let document = document(&results(id, matchups.clone()));
            export_matchup(temp.path(), &provenance(label, config), &document).unwrap();
        }

        let written = export_series(temp.path(), &["1-a", "2-b"]).unwrap();

        let folder = temp.path().join(SERIES_FOLDER);
        assert_eq!(written, Exported::Written(folder.clone()));
        for name in [ROUNDS_FILE, FAULTS_FILE, MATCHUPS_FILE, MODELS_FILE] {
            let first = fs::read_to_string(temp.path().join("1-a").join(name)).unwrap();
            let second = fs::read_to_string(temp.path().join("2-b").join(name)).unwrap();
            let body = &second[second.find('\n').unwrap() + 1..];
            assert_eq!(
                fs::read_to_string(folder.join(name)).unwrap(),
                format!("{first}{body}"),
                "{name}"
            );
        }
        assert!(!folder.join(RESULTS_FILE).exists());

        // Written again with the same content: nothing to do. With another
        // content: refused.
        assert_eq!(
            export_series(temp.path(), &["1-a", "2-b"]).unwrap(),
            Exported::AlreadyThere(folder)
        );
        assert!(matches!(
            export_series(temp.path(), &["2-b", "1-a"]),
            Err(ExportError::Files(FilesError::InTheWay { .. }))
        ));
    }

    #[test]
    fn a_file_of_another_version_is_not_joined() {
        let temp = TempDir::new("export-header");
        let folder = temp.path().join("1-a");
        fs::create_dir_all(&folder).unwrap();
        for name in [ROUNDS_FILE, FAULTS_FILE, MATCHUPS_FILE] {
            fs::write(folder.join(name), "old,header\n1,2\n").unwrap();
        }

        assert!(matches!(
            export_series(temp.path(), &["1-a"]),
            Err(ExportError::Header { .. })
        ));
    }
}
