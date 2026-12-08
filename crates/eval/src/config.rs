//! Configuration files: one [`TournamentConfig`] per file, in TOML, read
//! strictly.
//!
//! # Why TOML
//!
//! The files are edited by hand, sometimes late and in a hurry. TOML takes
//! comments (every committed file says what it is and why its values are
//! what they are), has no trailing-comma or closing-brace trap, and reports
//! a mistake with its line. The committed files only use top-level keys and
//! inline tables, so a key can be added on any line without landing in the
//! wrong table.
//!
//! # Why strictly
//!
//! The shared type ignores unknown fields, as every type of the contract
//! does, and so does the referee: `round = 3` instead of `rounds = 3`
//! silently plays twenty rounds. The runner refuses such a file. It does so
//! without a second, stricter copy of the type that could drift from the
//! contract: the file is read twice, once as a [`TournamentConfig`] and once
//! as a plain tree, and every key of the tree must exist in the
//! configuration written back as JSON. The type always writes every field,
//! so a key that is absent there is a key the type did not read: a typo, a
//! field of the wrong player kind (`model` next to `kind = "runbook"`), or a
//! key that slid into the wrong table.

use std::fmt;
use std::path::{Path, PathBuf};

use common::read_api::{ConfigError, RedPlayer, TournamentConfig};
use serde_json::Value;
use thiserror::Error;

/// Label reserved for the files that cover a whole series.
pub const SERIES_LABEL: &str = "series";

/// Something a file holds that the shared type would silently drop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrictProblem {
    /// A key the configuration does not have at this place.
    UnknownField {
        /// Dotted path of the key, e.g. `blue_budget.tool_call`.
        path: String,
        /// The closest key that exists at the same place, when one is close.
        suggestion: Option<String>,
    },
    /// A list that holds the same value more than once.
    Duplicates {
        /// Dotted path of the list, e.g. `faults`.
        path: String,
    },
}

impl fmt::Display for StrictProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownField {
                path,
                suggestion: Some(suggestion),
            } => write!(f, "unknown field `{path}` (did you mean `{suggestion}`?)"),
            Self::UnknownField {
                path,
                suggestion: None,
            } => write!(f, "unknown field `{path}`"),
            Self::Duplicates { path } => write!(f, "`{path}` lists the same value twice"),
        }
    }
}

/// Why a text is not an acceptable configuration.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseError {
    /// Not TOML, or not the shape of a configuration (a missing player, an
    /// unknown fault kind, a number where a text is expected). The message
    /// carries the line and the column.
    #[error("{0}")]
    Syntax(String),
    /// The text holds keys or values the referee would ignore.
    #[error("{}", join(.0))]
    Strict(Vec<StrictProblem>),
    /// The configuration breaks rules of the contract
    /// ([`TournamentConfig::problems`]).
    #[error("{}", join(.0))]
    Rules(Vec<ConfigError>),
}

fn join<T: fmt::Display>(items: &[T]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// Reads a configuration from TOML and refuses everything the referee would
/// silently accept or silently change: unknown fields, duplicates, broken
/// rules.
///
/// # Errors
///
/// The first kind of problem found, in the order of [`ParseError`]; every
/// problem of that kind is listed.
pub fn parse(text: &str) -> Result<TournamentConfig, ParseError> {
    let config: TournamentConfig =
        toml::from_str(text).map_err(|error| ParseError::Syntax(error.to_string()))?;

    let written: Value =
        toml::from_str(text).map_err(|error| ParseError::Syntax(error.to_string()))?;
    let read = serde_json::to_value(&config)
        .map_err(|error| ParseError::Syntax(format!("cannot check the fields: {error}")))?;
    let mut strict = Vec::new();
    strict_problems(&written, &read, "", &mut strict);
    if !strict.is_empty() {
        return Err(ParseError::Strict(strict));
    }

    let rules = config.problems();
    if !rules.is_empty() {
        return Err(ParseError::Rules(rules));
    }
    Ok(config)
}

/// Compares what the file holds with what the type read from it.
fn strict_problems(written: &Value, read: &Value, path: &str, problems: &mut Vec<StrictProblem>) {
    match (written, read) {
        (Value::Object(written), Value::Object(read)) => {
            for (key, value) in written {
                let here = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                match read.get(key) {
                    Some(read) => strict_problems(value, read, &here, problems),
                    None => problems.push(StrictProblem::UnknownField {
                        path: here,
                        suggestion: closest(key, read.keys().map(String::as_str)),
                    }),
                }
            }
        }
        // The only list of a configuration is a set: it is shorter once read
        // exactly when the file repeats a value.
        (Value::Array(written), Value::Array(read)) if written.len() != read.len() => {
            problems.push(StrictProblem::Duplicates {
                path: path.to_owned(),
            });
        }
        _ => {}
    }
}

/// The candidate closest to `key`, when it is close enough to be a typo.
fn closest<'a>(key: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let budget = (key.chars().count() / 3).max(1);
    candidates
        .map(|candidate| (edit_distance(key, candidate), candidate))
        .filter(|(distance, _)| *distance <= budget)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate.to_owned())
}

/// Number of single-character insertions, deletions and substitutions that
/// turn `a` into `b`.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();

    for (i, from) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, to) in b.iter().enumerate() {
            let substitution = diagonal + usize::from(from != *to);
            diagonal = row[j + 1];
            row[j + 1] = substitution.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    row[b.len()]
}

/// Whether `stored`, a configuration as the referee returns it, is the
/// matchup of `sent`. The referee fills every default and draws the seed of
/// a random Red that has none: a drawn seed is not a difference.
#[must_use]
pub fn same_matchup(sent: &TournamentConfig, stored: &TournamentConfig) -> bool {
    differences(sent, stored).is_empty()
}

/// The fields in which `stored` differs from `sent`, for people: one entry
/// per field, e.g. ``rounds: 3, not 20``. A seed drawn by the referee for a
/// random Red sent without one is not a difference.
#[must_use]
pub fn differences(sent: &TournamentConfig, stored: &TournamentConfig) -> Vec<String> {
    let mut stored = stored.clone();
    if sent.red == (RedPlayer::Random { seed: None })
        && matches!(stored.red, RedPlayer::Random { .. })
    {
        stored.red = RedPlayer::Random { seed: None };
    }

    let (Ok(Value::Object(sent)), Ok(Value::Object(stored))) =
        (serde_json::to_value(sent), serde_json::to_value(&stored))
    else {
        return vec!["the configurations cannot be compared".to_owned()];
    };
    sent.iter()
        .filter(|(key, value)| stored.get(*key) != Some(value))
        .map(|(key, value)| {
            let other = stored.get(key).cloned().unwrap_or(Value::Null);
            format!("{key}: {value}, not {other}")
        })
        .collect()
}

/// One matchup to play: a configuration file, read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchupFile {
    /// Short name of the matchup, taken from the file name without its
    /// extension. It names the exports and the entry of the state file.
    pub label: String,
    /// The file, as given on the command line.
    pub path: PathBuf,
    /// The configuration that is sent to the referee: the file, with the
    /// overrides of the command line applied.
    pub config: TournamentConfig,
    /// `rounds` as the file says, whatever the command line overrides. A
    /// shortened run (the cost dry run) is extrapolated to this number.
    pub file_rounds: u32,
}

impl MatchupFile {
    /// Whether the command line changed the number of rounds of the file.
    #[must_use]
    pub const fn is_shortened(&self) -> bool {
        self.config.rounds != self.file_rounds
    }
}

/// Why a configuration file cannot be used.
#[derive(Debug, Error)]
pub enum ConfigFileError {
    /// The file cannot be read.
    #[error("cannot read {}: {source}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// What the system answered.
        source: std::io::Error,
    },
    /// The content is not an acceptable configuration.
    #[error("{} is not a valid tournament configuration (TOML): {error}", path.display())]
    Invalid {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        error: ParseError,
    },
    /// The file name cannot name the exports.
    #[error(
        "{}: the file name without its extension names the exports, so it must be made of \
         letters, digits, `-`, `_` and `.` only",
        path.display()
    )]
    Label {
        /// The file.
        path: PathBuf,
    },
}

/// Reads and checks one configuration file.
///
/// # Errors
///
/// See [`ConfigFileError`].
pub fn load(path: &Path) -> Result<MatchupFile, ConfigFileError> {
    let label = label_of(path).ok_or_else(|| ConfigFileError::Label {
        path: path.to_owned(),
    })?;
    let text = std::fs::read_to_string(path).map_err(|source| ConfigFileError::Read {
        path: path.to_owned(),
        source,
    })?;
    let config = parse(&text).map_err(|error| ConfigFileError::Invalid {
        path: path.to_owned(),
        error,
    })?;

    Ok(MatchupFile {
        label,
        path: path.to_owned(),
        file_rounds: config.rounds,
        config,
    })
}

/// The label a file gives its matchup, when its name can be one.
fn label_of(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let usable = !stem.is_empty()
        && !stem.starts_with('.')
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    usable.then(|| stem.to_owned())
}

/// What the command line changes in the files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    /// Number of rounds to play instead of the file's: the cost dry run
    /// plays 3.
    pub rounds: Option<u32>,
    /// Series to file the tournaments under instead of the file's.
    pub series: Option<String>,
}

/// Why the overrides cannot be applied to a file.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OverrideError {
    /// A shortened matchup would join the series of the full ones.
    #[error(
        "`{label}` belongs to the series `{series}`: a run with another number of rounds would \
         be listed next to the full matchups on the Results screen and count towards the \
         {max} tournaments a series can hold. Pass `--series <label>` to file it elsewhere \
         (for example `--series {series}-dry-run`), or `--series {series}` to keep it there \
         on purpose",
        max = TournamentConfig::MAX_SERIES_TOURNAMENTS
    )]
    RoundsNeedSeries {
        /// The matchup.
        label: String,
        /// The series of its file.
        series: String,
    },
    /// The configuration breaks a rule once the overrides are applied.
    #[error("`{label}` with the options of the command line: {}", join(problems))]
    Rules {
        /// The matchup.
        label: String,
        /// The broken rules.
        problems: Vec<ConfigError>,
    },
}

/// Applies the overrides of the command line to a file and checks the
/// result.
///
/// # Errors
///
/// See [`OverrideError`].
pub fn apply(mut file: MatchupFile, overrides: &Overrides) -> Result<MatchupFile, OverrideError> {
    if let Some(rounds) = overrides.rounds {
        if rounds != file.file_rounds && overrides.series.is_none() {
            if let Some(series) = &file.config.series {
                return Err(OverrideError::RoundsNeedSeries {
                    label: file.label,
                    series: series.clone(),
                });
            }
        }
        file.config.rounds = rounds;
    }
    if let Some(series) = &overrides.series {
        file.config.series = Some(series.clone());
    }

    let problems = file.config.problems();
    if !problems.is_empty() {
        return Err(OverrideError::Rules {
            label: file.label,
            problems,
        });
    }
    Ok(file)
}

/// Why a list of files cannot be run together.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlanError {
    /// Two files would write the same exports.
    #[error("two configuration files are named `{label}`: their exports would collide")]
    DuplicateLabel {
        /// The label they share.
        label: String,
    },
    /// A file is named like the exports of the whole series.
    #[error("a configuration file cannot be named `{SERIES_LABEL}`: that name is kept for the exports of the whole series")]
    ReservedLabel,
    /// A matchup of a series has no series.
    #[error(
        "`{label}` has no `series`: the matchups of a series are compared because they share one"
    )]
    NoSeries {
        /// The matchup.
        label: String,
    },
    /// The matchups do not share one series.
    #[error("`{label}` is in the series `{found}` but `{first_label}` is in `{expected}`: the matchups of a series share one")]
    MixedSeries {
        /// The first matchup.
        first_label: String,
        /// Its series.
        expected: String,
        /// The matchup that differs.
        label: String,
        /// Its series.
        found: String,
    },
    /// More matchups than a series can hold.
    #[error("{count} matchups, but a series holds at most {max} tournaments", max = TournamentConfig::MAX_SERIES_TOURNAMENTS)]
    TooMany {
        /// Number of files given.
        count: usize,
    },
}

/// Checks that the labels of `files` can name exports side by side.
///
/// # Errors
///
/// [`PlanError::DuplicateLabel`] or [`PlanError::ReservedLabel`].
pub fn check_labels(files: &[MatchupFile]) -> Result<(), PlanError> {
    for (index, file) in files.iter().enumerate() {
        if file.label == SERIES_LABEL {
            return Err(PlanError::ReservedLabel);
        }
        if files[..index].iter().any(|other| other.label == file.label) {
            return Err(PlanError::DuplicateLabel {
                label: file.label.clone(),
            });
        }
    }
    Ok(())
}

/// Checks that `files` are the matchups of one series and returns its name.
///
/// # Errors
///
/// See [`PlanError`].
pub fn check_series(files: &[MatchupFile]) -> Result<String, PlanError> {
    check_labels(files)?;
    if files.len() > TournamentConfig::MAX_SERIES_TOURNAMENTS {
        return Err(PlanError::TooMany { count: files.len() });
    }

    let mut first: Option<(&str, &str)> = None;
    for file in files {
        let Some(series) = file.config.series.as_deref() else {
            return Err(PlanError::NoSeries {
                label: file.label.clone(),
            });
        };
        match first {
            None => first = Some((&file.label, series)),
            Some((first_label, expected)) if expected != series => {
                return Err(PlanError::MixedSeries {
                    first_label: first_label.to_owned(),
                    expected: expected.to_owned(),
                    label: file.label.clone(),
                    found: series.to_owned(),
                });
            }
            Some(_) => {}
        }
    }
    Ok(first
        .map(|(_, series)| series.to_owned())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use common::read_api::{
        AiPlayer, BlueBudget, BluePlayer, ConfigError, Connection, RedPlayer, TournamentConfig,
    };
    use common::{FaultKind, Side};

    use super::{
        apply, check_labels, check_series, differences, edit_distance, load, parse, same_matchup,
        ConfigFileError, MatchupFile, OverrideError, Overrides, ParseError, PlanError,
        StrictProblem,
    };
    use crate::testing::TempDir;

    const FULL: &str = r#"
        # Every field of a configuration.
        name = "Red AI vs Blue runbook"
        series = "december-eval"
        red = { kind = "ai", model = "claude-sonnet-5-5", connection = "api_credits" }
        blue = { kind = "runbook" }
        rounds = 20
        max_round_duration_ms = 600000
        blue_budget = { tool_calls = 30, actions = 4 }
        faults = ["pod_kill", "network_latency", "packet_loss", "http_error", "cpu_stress", "memory_stress", "bad_config", "scale_to_zero"]
    "#;

    fn unknown(path: &str, suggestion: Option<&str>) -> StrictProblem {
        StrictProblem::UnknownField {
            path: path.to_owned(),
            suggestion: suggestion.map(str::to_owned),
        }
    }

    fn strict(text: &str) -> Vec<StrictProblem> {
        match parse(text) {
            Err(ParseError::Strict(problems)) => problems,
            other => panic!("expected strict problems, got {other:?}"),
        }
    }

    fn rules(text: &str) -> Vec<ConfigError> {
        match parse(text) {
            Err(ParseError::Rules(problems)) => problems,
            other => panic!("expected broken rules, got {other:?}"),
        }
    }

    fn file(label: &str, series: Option<&str>) -> MatchupFile {
        let config = TournamentConfig {
            series: series.map(str::to_owned),
            ..TournamentConfig::default()
        };
        MatchupFile {
            label: label.to_owned(),
            path: format!("{label}.toml").into(),
            file_rounds: config.rounds,
            config,
        }
    }

    #[test]
    fn a_file_with_every_field_is_read_as_the_shared_type() {
        let config = parse(FULL).unwrap();

        assert_eq!(
            config,
            TournamentConfig {
                name: Some("Red AI vs Blue runbook".to_owned()),
                series: Some("december-eval".to_owned()),
                ..TournamentConfig::new(
                    RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5")),
                    BluePlayer::Runbook,
                )
            }
        );
    }

    #[test]
    fn a_short_file_takes_the_defaults_of_the_contract() {
        let config = parse(
            r#"
            red = { kind = "random", seed = 42 }
            blue = { kind = "ai", model = "llama3.3", connection = "local_ollama" }
            "#,
        )
        .unwrap();

        assert_eq!(config.red, RedPlayer::Random { seed: Some(42) });
        assert_eq!(
            config.blue,
            BluePlayer::Ai(AiPlayer {
                model: "llama3.3".to_owned(),
                connection: Connection::LocalOllama,
            })
        );
        assert_eq!(config.name, None);
        assert_eq!(config.series, None);
        assert_eq!(config.rounds, 20);
        assert_eq!(config.max_round_duration_ms, 600_000);
        assert_eq!(config.blue_budget, BlueBudget::default());
        assert_eq!(config.faults.len(), FaultKind::ALL.len());
    }

    #[test]
    fn a_misspelled_field_is_refused_with_the_field_it_resembles() {
        let text = FULL.replace("rounds = 20", "round = 3");

        assert_eq!(strict(&text), [unknown("round", Some("rounds"))]);
        assert_eq!(
            parse(&text).unwrap_err().to_string(),
            "unknown field `round` (did you mean `rounds`?)"
        );
    }

    #[test]
    fn an_unknown_field_is_refused_at_any_depth() {
        let nested = FULL.replace("tool_calls = 30", "tool_call = 30");
        let foreign = FULL.replace("rounds = 20", "rounds = 20\n        timeout = 5");

        assert_eq!(
            strict(&nested),
            [unknown("blue_budget.tool_call", Some("tool_calls"))]
        );
        assert_eq!(strict(&foreign), [unknown("timeout", None)]);
    }

    #[test]
    fn a_field_of_another_player_kind_is_refused() {
        let runbook_with_model = FULL.replace(
            r#"{ kind = "runbook" }"#,
            r#"{ kind = "runbook", model = "claude-opus-5-5" }"#,
        );
        let ai_with_seed = FULL.replace(
            r#"connection = "api_credits" }"#,
            r#"connection = "api_credits", seed = 42 }"#,
        );

        assert_eq!(strict(&runbook_with_model), [unknown("blue.model", None)]);
        assert_eq!(strict(&ai_with_seed), [unknown("red.seed", None)]);
    }

    #[test]
    fn a_key_that_slid_under_a_table_header_is_refused() {
        let text = r#"
            red = { kind = "random", seed = 1 }
            blue = { kind = "runbook" }

            [blue_budget]
            tool_calls = 30
            rounds = 3
        "#;

        assert_eq!(strict(text), [unknown("blue_budget.rounds", None)]);
    }

    #[test]
    fn every_unknown_field_is_listed() {
        let text = FULL
            .replace("rounds = 20", "round = 20")
            .replace("series =", "serie =");

        assert_eq!(
            strict(&text),
            [
                unknown("round", Some("rounds")),
                unknown("serie", Some("series"))
            ]
        );
    }

    #[test]
    fn a_fault_listed_twice_is_refused() {
        let text = FULL.replace(r#""scale_to_zero"]"#, r#""scale_to_zero", "pod_kill"]"#);

        assert_eq!(
            strict(&text),
            [StrictProblem::Duplicates {
                path: "faults".to_owned()
            }]
        );
    }

    #[test]
    fn what_is_not_a_configuration_is_a_syntax_error_with_its_line() {
        let missing_player = "blue = { kind = \"runbook\" }";
        let unknown_fault = FULL.replace("\"pod_kill\"", "\"pod_kil\"");
        let wrong_type = FULL.replace("rounds = 20", "rounds = \"twenty\"");
        let wrong_side = FULL.replace(r#"{ kind = "runbook" }"#, r#"{ kind = "random" }"#);
        let not_toml = "{ \"red\": { \"kind\": \"random\" } }";

        for text in [
            missing_player,
            &unknown_fault,
            &wrong_type,
            &wrong_side,
            not_toml,
        ] {
            assert!(
                matches!(parse(text), Err(ParseError::Syntax(_))),
                "{text} => {:?}",
                parse(text)
            );
        }
        let message = parse(&wrong_type).unwrap_err().to_string();
        assert!(message.contains("line 7"), "{message}");
    }

    #[test]
    fn each_shape_rule_of_the_contract_is_applied() {
        let cases = [
            (
                FULL.replace("\"december-eval\"", "\" \""),
                ConfigError::Label { field: "series" },
            ),
            (
                FULL.replace(
                    "\"Red AI vs Blue runbook\"",
                    &format!("\"{}\"", "x".repeat(65)),
                ),
                ConfigError::Label { field: "name" },
            ),
            (
                FULL.replace("\"claude-sonnet-5-5\"", "\"\""),
                ConfigError::BlankModel { side: Side::Red },
            ),
            (
                FULL.replace("rounds = 20", "rounds = 0"),
                ConfigError::Rounds { rounds: 0 },
            ),
            (
                FULL.replace("rounds = 20", "rounds = 21"),
                ConfigError::Rounds { rounds: 21 },
            ),
            (
                FULL.replace(
                    "max_round_duration_ms = 600000",
                    "max_round_duration_ms = 0",
                ),
                ConfigError::RoundDuration,
            ),
            (
                FULL.replace("tool_calls = 30", "tool_calls = 0"),
                ConfigError::ToolCalls,
            ),
        ];

        for (text, problem) in cases {
            assert_eq!(rules(&text), [problem]);
        }

        let no_fault = r#"
            red = { kind = "random" }
            blue = { kind = "runbook" }
            faults = []
        "#;
        assert_eq!(rules(no_fault), [ConfigError::NoFault]);
    }

    #[test]
    fn every_broken_rule_is_listed() {
        let text = FULL
            .replace("rounds = 20", "rounds = 40")
            .replace("tool_calls = 30", "tool_calls = 0");

        assert_eq!(
            parse(&text).unwrap_err().to_string(),
            "rounds must be between 1 and 20, got 40; blue_budget.tool_calls must be at least 1"
        );
    }

    #[test]
    fn edit_distance_counts_single_character_edits() {
        assert_eq!(edit_distance("rounds", "rounds"), 0);
        assert_eq!(edit_distance("round", "rounds"), 1);
        assert_eq!(edit_distance("ruonds", "rounds"), 2);
        assert_eq!(edit_distance("", "red"), 3);
        assert_eq!(edit_distance("blue", ""), 4);
    }

    #[test]
    fn load_names_the_matchup_after_the_file() {
        let dir = TempDir::new("config-load");
        let path = dir.path().join("2-red-ai-vs-blue-runbook.toml");
        std::fs::write(&path, FULL).unwrap();

        let file = load(&path).unwrap();

        assert_eq!(file.label, "2-red-ai-vs-blue-runbook");
        assert_eq!(file.path, path);
        assert_eq!(file.file_rounds, 20);
        assert_eq!(file.config, parse(FULL).unwrap());
        assert!(!file.is_shortened());
    }

    #[test]
    fn load_reports_the_file_that_is_wrong() {
        let dir = TempDir::new("config-load-errors");
        let typo = dir.path().join("typo.toml");
        std::fs::write(&typo, FULL.replace("rounds = 20", "round = 3")).unwrap();
        let spaced = dir.path().join("my config.toml");
        std::fs::write(&spaced, FULL).unwrap();
        let missing = dir.path().join("missing.toml");

        let error = load(&typo).unwrap_err();
        assert!(matches!(error, ConfigFileError::Invalid { .. }));
        assert!(error.to_string().contains("typo.toml"), "{error}");
        assert!(
            error.to_string().contains("did you mean `rounds`?"),
            "{error}"
        );
        assert!(matches!(load(&spaced), Err(ConfigFileError::Label { .. })));
        assert!(matches!(load(&missing), Err(ConfigFileError::Read { .. })));
        assert!(matches!(
            load(Path::new(".toml")),
            Err(ConfigFileError::Label { .. })
        ));
    }

    #[test]
    fn overrides_change_the_rounds_and_the_series_and_keep_the_rounds_of_the_file() {
        let overrides = Overrides {
            rounds: Some(3),
            series: Some("december-eval-dry-run".to_owned()),
        };

        let shortened = apply(file("a", Some("december-eval")), &overrides).unwrap();

        assert_eq!(shortened.config.rounds, 3);
        assert_eq!(shortened.file_rounds, 20);
        assert!(shortened.is_shortened());
        assert_eq!(
            shortened.config.series.as_deref(),
            Some("december-eval-dry-run")
        );
        assert_eq!(
            apply(file("a", Some("december-eval")), &Overrides::default()).unwrap(),
            file("a", Some("december-eval"))
        );
    }

    #[test]
    fn a_shortened_matchup_does_not_join_the_series_of_the_full_ones_by_accident() {
        let rounds_only = Overrides {
            rounds: Some(3),
            series: None,
        };
        let same_rounds = Overrides {
            rounds: Some(20),
            series: None,
        };

        assert_eq!(
            apply(file("a", Some("december-eval")), &rounds_only),
            Err(OverrideError::RoundsNeedSeries {
                label: "a".to_owned(),
                series: "december-eval".to_owned(),
            })
        );
        // Nothing to protect: no series, or the number of rounds of the file.
        assert_eq!(
            apply(file("a", None), &rounds_only).unwrap().config.rounds,
            3
        );
        assert!(apply(file("a", Some("december-eval")), &same_rounds).is_ok());
    }

    #[test]
    fn overrides_are_checked_against_the_rules() {
        let too_long = Overrides {
            rounds: Some(21),
            series: Some(" ".to_owned()),
        };

        assert_eq!(
            apply(file("a", None), &too_long),
            Err(OverrideError::Rules {
                label: "a".to_owned(),
                problems: vec![
                    ConfigError::Label { field: "series" },
                    ConfigError::Rounds { rounds: 21 },
                ],
            })
        );
    }

    #[test]
    fn labels_must_be_distinct_and_not_reserved() {
        assert_eq!(check_labels(&[file("a", None), file("b", None)]), Ok(()));
        assert_eq!(
            check_labels(&[file("a", None), file("a", None)]),
            Err(PlanError::DuplicateLabel {
                label: "a".to_owned()
            })
        );
        assert_eq!(
            check_labels(&[file("series", None)]),
            Err(PlanError::ReservedLabel)
        );
    }

    #[test]
    fn the_matchups_of_a_series_share_one_series() {
        let series = Some("december-eval");

        assert_eq!(
            check_series(&[file("a", series), file("b", series)]),
            Ok("december-eval".to_owned())
        );
        assert_eq!(
            check_series(&[file("a", series), file("b", None)]),
            Err(PlanError::NoSeries {
                label: "b".to_owned()
            })
        );
        assert_eq!(
            check_series(&[file("a", series), file("b", Some("other"))]),
            Err(PlanError::MixedSeries {
                first_label: "a".to_owned(),
                expected: "december-eval".to_owned(),
                label: "b".to_owned(),
                found: "other".to_owned(),
            })
        );
        assert_eq!(
            check_series(&[file("a", series), file("a", series)]),
            Err(PlanError::DuplicateLabel {
                label: "a".to_owned()
            })
        );

        let nine: Vec<_> = (0..9).map(|n| file(&format!("m{n}"), series)).collect();
        assert_eq!(check_series(&nine), Err(PlanError::TooMany { count: 9 }));
    }

    #[test]
    fn a_stored_configuration_is_compared_field_by_field() {
        let sent = TournamentConfig::default();
        let stored = TournamentConfig {
            rounds: 3,
            series: Some("other".to_owned()),
            ..sent.clone()
        };

        assert!(same_matchup(&sent, &sent.clone()));
        assert!(!same_matchup(&sent, &stored));
        assert_eq!(
            differences(&sent, &stored),
            ["rounds: 20, not 3", "series: null, not \"other\""]
        );
    }

    #[test]
    fn a_seed_drawn_by_the_referee_is_not_a_difference() {
        let without = TournamentConfig::new(RedPlayer::Random { seed: None }, BluePlayer::Runbook);
        let drawn = TournamentConfig::new(RedPlayer::Random { seed: Some(7) }, BluePlayer::Runbook);
        let fixed =
            TournamentConfig::new(RedPlayer::Random { seed: Some(42) }, BluePlayer::Runbook);

        assert!(same_matchup(&without, &drawn));
        assert!(!same_matchup(&fixed, &drawn));
        assert_eq!(
            differences(&fixed, &drawn),
            ["red: {\"kind\":\"random\",\"seed\":42}, not {\"kind\":\"random\",\"seed\":7}"]
        );
        let ai = TournamentConfig::default();
        assert!(!same_matchup(&without, &ai));
    }
}
