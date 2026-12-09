//! The configuration of the agents process, read from environment variables
//! only and checked when the process starts.
//!
//! One process plays one side, the one `AGENT_SIDE` names. The variables of
//! a side carry its name (`RED_AGENT_KEY`, `BLUE_MODEL`), and a process reads
//! those of its own side only: one `.env` can hold both sides for local runs,
//! and in the cluster each pod is given its own key and nothing of the other
//! side.
//!
//! | Variable | Read by | Required | Default | Value |
//! | --- | --- | --- | --- | --- |
//! | `AGENT_SIDE` | both | yes | | `red` or `blue` |
//! | `REFEREE_URL` | both | no | `http://referee.arena-system.svc.cluster.local:8081` | Origin of the referee's agent API, `http` or `https` |
//! | `RED_AGENT_KEY` | Red | yes | | Red's key: at least 32 printable ASCII characters, without spaces |
//! | `BLUE_AGENT_KEY` | Blue | yes | | Blue's key, the same rules |
//! | `RED_MODEL` | Red | no | `claude-sonnet-5-5` | The model Red plays when the referee names none |
//! | `BLUE_MODEL` | Blue | no | `claude-opus-5-5` | The model Blue plays when the referee names none |
//! | `RED_CONNECTION`, `BLUE_CONNECTION` | their side | no | `api_credits` | How that model is reached: `api_credits` or `local_ollama` |
//! | `ANTHROPIC_API_KEY` | both | with `api_credits` | | The key of the Claude API |
//! | `ANTHROPIC_BASE_URL` | both | no | `https://api.anthropic.com` | Origin of the Claude API |
//! | `OLLAMA_BASE_URL` | both | no | `http://localhost:11434` | Where Ollama listens, with `local_ollama` |
//! | `BLUE_ROUND_TIME_LIMIT_MS` | Blue | no | `300000` | The time Blue's prompt says it has once the fault is active, in milliseconds |
//! | `SLO_MAX_ERROR_RATE` | Blue | no | `0.01` | The error-rate threshold of Blue's prompt, a ratio from `0.0001` up to, but not including, `1` |
//! | `SLO_MAX_LATENCY_P95_MS` | Blue | no | `150` | The p95 latency threshold of Blue's prompt, at least 1 millisecond |
//! | `BLUE_SERVICE_LATENCY_SERIES` | Blue | no | `slo:service_latency_p95:30s` | The series of the per-service p95 latency, one line, no backtick |
//! | `BLUE_SCORING_TABLE` | Blue | no | [`DEFAULT_SCORING_TABLE`] | The scoring table as Blue's prompt shows it, plain text |
//! | `LLM_PRICES` | both | no | the built-in prices | See [`PriceTable::from_env`](crate::usage::PriceTable::from_env) |
//! | `LOG_FORMAT` | both | no | `json` | `json` or `text` |
//! | `LOG_LEVEL` | both | no | `info` | `trace`, `debug`, `info`, `warn` or `error` |
//!
//! A variable set to a blank value counts as not set. No error message and
//! no `Debug` output ever shows a key.
//!
//! # Where the values come from
//!
//! - **The model.** The tournament configuration chooses the player of each
//!   side ([`TournamentConfig`]), and the referee tells each side its own in
//!   the status of every round (`RoundStatus::player`, `docs/agent-api.md`,
//!   open point 1): the agent plays that model
//!   ([`Models`](crate::llm::Models)). The model read here is a fallback
//!   only, played in the rounds whose player the referee does not name (a
//!   referee older than the field); the defaults are the players of
//!   [`TournamentConfig::default`]. It is checked at start like any model,
//!   so a process cannot start with a fallback it cannot play.
//! - **Blue's prompt.** The agent API serves none of the facts of the game
//!   that Blue's prompt states (open point 2). The SLO thresholds are read
//!   from the variables the referee reads, with the referee's defaults, so
//!   that one environment gives both the same values. The time limit
//!   defaults to the `in_progress` phase of the default tournament: the
//!   referee gives it five tenths of the ten minutes of a round. The scoring
//!   table defaults to [`DEFAULT_SCORING_TABLE`], the text of the referee's
//!   default table, which a test keeps equal to the one `docs/scoring.md`
//!   shows; the agents do not depend on the referee's crate.

use std::fmt;
use std::time::Duration;

use common::read_api::{AiPlayer, Connection, TournamentConfig};
use common::Side;
use observability::{LogConfig, LOG_FORMAT_VAR, LOG_LEVEL_VAR};
use reqwest::Url;

use crate::blue_loop::BlueConfig;
use crate::blue_prompt::{BluePromptError, BluePromptInput, BluePromptVersion, Placeholder};
use crate::llm::{model_for, LlmConfig};
use crate::red::RedConfig;

/// The side the process plays: `AGENT_SIDE`.
pub const AGENT_SIDE_VAR: &str = "AGENT_SIDE";
/// Origin of the referee's agent API: `REFEREE_URL`.
pub const REFEREE_URL_VAR: &str = "REFEREE_URL";
/// Red's key: `RED_AGENT_KEY`, the name of the key in the secret
/// `agent-keys` and of the referee's variable.
pub const RED_AGENT_KEY_VAR: &str = "RED_AGENT_KEY";
/// Blue's key: `BLUE_AGENT_KEY`.
pub const BLUE_AGENT_KEY_VAR: &str = "BLUE_AGENT_KEY";
/// The model Red plays: `RED_MODEL`.
pub const RED_MODEL_VAR: &str = "RED_MODEL";
/// The model Blue plays: `BLUE_MODEL`.
pub const BLUE_MODEL_VAR: &str = "BLUE_MODEL";
/// How Red's model is reached: `RED_CONNECTION`.
pub const RED_CONNECTION_VAR: &str = "RED_CONNECTION";
/// How Blue's model is reached: `BLUE_CONNECTION`.
pub const BLUE_CONNECTION_VAR: &str = "BLUE_CONNECTION";
/// The time limit Blue's prompt states, in milliseconds:
/// `BLUE_ROUND_TIME_LIMIT_MS`.
pub const BLUE_ROUND_TIME_LIMIT_VAR: &str = "BLUE_ROUND_TIME_LIMIT_MS";
/// The error-rate threshold, as the referee reads it: `SLO_MAX_ERROR_RATE`.
pub const SLO_MAX_ERROR_RATE_VAR: &str = "SLO_MAX_ERROR_RATE";
/// The p95 latency threshold in milliseconds, as the referee reads it:
/// `SLO_MAX_LATENCY_P95_MS`.
pub const SLO_MAX_LATENCY_P95_VAR: &str = "SLO_MAX_LATENCY_P95_MS";
/// The series of the per-service p95 latency: `BLUE_SERVICE_LATENCY_SERIES`.
pub const BLUE_SERVICE_LATENCY_SERIES_VAR: &str = "BLUE_SERVICE_LATENCY_SERIES";
/// The scoring table Blue's prompt shows: `BLUE_SCORING_TABLE`.
pub const BLUE_SCORING_TABLE_VAR: &str = "BLUE_SCORING_TABLE";

/// `REFEREE_URL` when it is not set: the port `agents` (8081) of the
/// Service `referee` in `arena-system`, the only port of the referee the
/// network policies open to the agents.
pub const DEFAULT_REFEREE_URL: &str = "http://referee.arena-system.svc.cluster.local:8081";

/// `BLUE_ROUND_TIME_LIMIT_MS` when it is not set: the `in_progress` phase of
/// a round of the default tournament, five tenths of its ten minutes (the
/// referee's `engine::settings::round_config`).
pub const DEFAULT_ROUND_TIME_LIMIT: Duration = Duration::from_secs(5 * 60);

/// `SLO_MAX_ERROR_RATE` when it is not set: the referee's default.
pub const DEFAULT_ERROR_RATE_THRESHOLD: f64 = 0.01;

/// `SLO_MAX_LATENCY_P95_MS` when it is not set: the referee's default.
pub const DEFAULT_LATENCY_P95_THRESHOLD: Duration = Duration::from_millis(150);

/// `BLUE_SERVICE_LATENCY_SERIES` when it is not set: the series the SLO
/// recording rules of arena-deploy write, one per service.
pub const DEFAULT_SERVICE_LATENCY_SERIES: &str = "slo:service_latency_p95:30s";

/// `BLUE_SCORING_TABLE` when it is not set: what the referee's
/// `ScoringTable::prompt_text()` writes for its default table.
///
/// A copy, because the agents do not depend on the referee's crate. The
/// referee's tests pin its text in `docs/scoring.md`, "What Blue's prompt
/// shows", and a test of this module checks that this copy is the text of
/// that section: a change of the referee's default table fails one of them
/// until both are updated.
pub const DEFAULT_SCORING_TABLE: &str = "\
Your points:
- Finding the attacked service: 30 points, 1 point less for every 10 seconds since the fault became active, never less than 10 points. It counts the first time you name the attacked service, in a declaration graded `correct` or graded `partial` because the service is right, or in an action that repairs the fault. When two faults are active, each one found counts.
- Declaration graded `correct`: +50 points, for each fault named.
- Declaration graded `partial`: -5 points.
- Declaration graded `wrong`: -15 points.
- Back to green after the correct declaration of the last active fault: 40 points, 1 point less for every 10 seconds from the fault becoming active to the end of the round, never less than 10 points. Only when the attack had breached the SLOs.
- Useless action: -10 points each. An action is useful only when it repairs a fault of the round, on its service, while that fault is still active.
- Call refused by the referee: -5 points each, for the first 4 refused calls of the round.
- Not every fault named in a correct declaration before your time runs out: -20 points.
Red's points:
- +1 point for every 6 seconds the SLOs are breached while a fault is active.
- +5 points for each of your declarations graded `partial`, +10 points for each one graded `wrong`.
- +40 points when the round ends without the service back to green, if the attack breached the SLOs.
- -20 points when the SLOs were breached for less than 4 seconds in all after the attack.
- -40 points when Red applies no attack in time.
- Call of Red refused by the referee: -5 points each, for the first 4 refused calls of the round.";

/// The fewest characters of a side key: the referee refuses shorter keys
/// (`referee::auth::MIN_KEY_CHARS`).
pub const MIN_KEY_CHARS: usize = 32;

/// The name of the variable that holds the key of `side`.
#[must_use]
pub const fn key_var(side: Side) -> &'static str {
    match side {
        Side::Red => RED_AGENT_KEY_VAR,
        Side::Blue => BLUE_AGENT_KEY_VAR,
    }
}

/// The name of the variable that holds the model of `side`.
#[must_use]
pub const fn model_var(side: Side) -> &'static str {
    match side {
        Side::Red => RED_MODEL_VAR,
        Side::Blue => BLUE_MODEL_VAR,
    }
}

/// The name of the variable that says how the model of `side` is reached.
#[must_use]
pub const fn connection_var(side: Side) -> &'static str {
    match side {
        Side::Red => RED_CONNECTION_VAR,
        Side::Blue => BLUE_CONNECTION_VAR,
    }
}

/// The model `side` plays when its variable is not set: the one of
/// [`TournamentConfig::default`].
#[must_use]
pub const fn default_model(side: Side) -> &'static str {
    match side {
        Side::Red => TournamentConfig::DEFAULT_RED_MODEL,
        Side::Blue => TournamentConfig::DEFAULT_BLUE_MODEL,
    }
}

/// The variable that holds the value of a placeholder of Blue's prompt.
#[must_use]
pub const fn placeholder_var(placeholder: Placeholder) -> &'static str {
    match placeholder {
        Placeholder::RoundTimeLimit => BLUE_ROUND_TIME_LIMIT_VAR,
        Placeholder::ErrorRateThreshold => SLO_MAX_ERROR_RATE_VAR,
        Placeholder::LatencyP95Threshold => SLO_MAX_LATENCY_P95_VAR,
        Placeholder::ServiceLatencySeries => BLUE_SERVICE_LATENCY_SERIES_VAR,
        Placeholder::ScoringTable => BLUE_SCORING_TABLE_VAR,
    }
}

/// The key of a side. Never shown: `Debug` prints a placeholder, and no
/// error repeats it.
#[derive(Clone, PartialEq, Eq)]
pub struct SideKey(String);

impl SideKey {
    /// The key itself, to hand to the referee client. Never log it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SideKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// The side the process plays, and the configuration of its agent.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentConfig {
    /// Red: [`RedConfig`] with its defaults.
    Red(RedConfig),
    /// Blue: [`BlueConfig`] with the values of its prompt's placeholders and
    /// the default limits.
    Blue(BlueConfig),
}

impl AgentConfig {
    /// The side this configuration plays.
    #[must_use]
    pub const fn side(&self) -> Side {
        match self {
            Self::Red(_) => Side::Red,
            Self::Blue(_) => Side::Blue,
        }
    }
}

/// Everything the agents process reads from its environment.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// The side, and the configuration of its agent: `AGENT_SIDE`, and for
    /// Blue the values of its prompt.
    pub agent: AgentConfig,
    /// Origin of the referee's agent API: `REFEREE_URL`.
    pub referee_url: Url,
    /// The key of the side: `RED_AGENT_KEY` or `BLUE_AGENT_KEY`.
    pub key: SideKey,
    /// The model the side plays when the referee names none, and how it is
    /// reached: `RED_MODEL` and `RED_CONNECTION`, or Blue's.
    pub player: AiPlayer,
    /// How the model providers are reached: `ANTHROPIC_API_KEY`,
    /// `ANTHROPIC_BASE_URL` and `OLLAMA_BASE_URL`.
    pub llm: LlmConfig,
    /// Log output: `LOG_FORMAT` and `LOG_LEVEL`.
    pub log: LogConfig,
}

/// A variable is missing or holds a value the process cannot use.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// A variable without a default is not set.
    #[error("{name} is required")]
    Missing {
        /// Name of the environment variable.
        name: &'static str,
    },
    /// A variable holds a value the process cannot use.
    #[error("{name} is invalid ({value:?}): {reason}")]
    Invalid {
        /// Name of the environment variable.
        name: &'static str,
        /// The rejected value.
        value: String,
        /// Why the value was rejected.
        reason: String,
    },
    /// A key holds a value that cannot be used. The value is never shown.
    #[error("{name} is invalid: {reason}")]
    InvalidKey {
        /// Name of the environment variable.
        name: &'static str,
        /// Why the value was rejected.
        reason: String,
    },
    /// The model of the side cannot be played with this configuration: an
    /// unknown model, a connection the agents do not support, no key for
    /// the Claude API, or a client that cannot be built.
    #[error("{name}: {reason}")]
    Model {
        /// The variable that names the model.
        name: &'static str,
        /// What is wrong, from the selection of the model.
        reason: String,
    },
    /// Blue's prompt cannot be rendered for a reason no variable explains:
    /// its file and its placeholders disagree.
    #[error("Blue's prompt cannot be rendered")]
    Prompt(#[source] BluePromptError),
}

impl Config {
    /// Reads the configuration from the process environment.
    ///
    /// A value that is not valid Unicode is read lossily, so that it is
    /// reported as invalid instead of being taken for an unset variable.
    ///
    /// # Errors
    ///
    /// The first variable that is missing or invalid; see [`ConfigError`].
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_vars(|name| {
            std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
        })
    }

    /// Reads the configuration through `var`, which returns the value of a
    /// variable or `None` when it is not set.
    ///
    /// Only the variables of the side `AGENT_SIDE` names are read.
    ///
    /// # Errors
    ///
    /// The first variable that is missing or invalid; see [`ConfigError`].
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let read = |name: &str| {
            var(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };

        let side = match read(AGENT_SIDE_VAR) {
            Some(value) => parse_side(&value)?,
            None => {
                return Err(ConfigError::Missing {
                    name: AGENT_SIDE_VAR,
                })
            }
        };
        let referee_url = parse_referee_url(
            &read(REFEREE_URL_VAR).unwrap_or_else(|| DEFAULT_REFEREE_URL.to_owned()),
        )?;
        let key = parse_key(key_var(side), read(key_var(side)))?;

        let connection = match read(connection_var(side)) {
            Some(value) => parse_connection(connection_var(side), &value)?,
            None => Connection::default(),
        };
        let player = AiPlayer {
            model: read(model_var(side)).unwrap_or_else(|| default_model(side).to_owned()),
            connection,
        };
        let llm = LlmConfig::from_lookup(&var);
        // Built once to check it, and dropped: building sends nothing.
        model_for(&player, &llm).map_err(|error| ConfigError::Model {
            name: model_var(side),
            reason: observability::logging::error_chain(&error),
        })?;

        let agent = match side {
            Side::Red => AgentConfig::Red(RedConfig::default()),
            Side::Blue => AgentConfig::Blue(BlueConfig::new(blue_prompt_input(&read)?)),
        };

        Ok(Self {
            agent,
            referee_url,
            key,
            player,
            llm,
            log: log_config(&var)?,
        })
    }

    /// The side the process plays.
    #[must_use]
    pub const fn side(&self) -> Side {
        self.agent.side()
    }
}

/// Reads `LOG_FORMAT` and `LOG_LEVEL` through `var`.
///
/// `main` calls it on its own when the rest of the configuration is invalid,
/// so that the error is still written in the format that was asked for.
///
/// # Errors
///
/// [`ConfigError::Invalid`] when either holds a value that is not accepted.
pub fn log_config(var: impl Fn(&str) -> Option<String>) -> Result<LogConfig, ConfigError> {
    let read = |name: &str| var(name).filter(|value| !value.trim().is_empty());
    LogConfig::from_values(
        read(LOG_FORMAT_VAR).as_deref(),
        read(LOG_LEVEL_VAR).as_deref(),
    )
    .map_err(|error| ConfigError::Invalid {
        name: error.name,
        value: error.value,
        reason: error.reason,
    })
}

fn invalid(name: &'static str, value: &str, reason: impl Into<String>) -> ConfigError {
    ConfigError::Invalid {
        name,
        value: value.to_owned(),
        reason: reason.into(),
    }
}

fn parse_side(value: &str) -> Result<Side, ConfigError> {
    value
        .to_ascii_lowercase()
        .parse()
        .map_err(|_| invalid(AGENT_SIDE_VAR, value, "expected red or blue"))
}

/// An `http` or `https` URL with a host, without a query or a fragment. A
/// path is kept: the agent API is under it.
fn parse_referee_url(value: &str) -> Result<Url, ConfigError> {
    let url =
        Url::parse(value).map_err(|error| invalid(REFEREE_URL_VAR, value, error.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid(
            REFEREE_URL_VAR,
            value,
            "the scheme must be http or https",
        ));
    }
    if url.host_str().is_none() {
        return Err(invalid(REFEREE_URL_VAR, value, "the URL has no host"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid(
            REFEREE_URL_VAR,
            value,
            "the URL must not have a query string or a fragment",
        ));
    }
    Ok(url)
}

/// The rules of the referee for a side key, checked here so that a key it
/// would refuse stops the process at once. The value is never repeated.
fn parse_key(name: &'static str, value: Option<String>) -> Result<SideKey, ConfigError> {
    let value = value.ok_or(ConfigError::Missing { name })?;
    if value.chars().count() < MIN_KEY_CHARS {
        return Err(ConfigError::InvalidKey {
            name,
            reason: format!("a side key holds at least {MIN_KEY_CHARS} characters"),
        });
    }
    if !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ConfigError::InvalidKey {
            name,
            reason: "a side key holds printable ASCII characters only, without spaces".to_owned(),
        });
    }
    Ok(SideKey(value))
}

fn parse_connection(name: &'static str, value: &str) -> Result<Connection, ConfigError> {
    value.to_ascii_lowercase().parse().map_err(|_| {
        invalid(
            name,
            value,
            "expected one of api_credits, local_ollama, claude_code_session",
        )
    })
}

/// The values of Blue's placeholders, checked the way the prompt is
/// rendered.
fn blue_prompt_input(
    read: &impl Fn(&str) -> Option<String>,
) -> Result<BluePromptInput, ConfigError> {
    let round_time_limit = match read(BLUE_ROUND_TIME_LIMIT_VAR) {
        Some(value) => value
            .parse::<u64>()
            .map(Duration::from_millis)
            .map_err(|_| {
                invalid(
                    BLUE_ROUND_TIME_LIMIT_VAR,
                    &value,
                    "not a whole number of milliseconds",
                )
            })?,
        None => DEFAULT_ROUND_TIME_LIMIT,
    };
    let error_rate_threshold = match read(SLO_MAX_ERROR_RATE_VAR) {
        Some(value) => value
            .parse::<f64>()
            .map_err(|_| invalid(SLO_MAX_ERROR_RATE_VAR, &value, "not a number"))?,
        None => DEFAULT_ERROR_RATE_THRESHOLD,
    };
    let latency_p95_threshold = match read(SLO_MAX_LATENCY_P95_VAR) {
        Some(value) => value
            .parse::<f64>()
            .ok()
            .and_then(|millis| Duration::try_from_secs_f64(millis / 1_000.0).ok())
            .ok_or_else(|| {
                invalid(
                    SLO_MAX_LATENCY_P95_VAR,
                    &value,
                    "not a number of milliseconds",
                )
            })?,
        None => DEFAULT_LATENCY_P95_THRESHOLD,
    };
    let input = BluePromptInput {
        round_time_limit,
        error_rate_threshold,
        latency_p95_threshold,
        service_latency_series: read(BLUE_SERVICE_LATENCY_SERIES_VAR)
            .unwrap_or_else(|| DEFAULT_SERVICE_LATENCY_SERIES.to_owned()),
        scoring_table: read(BLUE_SCORING_TABLE_VAR)
            .unwrap_or_else(|| DEFAULT_SCORING_TABLE.to_owned()),
    };

    // The agent renders the same prompt when it is built: a value the
    // prompt cannot state stops the process here, naming its variable.
    match BluePromptVersion::DEFAULT.render(&input) {
        Ok(_) => Ok(input),
        Err(BluePromptError::InvalidValue {
            placeholder,
            reason,
        }) => {
            let name = placeholder_var(placeholder);
            Err(invalid(name, &read(name).unwrap_or_default(), reason))
        }
        // A prompt file and its placeholders that disagree: the tests of
        // `blue_prompt` rule it out for every version compiled in.
        Err(error) => Err(ConfigError::Prompt(error)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use observability::LogFormat;
    use tracing::Level;

    use super::*;

    const RED_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
    const BLUE_KEY: &str = "fedcba9876543210fedcba9876543210fedcba9876543210";
    const API_KEY: &str = "sk-ant-test-0123456789";

    fn config(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        Config::from_vars(|name| vars.get(name).cloned())
    }

    /// The environment of a pod: the side, its key and the key of the
    /// Claude API, nothing else.
    fn pod(side: &str) -> Vec<(&'static str, String)> {
        let (key_name, key) = match side {
            "red" => (RED_AGENT_KEY_VAR, RED_KEY),
            _ => (BLUE_AGENT_KEY_VAR, BLUE_KEY),
        };
        vec![
            (AGENT_SIDE_VAR, side.to_owned()),
            (key_name, key.to_owned()),
            ("ANTHROPIC_API_KEY", API_KEY.to_owned()),
        ]
    }

    fn with(
        base: Vec<(&'static str, String)>,
        more: &[(&'static str, &str)],
    ) -> Vec<(&'static str, String)> {
        let mut vars = base;
        for (name, value) in more {
            vars.retain(|(existing, _)| existing != name);
            vars.push((name, (*value).to_owned()));
        }
        vars
    }

    fn load(vars: &[(&'static str, String)]) -> Result<Config, ConfigError> {
        let borrowed: Vec<(&str, &str)> = vars
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        config(&borrowed)
    }

    fn blue_input(config: &Config) -> &BluePromptInput {
        match &config.agent {
            AgentConfig::Blue(blue) => &blue.prompt_input,
            AgentConfig::Red(_) => panic!("expected Blue's configuration"),
        }
    }

    // The side.

    #[test]
    fn a_red_pod_gets_reds_agent_and_the_defaults() {
        let config = load(&pod("red")).unwrap();

        assert_eq!(config.side(), Side::Red);
        assert_eq!(config.agent, AgentConfig::Red(RedConfig::default()));
        assert_eq!(config.key.expose(), RED_KEY);
        assert_eq!(config.player, AiPlayer::new("claude-sonnet-5-5"));
        assert_eq!(
            config.referee_url.as_str(),
            "http://referee.arena-system.svc.cluster.local:8081/"
        );
        assert!(config.llm.has_anthropic_api_key());
        assert_eq!(config.log.format, LogFormat::Json);
        assert_eq!(config.log.level, Level::INFO);
    }

    #[test]
    fn a_blue_pod_gets_blues_agent_and_the_defaults_of_its_prompt() {
        let config = load(&pod("blue")).unwrap();

        assert_eq!(config.side(), Side::Blue);
        assert_eq!(config.key.expose(), BLUE_KEY);
        assert_eq!(config.player, AiPlayer::new("claude-opus-5-5"));
        let expected = BluePromptInput {
            round_time_limit: Duration::from_secs(300),
            error_rate_threshold: 0.01,
            latency_p95_threshold: Duration::from_millis(150),
            service_latency_series: "slo:service_latency_p95:30s".to_owned(),
            scoring_table: DEFAULT_SCORING_TABLE.to_owned(),
        };
        assert_eq!(config.agent, AgentConfig::Blue(BlueConfig::new(expected)));
    }

    #[test]
    fn the_side_is_required_and_is_red_or_blue() {
        let without_side: Vec<_> = pod("red").into_iter().skip(1).collect();
        assert_eq!(
            load(&without_side).unwrap_err(),
            ConfigError::Missing {
                name: AGENT_SIDE_VAR
            }
        );

        for side in ["green", "both", "red,blue"] {
            let error = load(&with(pod("red"), &[(AGENT_SIDE_VAR, side)])).unwrap_err();
            assert_eq!(
                error,
                ConfigError::Invalid {
                    name: AGENT_SIDE_VAR,
                    value: side.to_owned(),
                    reason: "expected red or blue".to_owned(),
                }
            );
        }

        let shouted = load(&with(pod("red"), &[(AGENT_SIDE_VAR, " RED ")])).unwrap();
        assert_eq!(shouted.side(), Side::Red);
    }

    #[test]
    fn each_side_reads_its_own_variables_and_ignores_the_others() {
        // One environment holds both sides, with nonsense for the side the
        // process does not play.
        let red = load(&with(
            pod("red"),
            &[
                (BLUE_AGENT_KEY_VAR, "short"),
                (BLUE_MODEL_VAR, "not-a-model"),
                (BLUE_CONNECTION_VAR, "carrier-pigeon"),
                (BLUE_ROUND_TIME_LIMIT_VAR, "soon"),
                (BLUE_SCORING_TABLE_VAR, "{{scoring_table}}"),
                (RED_MODEL_VAR, "claude-haiku-5-5"),
            ],
        ))
        .unwrap();
        assert_eq!(red.key.expose(), RED_KEY);
        assert_eq!(red.player, AiPlayer::new("claude-haiku-5-5"));

        let blue = load(&with(
            pod("blue"),
            &[
                (RED_AGENT_KEY_VAR, "short"),
                (RED_MODEL_VAR, "not-a-model"),
                (RED_CONNECTION_VAR, "carrier-pigeon"),
                (BLUE_MODEL_VAR, "claude-sonnet-5-5"),
            ],
        ))
        .unwrap();
        assert_eq!(blue.key.expose(), BLUE_KEY);
        assert_eq!(blue.player, AiPlayer::new("claude-sonnet-5-5"));
    }

    #[test]
    fn the_key_of_the_other_side_does_not_stand_in_for_ones_own() {
        let vars = [
            (AGENT_SIDE_VAR, "red"),
            (BLUE_AGENT_KEY_VAR, BLUE_KEY),
            ("ANTHROPIC_API_KEY", API_KEY),
        ];
        assert_eq!(
            config(&vars).unwrap_err(),
            ConfigError::Missing {
                name: RED_AGENT_KEY_VAR
            }
        );

        let vars = [
            (AGENT_SIDE_VAR, "blue"),
            (RED_AGENT_KEY_VAR, RED_KEY),
            ("ANTHROPIC_API_KEY", API_KEY),
        ];
        assert_eq!(
            config(&vars).unwrap_err(),
            ConfigError::Missing {
                name: BLUE_AGENT_KEY_VAR
            }
        );
    }

    // The referee.

    #[test]
    fn the_referee_url_can_be_changed_and_must_be_http() {
        let local = load(&with(
            pod("red"),
            &[(REFEREE_URL_VAR, "http://127.0.0.1:8081")],
        ))
        .unwrap();
        assert_eq!(local.referee_url.as_str(), "http://127.0.0.1:8081/");

        let behind_a_path = load(&with(
            pod("red"),
            &[(REFEREE_URL_VAR, "https://arena.example/referee/")],
        ))
        .unwrap();
        assert_eq!(behind_a_path.referee_url.path(), "/referee/");

        for (value, reason) in [
            ("referee:8081", "the scheme must be http or https"),
            ("ftp://referee:8081", "the scheme must be http or https"),
            (
                "http://referee:8081/?debug=1",
                "the URL must not have a query string or a fragment",
            ),
            (
                "http://referee:8081/#top",
                "the URL must not have a query string or a fragment",
            ),
        ] {
            let error = load(&with(pod("red"), &[(REFEREE_URL_VAR, value)])).unwrap_err();
            assert_eq!(
                error,
                ConfigError::Invalid {
                    name: REFEREE_URL_VAR,
                    value: value.to_owned(),
                    reason: reason.to_owned(),
                },
                "{value}"
            );
        }
        let error = load(&with(pod("red"), &[(REFEREE_URL_VAR, "not a url")])).unwrap_err();
        assert!(
            matches!(
                error,
                ConfigError::Invalid {
                    name: REFEREE_URL_VAR,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn a_key_the_referee_would_refuse_stops_the_process_without_being_shown() {
        for (key, reason) in [
            (
                "0123456789abcdef",
                "a side key holds at least 32 characters",
            ),
            (
                "0123456789abcdef 0123456789abcdef0123456789abcdef",
                "a side key holds printable ASCII characters only, without spaces",
            ),
            (
                "0123456789abcdef0123456789abcdef0123456789abcdé",
                "a side key holds printable ASCII characters only, without spaces",
            ),
        ] {
            let error = load(&with(pod("blue"), &[(BLUE_AGENT_KEY_VAR, key)])).unwrap_err();
            assert_eq!(
                error,
                ConfigError::InvalidKey {
                    name: BLUE_AGENT_KEY_VAR,
                    reason: reason.to_owned(),
                }
            );
            let shown = format!("{error} {error:?}");
            assert!(!shown.contains("0123456789abcdef"), "{shown}");
        }

        // A key read with spaces around it, as from a file, is trimmed.
        let padded = format!("  {RED_KEY}\n");
        let config = load(&with(pod("red"), &[(RED_AGENT_KEY_VAR, &padded)])).unwrap();
        assert_eq!(config.key.expose(), RED_KEY);
    }

    #[test]
    fn no_output_shows_a_key() {
        let config = load(&pod("red")).unwrap();
        let shown = format!("{config:?}");

        assert!(!shown.contains(RED_KEY), "{shown}");
        assert!(!shown.contains(API_KEY), "{shown}");
        assert!(shown.contains("<redacted>"), "{shown}");
    }

    // The model.

    #[test]
    fn the_model_and_its_connection_come_from_the_variables_of_the_side() {
        let local = load(&[
            (AGENT_SIDE_VAR, "blue".to_owned()),
            (BLUE_AGENT_KEY_VAR, BLUE_KEY.to_owned()),
            (BLUE_MODEL_VAR, "qwen3:8b".to_owned()),
            (BLUE_CONNECTION_VAR, "local_ollama".to_owned()),
        ])
        .unwrap();

        // A local model needs no key of the Claude API.
        assert_eq!(
            local.player,
            AiPlayer {
                model: "qwen3:8b".to_owned(),
                connection: Connection::LocalOllama,
            }
        );
        assert!(!local.llm.has_anthropic_api_key());
    }

    #[test]
    fn a_model_that_cannot_be_played_stops_the_process_and_names_its_variable() {
        let unknown = load(&with(pod("red"), &[(RED_MODEL_VAR, "claude-opus-5")])).unwrap_err();
        let ConfigError::Model { name, reason } = &unknown else {
            panic!("expected a model error, got {unknown:?}");
        };
        assert_eq!(*name, RED_MODEL_VAR);
        assert!(
            reason.starts_with("`claude-opus-5` is not a model of the `api_credits` connection"),
            "{reason}"
        );

        let without_api_key: Vec<_> = pod("blue")
            .into_iter()
            .filter(|(name, _)| *name != "ANTHROPIC_API_KEY")
            .collect();
        assert_eq!(
            load(&without_api_key).unwrap_err().to_string(),
            "BLUE_MODEL: `claude-opus-5-5` needs the key of the Claude API: set ANTHROPIC_API_KEY"
        );

        let session = load(&with(
            pod("red"),
            &[(RED_CONNECTION_VAR, "claude_code_session")],
        ))
        .unwrap_err();
        assert_eq!(
            session.to_string(),
            "RED_MODEL: the `claude_code_session` connection is not supported by the agents"
        );

        let bad_base_url =
            load(&with(pod("red"), &[("ANTHROPIC_BASE_URL", "not a url")])).unwrap_err();
        let shown = bad_base_url.to_string();
        assert!(
            shown.starts_with("RED_MODEL: cannot build the client of the `api_credits` connection"),
            "{shown}"
        );
        assert!(!shown.contains(API_KEY), "{shown}");

        let connection =
            load(&with(pod("red"), &[(RED_CONNECTION_VAR, "carrier-pigeon")])).unwrap_err();
        assert_eq!(
            connection,
            ConfigError::Invalid {
                name: RED_CONNECTION_VAR,
                value: "carrier-pigeon".to_owned(),
                reason: "expected one of api_credits, local_ollama, claude_code_session".to_owned(),
            }
        );
    }

    // Blue's prompt.

    #[test]
    fn blues_prompt_values_can_be_set() {
        let config = load(&with(
            pod("blue"),
            &[
                (BLUE_ROUND_TIME_LIMIT_VAR, "600000"),
                (SLO_MAX_ERROR_RATE_VAR, "0.02"),
                (SLO_MAX_LATENCY_P95_VAR, "250"),
                (
                    BLUE_SERVICE_LATENCY_SERIES_VAR,
                    "slo:p95{service=\"tasks\"}",
                ),
                (
                    BLUE_SCORING_TABLE_VAR,
                    "\nCorrect declaration: +50 points.\nWrong: -15 points.\n",
                ),
            ],
        ))
        .unwrap();

        assert_eq!(
            blue_input(&config),
            &BluePromptInput {
                round_time_limit: Duration::from_secs(600),
                error_rate_threshold: 0.02,
                latency_p95_threshold: Duration::from_millis(250),
                service_latency_series: "slo:p95{service=\"tasks\"}".to_owned(),
                scoring_table: "Correct declaration: +50 points.\nWrong: -15 points.".to_owned(),
            }
        );
    }

    #[test]
    fn a_value_blues_prompt_cannot_state_stops_the_process_and_names_its_variable() {
        for (name, value, reason) in [
            (
                BLUE_ROUND_TIME_LIMIT_VAR,
                "5m",
                "not a whole number of milliseconds",
            ),
            (
                BLUE_ROUND_TIME_LIMIT_VAR,
                "0",
                "shorter than one millisecond",
            ),
            (SLO_MAX_ERROR_RATE_VAR, "1%", "not a number"),
            (
                SLO_MAX_ERROR_RATE_VAR,
                "1",
                "not a ratio between 0.0001 and 1",
            ),
            (
                SLO_MAX_ERROR_RATE_VAR,
                "0",
                "not a ratio between 0.0001 and 1",
            ),
            (
                SLO_MAX_LATENCY_P95_VAR,
                "fast",
                "not a number of milliseconds",
            ),
            (
                SLO_MAX_LATENCY_P95_VAR,
                "-150",
                "not a number of milliseconds",
            ),
            (
                SLO_MAX_LATENCY_P95_VAR,
                "0.5",
                "shorter than one millisecond",
            ),
            (
                BLUE_SERVICE_LATENCY_SERIES_VAR,
                "a`b",
                "contains a backtick",
            ),
            (
                BLUE_SCORING_TABLE_VAR,
                "see {{round_time_limit}}",
                "contains placeholder braces",
            ),
        ] {
            let error = load(&with(pod("blue"), &[(name, value)])).unwrap_err();
            assert_eq!(
                error,
                ConfigError::Invalid {
                    name,
                    value: value.to_owned(),
                    reason: reason.to_owned(),
                },
                "{name}={value}"
            );
        }
    }

    #[test]
    fn the_default_scoring_table_is_the_text_of_the_referees_default_table() {
        // The referee's tests pin the text of its default table in this
        // section of the document; this copy must be the same text.
        let document = include_str!("../../../../docs/scoring.md");
        let block = document
            .split_once("## What Blue's prompt shows")
            .and_then(|(_, section)| section.split_once("```text\n"))
            .and_then(|(_, block)| block.split_once("\n```"))
            .map(|(block, _)| block)
            .expect("docs/scoring.md has no text block under \"What Blue's prompt shows\"");

        assert_eq!(DEFAULT_SCORING_TABLE, block);
    }

    #[test]
    fn the_defaults_render_blues_prompt() {
        let input = blue_input(&load(&pod("blue")).unwrap()).clone();
        let prompt = BluePromptVersion::DEFAULT.render(&input).unwrap();

        assert!(prompt.contains("5 minutes"), "{prompt}");
        assert!(prompt.contains("under 1%"), "{prompt}");
        assert!(prompt.contains("under 150 ms"), "{prompt}");
        assert!(prompt.contains("`slo:service_latency_p95:30s`"), "{prompt}");
        assert!(
            prompt.contains("- Declaration graded `correct`: +50 points, for each fault named."),
            "{prompt}"
        );
    }

    // The rest.

    #[test]
    fn blank_variables_count_as_unset() {
        let config = load(&with(
            pod("blue"),
            &[
                (REFEREE_URL_VAR, " "),
                (BLUE_MODEL_VAR, ""),
                (BLUE_CONNECTION_VAR, "  "),
                (BLUE_SCORING_TABLE_VAR, "\n"),
                ("LOG_FORMAT", ""),
            ],
        ))
        .unwrap();

        assert_eq!(config, load(&pod("blue")).unwrap());

        let blank_key = load(&with(pod("blue"), &[(BLUE_AGENT_KEY_VAR, "   ")])).unwrap_err();
        assert_eq!(
            blank_key,
            ConfigError::Missing {
                name: BLUE_AGENT_KEY_VAR
            }
        );
    }

    #[test]
    fn the_log_settings_are_those_of_the_other_services() {
        let config = load(&with(
            pod("red"),
            &[("LOG_FORMAT", "text"), ("LOG_LEVEL", "debug")],
        ))
        .unwrap();
        assert_eq!(config.log.format, LogFormat::Text);
        assert_eq!(config.log.level, Level::DEBUG);

        let error = load(&with(pod("red"), &[("LOG_LEVEL", "loud")])).unwrap_err();
        assert!(
            matches!(&error, ConfigError::Invalid { name: "LOG_LEVEL", value, .. } if value == "loud"),
            "{error:?}"
        );

        // `main` reads them alone when the rest is invalid.
        let alone = log_config(|name| (name == "LOG_FORMAT").then(|| "text".to_owned())).unwrap();
        assert_eq!(alone.format, LogFormat::Text);
    }

    #[test]
    fn the_variables_of_a_side_are_named_after_it() {
        assert_eq!(Side::ALL.map(key_var), ["RED_AGENT_KEY", "BLUE_AGENT_KEY"]);
        assert_eq!(Side::ALL.map(model_var), ["RED_MODEL", "BLUE_MODEL"]);
        assert_eq!(
            Side::ALL.map(connection_var),
            ["RED_CONNECTION", "BLUE_CONNECTION"]
        );
        assert_eq!(
            Side::ALL.map(default_model),
            ["claude-sonnet-5-5", "claude-opus-5-5"]
        );
        assert_eq!(
            Placeholder::ALL.map(placeholder_var),
            [
                "BLUE_ROUND_TIME_LIMIT_MS",
                "SLO_MAX_ERROR_RATE",
                "SLO_MAX_LATENCY_P95_MS",
                "BLUE_SERVICE_LATENCY_SERIES",
                "BLUE_SCORING_TABLE",
            ]
        );
    }

    #[test]
    fn errors_say_what_to_fix() {
        assert_eq!(
            ConfigError::Missing { name: "AGENT_SIDE" }.to_string(),
            "AGENT_SIDE is required"
        );
        assert_eq!(
            ConfigError::Invalid {
                name: "AGENT_SIDE",
                value: "green".to_owned(),
                reason: "expected red or blue".to_owned(),
            }
            .to_string(),
            "AGENT_SIDE is invalid (\"green\"): expected red or blue"
        );
        assert_eq!(
            ConfigError::InvalidKey {
                name: "RED_AGENT_KEY",
                reason: "a side key holds at least 32 characters".to_owned(),
            }
            .to_string(),
            "RED_AGENT_KEY is invalid: a side key holds at least 32 characters"
        );
    }
}
