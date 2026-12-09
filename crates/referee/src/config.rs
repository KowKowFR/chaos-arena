//! Configuration, read from environment variables and validated at startup.
//!
//! | Variable                 | Required | Default        | Accepted values                               |
//! |--------------------------|----------|----------------|-----------------------------------------------|
//! | `LISTEN_ADDR`            | no       | `0.0.0.0:8080` | IP address and port                           |
//! | `AGENTS_LISTEN_ADDR`     | no       | `0.0.0.0:8081` | IP address and port                           |
//! | `LOG_FORMAT`             | no       | `text`         | `text`, `json`                                |
//! | `LOG_LEVEL`              | no       | `info`         | `trace`, `debug`, `info`, `warn`, `error`     |
//! | `DATABASE_URL`           | yes      |                | `postgres://user:password@host:port/database` |
//! | `TEXT_BATCH_WINDOW_MS`   | no       | `100`          | milliseconds, `0` to `10000`                  |
//! | `PROMETHEUS_URL`         | no       | in-cluster     | `http` or `https` URL                         |
//! | `RED_AGENT_KEY`          | no       |                | at least 32 printable ASCII characters        |
//! | `BLUE_AGENT_KEY`         | no       |                | the same, and not Red's                       |
//! | `SLO_MAX_ERROR_RATE`     | no       | `0.01`         | ratio, `0` to `1`                             |
//! | `SLO_MAX_LATENCY_P95_MS` | no       | `150`          | milliseconds, greater than `0`                |
//! | `API_CREDITS_USD`        | no       |                | US dollars, `0.000001` to `1000000`           |
//! | `API_CREDITS_SINCE`      | no       |                | RFC 3339 instant, e.g. `2026-12-08T00:00:00Z` |
//! | `ARENA_SYNC`             | no       | `argocd`       | `argocd`, `off`                               |
//! | `ARGOCD_NAMESPACE`       | no       | `argocd`       | Kubernetes namespace name                     |
//! | `ARGOCD_APPLICATION`     | no       | `arena`        | Kubernetes object name                        |
//!
//! `TEXT_BATCH_WINDOW_MS` is how long the reasoning text of an agent is
//! collected before it is stored and streamed as one `agent.text` event
//! (see [`crate::bus`]); `0` stores every piece as it comes.
//!
//! `LISTEN_ADDR` serves `/healthz` and `/api`, the live stream included;
//! `AGENTS_LISTEN_ADDR` serves `/agents` and nothing else. They are two
//! ports because a network policy tells ports apart, not paths: the agents
//! may reach the second one only, and never the stream, which shows Red's
//! attack.
//!
//! `PROMETHEUS_URL` is the base URL of the Prometheus the `promql` tool and
//! the SLO readings query ([`crate::tools::prometheus`]). The default,
//! [`DEFAULT_PROMETHEUS_URL`], is its Service inside the cluster.
//!
//! `RED_AGENT_KEY` and `BLUE_AGENT_KEY` are the keys the agents present
//! (see [`crate::auth`]): both or neither. Without them the referee starts,
//! and the agent API refuses every request.
//!
//! `SLO_MAX_ERROR_RATE` and `SLO_MAX_LATENCY_P95_MS` are the thresholds of
//! green, provisional (see [`crate::engine::slo`]).
//!
//! `API_CREDITS_USD` and `API_CREDITS_SINCE` are the prepaid API credits:
//! the amount bought and the instant from which the calls of the players on
//! the API credits count against it (see [`crate::read_api::usage`]). Both
//! or neither. Without them the usage report has no balance and shows the
//! credits used in the month alone.
//!
//! `ARENA_SYNC` is how the cleanup of a round brings `arena` back to Git
//! (see [`crate::argocd`]): `argocd` asks Argo CD for a sync of the
//! application `ARGOCD_APPLICATION` of the namespace `ARGOCD_NAMESPACE` and
//! waits for it; `off` only logs, for a referee run without Argo CD, and
//! leaves what Blue changed in place.
//!
//! A variable that is set to an empty value counts as not set.
//!
//! To add a setting: add a field to [`Config`], read it in
//! [`Config::from_lookup`] and cover its default and its invalid values in the
//! tests below.

use std::env::VarError;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, Utc};
use common::{Side, Timestamp};
use tracing::Level;
use url::Url;

use crate::auth::AgentKeys;
use crate::engine::SloThresholds;
use crate::read_api::usage::ApiCredits;

const LISTEN_ADDR: &str = "LISTEN_ADDR";
const AGENTS_LISTEN_ADDR: &str = "AGENTS_LISTEN_ADDR";
const LOG_FORMAT: &str = "LOG_FORMAT";
const LOG_LEVEL: &str = "LOG_LEVEL";
const DATABASE_URL: &str = "DATABASE_URL";
const TEXT_BATCH_WINDOW_MS: &str = "TEXT_BATCH_WINDOW_MS";
const PROMETHEUS_URL: &str = "PROMETHEUS_URL";
const RED_AGENT_KEY: &str = "RED_AGENT_KEY";
const BLUE_AGENT_KEY: &str = "BLUE_AGENT_KEY";
const SLO_MAX_ERROR_RATE: &str = "SLO_MAX_ERROR_RATE";
const SLO_MAX_LATENCY_P95_MS: &str = "SLO_MAX_LATENCY_P95_MS";
const API_CREDITS_USD: &str = "API_CREDITS_USD";
const API_CREDITS_SINCE: &str = "API_CREDITS_SINCE";
const ARENA_SYNC: &str = "ARENA_SYNC";
const ARGOCD_NAMESPACE: &str = "ARGOCD_NAMESPACE";
const ARGOCD_APPLICATION: &str = "ARGOCD_APPLICATION";

/// Largest amount `API_CREDITS_USD` accepts, in US dollars: far above any
/// credits the arena buys, and far below what the web UI reads exactly.
pub const MAX_API_CREDITS_USD: u64 = 1_000_000;

/// Millionths of a US dollar in a dollar: the unit of every amount.
const MICRO_USD: u64 = 1_000_000;

/// Address the server binds when `LISTEN_ADDR` is not set.
pub const DEFAULT_LISTEN_ADDR: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8080);

/// Address the agent API binds when `AGENTS_LISTEN_ADDR` is not set: the
/// port the network policies of `arena-deploy` open to the agents.
pub const DEFAULT_AGENTS_LISTEN_ADDR: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8081);

/// Longest text window `TEXT_BATCH_WINDOW_MS` accepts: beyond that the
/// reasoning would no longer look live.
pub const MAX_TEXT_BATCH_WINDOW: Duration = Duration::from_secs(10);

/// Prometheus when `PROMETHEUS_URL` is not set: the Service of
/// kube-prometheus-stack in the namespace `monitoring` (arena-deploy,
/// `platform/kube-prometheus-stack/README.md`).
pub const DEFAULT_PROMETHEUS_URL: &str =
    "http://kube-prometheus-stack-prometheus.monitoring.svc.cluster.local:9090";

/// Everything the referee reads from its environment.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Address the HTTP server binds: `/healthz` and `/api`.
    pub listen_addr: SocketAddr,
    /// Address the agent API binds: `/agents` and nothing else.
    pub agents_listen_addr: SocketAddr,
    /// Log output settings.
    pub log: LogConfig,
    /// PostgreSQL connection string.
    pub database_url: DatabaseUrl,
    /// How long reasoning text is collected before it becomes one event.
    pub text_batch_window: Duration,
    /// Base URL of Prometheus.
    pub prometheus_url: Url,
    /// The keys of the two sides; `None` when neither is set, and the agent
    /// API then refuses every request.
    pub agent_keys: Option<AgentKeys>,
    /// What green is.
    pub slo_thresholds: SloThresholds,
    /// The prepaid API credits; `None` when neither variable is set.
    pub api_credits: Option<ApiCredits>,
    /// How `arena` is brought back to Git after a round.
    pub arena_sync: ArenaSyncConfig,
}

/// How the cleanup of a round brings `arena` back to Git.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArenaSyncConfig {
    /// An Argo CD sync of one application ([`crate::argocd::ArgoCdSync`]).
    ArgoCd {
        /// The namespace of Argo CD.
        namespace: String,
        /// The application of the target.
        application: String,
    },
    /// No sync: it is only logged ([`crate::engine::LogOnlySync`]).
    Off,
}

impl Config {
    /// Reads and validates the configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name))
    }

    /// Reads and validates the configuration from `lookup`, which returns the
    /// value of a variable the way [`std::env::var`] does.
    pub fn from_lookup(
        lookup: impl Fn(&str) -> Result<String, VarError>,
    ) -> Result<Self, ConfigError> {
        let listen_addr = match read(&lookup, LISTEN_ADDR)? {
            Some(value) => parse_listen_addr(&value)?,
            None => DEFAULT_LISTEN_ADDR,
        };
        let format = match read(&lookup, LOG_FORMAT)? {
            Some(value) => parse_with(LOG_FORMAT, &value)?,
            None => LogFormat::default(),
        };
        let level = match read(&lookup, LOG_LEVEL)? {
            Some(value) => parse_log_level(&value)?,
            None => Level::INFO,
        };
        let database_url = match read(&lookup, DATABASE_URL)? {
            Some(value) => parse_with(DATABASE_URL, &value)?,
            None => return Err(ConfigError::Missing { name: DATABASE_URL }),
        };
        let text_batch_window = match read(&lookup, TEXT_BATCH_WINDOW_MS)? {
            Some(value) => parse_text_batch_window(&value)?,
            None => crate::bus::DEFAULT_TEXT_WINDOW,
        };
        let prometheus_url = parse_prometheus_url(
            &read(&lookup, PROMETHEUS_URL)?.unwrap_or_else(|| DEFAULT_PROMETHEUS_URL.to_owned()),
        )?;
        let agents_listen_addr = match read(&lookup, AGENTS_LISTEN_ADDR)? {
            Some(value) => parse_addr(AGENTS_LISTEN_ADDR, &value, DEFAULT_AGENTS_LISTEN_ADDR)?,
            None => DEFAULT_AGENTS_LISTEN_ADDR,
        };
        let agent_keys = parse_agent_keys(
            read(&lookup, RED_AGENT_KEY)?,
            read(&lookup, BLUE_AGENT_KEY)?,
        )?;
        let defaults = SloThresholds::default();
        let slo_thresholds = SloThresholds {
            max_error_rate: match read(&lookup, SLO_MAX_ERROR_RATE)? {
                Some(value) => parse_ratio(SLO_MAX_ERROR_RATE, &value)?,
                None => defaults.max_error_rate,
            },
            max_latency_p95_ms: match read(&lookup, SLO_MAX_LATENCY_P95_MS)? {
                Some(value) => parse_milliseconds(SLO_MAX_LATENCY_P95_MS, &value)?,
                None => defaults.max_latency_p95_ms,
            },
        };
        let api_credits = parse_api_credits(
            read(&lookup, API_CREDITS_USD)?,
            read(&lookup, API_CREDITS_SINCE)?,
        )?;
        let arena_sync = parse_arena_sync(
            read(&lookup, ARENA_SYNC)?,
            read(&lookup, ARGOCD_NAMESPACE)?,
            read(&lookup, ARGOCD_APPLICATION)?,
        )?;

        Ok(Self {
            listen_addr,
            agents_listen_addr,
            log: LogConfig { format, level },
            database_url,
            text_batch_window,
            prometheus_url,
            agent_keys,
            slo_thresholds,
            api_credits,
            arena_sync,
        })
    }
}

/// Log output settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogConfig {
    /// Shape of each log line.
    pub format: LogFormat,
    /// Most verbose level that is written.
    pub level: Level,
}

/// Shape of each log line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LogFormat {
    /// Human-readable lines, for a terminal.
    #[default]
    Text,
    /// One JSON object per line, for a log collector.
    Json,
}

impl FromStr for LogFormat {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            _ => Err(format!("{value:?} is not one of text, json")),
        }
    }
}

/// PostgreSQL connection string.
///
/// It usually embeds a password, so `Debug` hides it and there is no
/// `Display`: the full string is only available through
/// [`DatabaseUrl::connection_string`].
#[derive(Clone, PartialEq, Eq)]
pub struct DatabaseUrl(Url);

impl DatabaseUrl {
    /// The full connection string, password included. Never log it.
    pub fn connection_string(&self) -> &str {
        self.0.as_str()
    }
}

impl FromStr for DatabaseUrl {
    type Err = String;

    /// The error never repeats the input, which may hold a password.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        const EXPECTED: &str = "expected postgres://user:password@host:port/database";

        let url = Url::parse(value).map_err(|error| format!("not a URL ({error}); {EXPECTED}"))?;
        match url.scheme() {
            "postgres" | "postgresql" => Ok(Self(url)),
            _ => Err(format!("not a PostgreSQL URL; {EXPECTED}")),
        }
    }
}

impl fmt::Debug for DatabaseUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut redacted = self.0.clone();
        // Setting a password only fails on URLs that cannot hold one; those
        // have nothing to hide.
        if redacted.password().is_some() && redacted.set_password(Some("***")).is_err() {
            return f.write_str("DatabaseUrl(<redacted>)");
        }
        write!(f, "DatabaseUrl({redacted})")
    }
}

/// Why the configuration could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// A required variable is not set, or set to an empty value.
    #[error("{name} is required but not set")]
    Missing {
        /// Name of the environment variable.
        name: &'static str,
    },
    /// A variable holds bytes that are not valid Unicode.
    #[error("{name} is not valid Unicode")]
    NotUnicode {
        /// Name of the environment variable.
        name: &'static str,
    },
    /// A variable holds a value that is not accepted.
    #[error("{name} is invalid: {reason}")]
    Invalid {
        /// Name of the environment variable.
        name: &'static str,
        /// What is wrong with the value and what is expected instead.
        reason: String,
    },
}

/// Returns the trimmed value of `name`, or `None` when it is unset or empty.
fn read(
    lookup: &impl Fn(&str) -> Result<String, VarError>,
    name: &'static str,
) -> Result<Option<String>, ConfigError> {
    match lookup(name) {
        Ok(value) => {
            let value = value.trim();
            Ok((!value.is_empty()).then(|| value.to_owned()))
        }
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => Err(ConfigError::NotUnicode { name }),
    }
}

/// Parses `value` with the type's own `FromStr`, whose error is the reason.
fn parse_with<T>(name: &'static str, value: &str) -> Result<T, ConfigError>
where
    T: FromStr<Err = String>,
{
    value
        .parse()
        .map_err(|reason| ConfigError::Invalid { name, reason })
}

fn parse_arena_sync(
    mode: Option<String>,
    namespace: Option<String>,
    application: Option<String>,
) -> Result<ArenaSyncConfig, ConfigError> {
    match mode.as_deref().map(str::to_ascii_lowercase).as_deref() {
        None | Some("argocd") => Ok(ArenaSyncConfig::ArgoCd {
            namespace: parse_object_name(
                ARGOCD_NAMESPACE,
                namespace
                    .as_deref()
                    .unwrap_or(crate::argocd::DEFAULT_NAMESPACE),
                63,
            )?,
            application: parse_object_name(
                ARGOCD_APPLICATION,
                application
                    .as_deref()
                    .unwrap_or(crate::argocd::DEFAULT_APPLICATION),
                253,
            )?,
        }),
        Some("off") => Ok(ArenaSyncConfig::Off),
        Some(_) => Err(ConfigError::Invalid {
            name: ARENA_SYNC,
            reason: format!("{:?} is not one of argocd, off", mode.unwrap_or_default()),
        }),
    }
}

/// A Kubernetes name: lowercase letters, digits and `-`, starting and ending
/// with a letter or a digit, `max` characters at most.
fn parse_object_name(name: &'static str, value: &str, max: usize) -> Result<String, ConfigError> {
    let valid = value.len() <= max
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !value.starts_with('-')
        && !value.ends_with('-');
    if valid {
        Ok(value.to_owned())
    } else {
        Err(ConfigError::Invalid {
            name,
            reason: format!(
                "{value:?} is not a Kubernetes name: lowercase letters, digits and `-`, \
                 {max} characters at most"
            ),
        })
    }
}

fn parse_listen_addr(value: &str) -> Result<SocketAddr, ConfigError> {
    parse_addr(LISTEN_ADDR, value, DEFAULT_LISTEN_ADDR)
}

fn parse_addr(
    name: &'static str,
    value: &str,
    example: SocketAddr,
) -> Result<SocketAddr, ConfigError> {
    value.parse().map_err(|_| ConfigError::Invalid {
        name,
        reason: format!("{value:?} is not an IP address and port such as {example}"),
    })
}

/// Both keys or neither; a key is never repeated in an error.
fn parse_agent_keys(
    red: Option<String>,
    blue: Option<String>,
) -> Result<Option<AgentKeys>, ConfigError> {
    match (red, blue) {
        (None, None) => Ok(None),
        (Some(_), None) => Err(ConfigError::Missing {
            name: BLUE_AGENT_KEY,
        }),
        (None, Some(_)) => Err(ConfigError::Missing {
            name: RED_AGENT_KEY,
        }),
        (Some(red), Some(blue)) => {
            AgentKeys::new(red, blue)
                .map(Some)
                .map_err(|error| ConfigError::Invalid {
                    name: match error.side() {
                        Some(Side::Blue) => BLUE_AGENT_KEY,
                        Some(Side::Red) | None => RED_AGENT_KEY,
                    },
                    reason: error.to_string(),
                })
        }
    }
}

/// Both variables of the prepaid credits or neither.
fn parse_api_credits(
    amount: Option<String>,
    since: Option<String>,
) -> Result<Option<ApiCredits>, ConfigError> {
    match (amount, since) {
        (None, None) => Ok(None),
        (Some(_), None) => Err(ConfigError::Missing {
            name: API_CREDITS_SINCE,
        }),
        (None, Some(_)) => Err(ConfigError::Missing {
            name: API_CREDITS_USD,
        }),
        (Some(amount), Some(since)) => Ok(Some(ApiCredits {
            amount_micro_usd: parse_usd(API_CREDITS_USD, &amount)?,
            since: parse_instant(API_CREDITS_SINCE, &since)?,
        })),
    }
}

/// An amount of US dollars written with digits and at most six decimals
/// (`200`, `12.50`), greater than 0 and at most [`MAX_API_CREDITS_USD`], in
/// millionths of a dollar. Decimal arithmetic only: `0.1` is exactly
/// 100000.
fn parse_usd(name: &'static str, value: &str) -> Result<u64, ConfigError> {
    let invalid = || ConfigError::Invalid {
        name,
        reason: format!(
            "{value:?} is not an amount of US dollars greater than 0 and at most \
             {MAX_API_CREDITS_USD}, with six decimals at most, such as 200 or 12.50"
        ),
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());

    let (whole, fraction) = match value.split_once('.') {
        Some((whole, fraction)) if digits(fraction) && fraction.len() <= 6 => (whole, fraction),
        Some(_) => return Err(invalid()),
        None => (value, ""),
    };
    if !digits(whole) {
        return Err(invalid());
    }
    let whole: u64 = whole.parse().map_err(|_| invalid())?;
    // Right-padded to six digits: "5" is 500000 millionths.
    let fraction: u64 = format!("{fraction:0<6}").parse().map_err(|_| invalid())?;
    whole
        .checked_mul(MICRO_USD)
        .and_then(|micro| micro.checked_add(fraction))
        .filter(|micro| (1..=MAX_API_CREDITS_USD * MICRO_USD).contains(micro))
        .ok_or_else(invalid)
}

/// An instant written in RFC 3339, with its offset, read as UTC.
fn parse_instant(name: &'static str, value: &str) -> Result<Timestamp, ConfigError> {
    DateTime::parse_from_rfc3339(value)
        .map(|instant| instant.with_timezone(&Utc))
        .map_err(|error| ConfigError::Invalid {
            name,
            reason: format!(
                "{value:?} is not an RFC 3339 instant such as 2026-12-08T00:00:00Z ({error})"
            ),
        })
}

fn parse_ratio(name: &'static str, value: &str) -> Result<f64, ConfigError> {
    value
        .parse::<f64>()
        .ok()
        .filter(|ratio| (0.0..=1.0).contains(ratio))
        .ok_or_else(|| ConfigError::Invalid {
            name,
            reason: format!("{value:?} is not a ratio between 0 and 1"),
        })
}

fn parse_milliseconds(name: &'static str, value: &str) -> Result<f64, ConfigError> {
    value
        .parse::<f64>()
        .ok()
        .filter(|millis| millis.is_finite() && *millis > 0.0)
        .ok_or_else(|| ConfigError::Invalid {
            name,
            reason: format!("{value:?} is not a number of milliseconds greater than 0"),
        })
}

fn parse_log_level(value: &str) -> Result<Level, ConfigError> {
    match value.to_ascii_lowercase().as_str() {
        "trace" => Ok(Level::TRACE),
        "debug" => Ok(Level::DEBUG),
        "info" => Ok(Level::INFO),
        "warn" => Ok(Level::WARN),
        "error" => Ok(Level::ERROR),
        _ => Err(ConfigError::Invalid {
            name: LOG_LEVEL,
            reason: format!("{value:?} is not one of trace, debug, info, warn, error"),
        }),
    }
}

/// An `http` or `https` URL with a host.
fn parse_prometheus_url(value: &str) -> Result<Url, ConfigError> {
    let invalid = |reason: String| ConfigError::Invalid {
        name: PROMETHEUS_URL,
        reason,
    };
    let url =
        Url::parse(value).map_err(|error| invalid(format!("{value:?} is not a URL ({error})")))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(invalid(format!(
            "{value:?} is not an http or https URL with a host"
        )));
    }
    Ok(url)
}

fn parse_text_batch_window(value: &str) -> Result<Duration, ConfigError> {
    value
        .parse()
        .ok()
        .map(Duration::from_millis)
        .filter(|window| *window <= MAX_TEXT_BATCH_WINDOW)
        .ok_or_else(|| ConfigError::Invalid {
            name: TEXT_BATCH_WINDOW_MS,
            reason: format!(
                "{value:?} is not a number of milliseconds between 0 and {}",
                MAX_TEXT_BATCH_WINDOW.as_millis()
            ),
        })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;
    use crate::engine::SloThresholds;

    const URL: &str = "postgres://arena:s3cret@127.0.0.1:5432/arena";

    /// Loads the configuration from the given variables only.
    fn load(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        Config::from_lookup(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
                .ok_or(VarError::NotPresent)
        })
    }

    fn invalid_reason(result: Result<Config, ConfigError>, expected_name: &str) -> String {
        match result {
            Err(ConfigError::Invalid { name, reason }) if name == expected_name => reason,
            other => panic!("expected an invalid {expected_name}, got {other:?}"),
        }
    }

    #[test]
    fn only_the_database_url_is_required() {
        let config = load(&[("DATABASE_URL", URL)]).unwrap();

        assert_eq!(config.listen_addr, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(config.log.format, LogFormat::Text);
        assert_eq!(config.log.level, Level::INFO);
        assert_eq!(config.database_url.connection_string(), URL);
        assert_eq!(config.text_batch_window, Duration::from_millis(100));
        assert_eq!(config.agents_listen_addr, "0.0.0.0:8081".parse().unwrap());
        assert_eq!(config.agent_keys, None);
        assert_eq!(
            config.prometheus_url.as_str(),
            "http://kube-prometheus-stack-prometheus.monitoring.svc.cluster.local:9090/"
        );
        assert_eq!(config.slo_thresholds, SloThresholds::default());
        assert_eq!(config.api_credits, None);
        assert_eq!(
            config.arena_sync,
            ArenaSyncConfig::ArgoCd {
                namespace: "argocd".to_owned(),
                application: "arena".to_owned(),
            }
        );
    }

    #[test]
    fn the_sync_of_arena_can_name_another_application_or_be_off() {
        let config = load(&[
            ("DATABASE_URL", URL),
            ("ARGOCD_NAMESPACE", "gitops"),
            ("ARGOCD_APPLICATION", "arena-staging"),
        ])
        .unwrap();
        assert_eq!(
            config.arena_sync,
            ArenaSyncConfig::ArgoCd {
                namespace: "gitops".to_owned(),
                application: "arena-staging".to_owned(),
            }
        );

        let off = load(&[("DATABASE_URL", URL), ("ARENA_SYNC", "Off")]).unwrap();
        assert_eq!(off.arena_sync, ArenaSyncConfig::Off);
    }

    #[test]
    fn an_invalid_sync_setting_is_rejected() {
        let reason = invalid_reason(
            load(&[("DATABASE_URL", URL), ("ARENA_SYNC", "kubectl")]),
            "ARENA_SYNC",
        );
        assert_eq!(reason, "\"kubectl\" is not one of argocd, off");

        for (name, value) in [
            ("ARGOCD_NAMESPACE", "Argo CD"),
            ("ARGOCD_NAMESPACE", "-argocd"),
            ("ARGOCD_APPLICATION", "arena/other"),
            ("ARGOCD_APPLICATION", "arena-"),
        ] {
            let reason = invalid_reason(load(&[("DATABASE_URL", URL), (name, value)]), name);
            assert!(reason.contains("is not a Kubernetes name"), "{reason}");
        }
        let long = "a".repeat(64);
        invalid_reason(
            load(&[("DATABASE_URL", URL), ("ARGOCD_NAMESPACE", &long)]),
            "ARGOCD_NAMESPACE",
        );
    }

    const RED_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
    const BLUE_KEY: &str = "fedcba9876543210fedcba9876543210fedcba9876543210";

    #[test]
    fn the_agent_api_has_its_own_address_and_keys() {
        let config = load(&[
            ("DATABASE_URL", URL),
            ("AGENTS_LISTEN_ADDR", "127.0.0.1:9001"),
            ("RED_AGENT_KEY", RED_KEY),
            ("BLUE_AGENT_KEY", BLUE_KEY),
        ])
        .unwrap();

        assert_eq!(config.agents_listen_addr, "127.0.0.1:9001".parse().unwrap());
        let keys = config.agent_keys.unwrap();
        assert_eq!(keys.side_of(RED_KEY), Some(common::Side::Red));
        assert_eq!(keys.side_of(BLUE_KEY), Some(common::Side::Blue));
    }

    #[test]
    fn the_keys_come_in_pairs() {
        assert_eq!(
            load(&[("DATABASE_URL", URL), ("RED_AGENT_KEY", RED_KEY)]).unwrap_err(),
            ConfigError::Missing {
                name: "BLUE_AGENT_KEY"
            }
        );
        assert_eq!(
            load(&[("DATABASE_URL", URL), ("BLUE_AGENT_KEY", BLUE_KEY)]).unwrap_err(),
            ConfigError::Missing {
                name: "RED_AGENT_KEY"
            }
        );
    }

    #[test]
    fn weak_keys_are_refused_without_being_repeated() {
        let short = load(&[
            ("DATABASE_URL", URL),
            ("RED_AGENT_KEY", RED_KEY),
            ("BLUE_AGENT_KEY", "blue"),
        ]);
        let same = load(&[
            ("DATABASE_URL", URL),
            ("RED_AGENT_KEY", RED_KEY),
            ("BLUE_AGENT_KEY", RED_KEY),
        ]);

        let short = short.unwrap_err();
        assert_eq!(
            short.to_string(),
            "BLUE_AGENT_KEY is invalid: the key of blue must hold at least 32 characters"
        );
        let same = same.unwrap_err().to_string();
        assert_eq!(
            same,
            "RED_AGENT_KEY is invalid: the keys of red and blue must differ"
        );
        assert!(!same.contains(RED_KEY));
    }

    #[test]
    fn the_thresholds_of_green_can_be_set() {
        let config = load(&[
            ("DATABASE_URL", URL),
            ("SLO_MAX_ERROR_RATE", "0.02"),
            ("SLO_MAX_LATENCY_P95_MS", "250"),
        ])
        .unwrap();

        assert_eq!(
            config.slo_thresholds,
            SloThresholds {
                max_error_rate: 0.02,
                max_latency_p95_ms: 250.0,
            }
        );
    }

    #[test]
    fn invalid_thresholds_are_rejected() {
        let cases = [
            (
                "SLO_MAX_ERROR_RATE",
                "1.5",
                "\"1.5\" is not a ratio between 0 and 1",
            ),
            (
                "SLO_MAX_ERROR_RATE",
                "NaN",
                "\"NaN\" is not a ratio between 0 and 1",
            ),
            (
                "SLO_MAX_LATENCY_P95_MS",
                "0",
                "\"0\" is not a number of milliseconds greater than 0",
            ),
            (
                "SLO_MAX_LATENCY_P95_MS",
                "inf",
                "\"inf\" is not a number of milliseconds greater than 0",
            ),
        ];

        for (name, value, reason) in cases {
            let result = load(&[("DATABASE_URL", URL), (name, value)]);

            assert_eq!(invalid_reason(result, name), reason, "{name}={value}");
        }
    }

    const SINCE: &str = "2026-12-08T00:00:00Z";

    /// The configuration with the prepaid credits `amount` from `since`.
    fn credits(amount: &str, since: &str) -> Result<Config, ConfigError> {
        load(&[
            ("DATABASE_URL", URL),
            ("API_CREDITS_USD", amount),
            ("API_CREDITS_SINCE", since),
        ])
    }

    #[test]
    fn the_prepaid_credits_of_the_deployment_are_read() {
        let config = credits("200", SINCE).unwrap();

        assert_eq!(
            config.api_credits,
            Some(ApiCredits {
                amount_micro_usd: 200_000_000,
                since: SINCE.parse().unwrap(),
            })
        );
    }

    #[test]
    fn the_amount_is_read_in_millionths_of_a_dollar_without_rounding() {
        let cases = [
            ("12.50", 12_500_000),
            ("0.1", 100_000),
            ("0.000001", 1),
            ("0200", 200_000_000),
            ("1000000", 1_000_000_000_000),
        ];

        for (amount, micro_usd) in cases {
            let credits = credits(amount, SINCE).unwrap().api_credits.unwrap();

            assert_eq!(credits.amount_micro_usd, micro_usd, "{amount}");
        }
    }

    #[test]
    fn the_start_of_the_credits_is_an_instant_with_its_offset() {
        let config = credits("200", " 2026-12-08T01:00:00+01:00\n").unwrap();

        assert_eq!(
            config.api_credits.unwrap().since,
            SINCE.parse::<Timestamp>().unwrap()
        );
    }

    #[test]
    fn the_prepaid_credits_come_in_pairs() {
        assert_eq!(
            load(&[("DATABASE_URL", URL), ("API_CREDITS_USD", "200")]).unwrap_err(),
            ConfigError::Missing {
                name: "API_CREDITS_SINCE"
            }
        );
        assert_eq!(
            load(&[("DATABASE_URL", URL), ("API_CREDITS_SINCE", SINCE)]).unwrap_err(),
            ConfigError::Missing {
                name: "API_CREDITS_USD"
            }
        );
    }

    #[test]
    fn invalid_amounts_of_credits_are_rejected() {
        for amount in [
            "0",
            "0.0000001",
            "-5",
            "+5",
            "1e3",
            "$200",
            "200 USD",
            "200,50",
            "200.",
            ".5",
            "1.2.3",
            "1000000.000001",
            "18446744073709551616",
            "NaN",
            "two hundred",
        ] {
            let reason = invalid_reason(credits(amount, SINCE), "API_CREDITS_USD");

            assert_eq!(
                reason,
                format!(
                    "{amount:?} is not an amount of US dollars greater than 0 and at most \
                     1000000, with six decimals at most, such as 200 or 12.50"
                )
            );
        }
    }

    #[test]
    fn invalid_starts_of_credits_are_rejected() {
        for since in [
            "2026-12-08",
            "2026-12-08T00:00:00",
            "2026-13-01T00:00:00Z",
            "08/12/2026",
            "tomorrow",
        ] {
            let reason = invalid_reason(credits("200", since), "API_CREDITS_SINCE");

            assert!(
                reason.starts_with(&format!(
                    "{since:?} is not an RFC 3339 instant such as 2026-12-08T00:00:00Z ("
                )),
                "{reason}"
            );
        }
    }

    #[test]
    fn every_variable_can_be_set() {
        let config = load(&[
            ("LISTEN_ADDR", "127.0.0.1:9000"),
            ("LOG_FORMAT", "json"),
            ("LOG_LEVEL", "debug"),
            ("DATABASE_URL", "postgresql://db.internal/arena"),
            ("TEXT_BATCH_WINDOW_MS", "250"),
            ("PROMETHEUS_URL", "http://localhost:9090"),
        ])
        .unwrap();

        assert_eq!(config.listen_addr, "127.0.0.1:9000".parse().unwrap());
        assert_eq!(config.log.format, LogFormat::Json);
        assert_eq!(config.log.level, Level::DEBUG);
        assert_eq!(
            config.database_url.connection_string(),
            "postgresql://db.internal/arena"
        );
        assert_eq!(config.text_batch_window, Duration::from_millis(250));
        assert_eq!(config.prometheus_url.as_str(), "http://localhost:9090/");
    }

    #[test]
    fn listen_addr_accepts_ipv6() {
        let config = load(&[("LISTEN_ADDR", "[::]:8080"), ("DATABASE_URL", URL)]).unwrap();

        assert_eq!(config.listen_addr, "[::]:8080".parse().unwrap());
    }

    #[test]
    fn values_are_trimmed_and_case_insensitive() {
        let config = load(&[
            ("LISTEN_ADDR", " 127.0.0.1:9000\n"),
            ("LOG_FORMAT", "JSON"),
            ("LOG_LEVEL", "Warn"),
            ("DATABASE_URL", URL),
        ])
        .unwrap();

        assert_eq!(config.listen_addr, "127.0.0.1:9000".parse().unwrap());
        assert_eq!(config.log.format, LogFormat::Json);
        assert_eq!(config.log.level, Level::WARN);
    }

    #[test]
    fn empty_optional_values_fall_back_to_the_defaults() {
        let config = load(&[
            ("LISTEN_ADDR", ""),
            ("LOG_FORMAT", " "),
            ("LOG_LEVEL", ""),
            ("TEXT_BATCH_WINDOW_MS", " "),
            ("PROMETHEUS_URL", ""),
            ("API_CREDITS_USD", ""),
            ("API_CREDITS_SINCE", " "),
            ("DATABASE_URL", URL),
        ])
        .unwrap();

        assert_eq!(config, load(&[("DATABASE_URL", URL)]).unwrap());
    }

    #[test]
    fn missing_database_url_is_rejected() {
        let error = load(&[]).unwrap_err();

        assert_eq!(
            error,
            ConfigError::Missing {
                name: "DATABASE_URL"
            }
        );
        assert_eq!(error.to_string(), "DATABASE_URL is required but not set");
    }

    #[test]
    fn empty_database_url_is_rejected_as_missing() {
        let error = load(&[("DATABASE_URL", "  ")]).unwrap_err();

        assert_eq!(
            error,
            ConfigError::Missing {
                name: "DATABASE_URL"
            }
        );
    }

    #[test]
    fn invalid_listen_addr_is_rejected() {
        for value in ["localhost:8080", "0.0.0.0", "8080", "0.0.0.0:99999"] {
            let result = load(&[("LISTEN_ADDR", value), ("DATABASE_URL", URL)]);

            let reason = invalid_reason(result, "LISTEN_ADDR");
            assert_eq!(
                reason,
                format!("{value:?} is not an IP address and port such as 0.0.0.0:8080")
            );
        }
    }

    #[test]
    fn invalid_log_format_is_rejected() {
        let result = load(&[("LOG_FORMAT", "xml"), ("DATABASE_URL", URL)]);

        let error = result.unwrap_err();
        assert_eq!(
            error.to_string(),
            r#"LOG_FORMAT is invalid: "xml" is not one of text, json"#
        );
    }

    #[test]
    fn invalid_log_level_is_rejected() {
        for value in ["verbose", "3", "off"] {
            let result = load(&[("LOG_LEVEL", value), ("DATABASE_URL", URL)]);

            let reason = invalid_reason(result, "LOG_LEVEL");
            assert_eq!(
                reason,
                format!("{value:?} is not one of trace, debug, info, warn, error")
            );
        }
    }

    #[test]
    fn text_batch_window_accepts_its_bounds() {
        for (value, expected) in [("0", Duration::ZERO), ("10000", Duration::from_secs(10))] {
            let config = load(&[("TEXT_BATCH_WINDOW_MS", value), ("DATABASE_URL", URL)]).unwrap();

            assert_eq!(config.text_batch_window, expected, "{value}");
        }
    }

    #[test]
    fn invalid_text_batch_window_is_rejected() {
        for value in ["10001", "-1", "0.1", "100ms", "fast"] {
            let result = load(&[("TEXT_BATCH_WINDOW_MS", value), ("DATABASE_URL", URL)]);

            let reason = invalid_reason(result, "TEXT_BATCH_WINDOW_MS");
            assert_eq!(
                reason,
                format!("{value:?} is not a number of milliseconds between 0 and 10000")
            );
        }
    }

    #[test]
    fn prometheus_url_keeps_a_path_prefix() {
        let config = load(&[
            ("PROMETHEUS_URL", "https://metrics.example.com/prometheus"),
            ("DATABASE_URL", URL),
        ])
        .unwrap();

        assert_eq!(
            config.prometheus_url.as_str(),
            "https://metrics.example.com/prometheus"
        );
    }

    #[test]
    fn invalid_prometheus_url_is_rejected() {
        let cases = [
            (
                "localhost:9090",
                "\"localhost:9090\" is not an http or https URL with a host",
            ),
            (
                "ftp://prometheus:9090",
                "\"ftp://prometheus:9090\" is not an http or https URL with a host",
            ),
            (
                "prometheus",
                "\"prometheus\" is not a URL (relative URL without a base)",
            ),
        ];

        for (value, expected) in cases {
            let result = load(&[("PROMETHEUS_URL", value), ("DATABASE_URL", URL)]);

            assert_eq!(
                invalid_reason(result, "PROMETHEUS_URL"),
                expected,
                "{value}"
            );
        }
    }

    #[test]
    fn database_url_that_is_not_a_url_is_rejected_without_echoing_it() {
        let result = load(&[("DATABASE_URL", "arena:s3cret@127.0.0.1/arena")]);

        let reason = invalid_reason(result, "DATABASE_URL");
        assert!(reason.contains("expected postgres://"), "{reason}");
        assert!(!reason.contains("s3cret"), "{reason}");
    }

    #[test]
    fn database_url_with_another_scheme_is_rejected_without_echoing_it() {
        let result = load(&[("DATABASE_URL", "mysql://arena:s3cret@127.0.0.1/arena")]);

        let reason = invalid_reason(result, "DATABASE_URL");
        assert!(reason.starts_with("not a PostgreSQL URL"), "{reason}");
        assert!(!reason.contains("s3cret"), "{reason}");
    }

    #[test]
    fn non_unicode_value_is_rejected() {
        let result = Config::from_lookup(|name| match name {
            "LOG_LEVEL" => Err(VarError::NotUnicode(OsString::from("info"))),
            "DATABASE_URL" => Ok(URL.to_owned()),
            _ => Err(VarError::NotPresent),
        });

        assert_eq!(
            result.unwrap_err(),
            ConfigError::NotUnicode { name: "LOG_LEVEL" }
        );
    }

    #[test]
    fn debug_output_hides_the_database_password() {
        let config = load(&[("DATABASE_URL", URL)]).unwrap();

        let debug = format!("{config:?}");

        assert!(!debug.contains("s3cret"), "{debug}");
        assert!(
            debug.contains("DatabaseUrl(postgres://arena:***@127.0.0.1:5432/arena)"),
            "{debug}"
        );
    }

    #[test]
    fn debug_output_of_a_url_without_password_is_unchanged() {
        let url: DatabaseUrl = "postgres://db.internal/arena".parse().unwrap();

        assert_eq!(
            format!("{url:?}"),
            "DatabaseUrl(postgres://db.internal/arena)"
        );
    }

    #[test]
    fn from_env_reads_the_process_environment() {
        // The environment of the test process is not controlled here, so
        // compare with what the same variables give through the lookup.
        let expected = Config::from_lookup(|name| std::env::var(name));

        assert_eq!(Config::from_env(), expected);
    }
}
