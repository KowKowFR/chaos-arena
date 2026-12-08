//! Configuration, read from environment variables and validated at startup.
//!
//! | Variable               | Required | Default        | Accepted values                               |
//! |------------------------|----------|----------------|-----------------------------------------------|
//! | `LISTEN_ADDR`          | no       | `0.0.0.0:8080` | IP address and port                           |
//! | `LOG_FORMAT`           | no       | `text`         | `text`, `json`                                |
//! | `LOG_LEVEL`            | no       | `info`         | `trace`, `debug`, `info`, `warn`, `error`     |
//! | `DATABASE_URL`         | yes      |                | `postgres://user:password@host:port/database` |
//! | `TEXT_BATCH_WINDOW_MS` | no       | `100`          | milliseconds, `0` to `10000`                  |
//! | `PROMETHEUS_URL`       | no       | in-cluster     | `http` or `https` URL                         |
//!
//! `TEXT_BATCH_WINDOW_MS` is how long the reasoning text of an agent is
//! collected before it is stored and streamed as one `agent.text` event
//! (see [`crate::bus`]); `0` stores every piece as it comes.
//!
//! `PROMETHEUS_URL` is the base URL of the Prometheus the `promql` tool and
//! the SLO readings query ([`crate::tools::prometheus`]). The default,
//! [`DEFAULT_PROMETHEUS_URL`], is its Service inside the cluster.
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

use tracing::Level;
use url::Url;

const LISTEN_ADDR: &str = "LISTEN_ADDR";
const LOG_FORMAT: &str = "LOG_FORMAT";
const LOG_LEVEL: &str = "LOG_LEVEL";
const DATABASE_URL: &str = "DATABASE_URL";
const TEXT_BATCH_WINDOW_MS: &str = "TEXT_BATCH_WINDOW_MS";
const PROMETHEUS_URL: &str = "PROMETHEUS_URL";

/// Address the server binds when `LISTEN_ADDR` is not set.
pub const DEFAULT_LISTEN_ADDR: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 8080);

/// Longest text window `TEXT_BATCH_WINDOW_MS` accepts: beyond that the
/// reasoning would no longer look live.
pub const MAX_TEXT_BATCH_WINDOW: Duration = Duration::from_secs(10);

/// Prometheus when `PROMETHEUS_URL` is not set: the Service of
/// kube-prometheus-stack in the namespace `monitoring` (arena-deploy,
/// `platform/kube-prometheus-stack/README.md`).
pub const DEFAULT_PROMETHEUS_URL: &str =
    "http://kube-prometheus-stack-prometheus.monitoring.svc.cluster.local:9090";

/// Everything the referee reads from its environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Address the HTTP server binds.
    pub listen_addr: SocketAddr,
    /// Log output settings.
    pub log: LogConfig,
    /// PostgreSQL connection string.
    pub database_url: DatabaseUrl,
    /// How long reasoning text is collected before it becomes one event.
    pub text_batch_window: Duration,
    /// Base URL of Prometheus.
    pub prometheus_url: Url,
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

        Ok(Self {
            listen_addr,
            log: LogConfig { format, level },
            database_url,
            text_batch_window,
            prometheus_url,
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

fn parse_listen_addr(value: &str) -> Result<SocketAddr, ConfigError> {
    value.parse().map_err(|_| ConfigError::Invalid {
        name: LISTEN_ADDR,
        reason: format!("{value:?} is not an IP address and port such as {DEFAULT_LISTEN_ADDR}"),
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
        assert_eq!(
            config.prometheus_url.as_str(),
            "http://kube-prometheus-stack-prometheus.monitoring.svc.cluster.local:9090/"
        );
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
