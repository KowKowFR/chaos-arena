//! Gateway configuration, read from environment variables only.

use std::net::SocketAddr;
use std::time::Duration;

use observability::{
    defences, parse_readiness_timeout, LogConfig, DEFAULT_READINESS_TIMEOUT, LOG_FORMAT_VAR,
    LOG_LEVEL_VAR, READINESS_TIMEOUT_VAR,
};
use reqwest::Url;

/// Address the gateway listens on: `LISTEN_ADDR`.
pub const LISTEN_ADDR_VAR: &str = "LISTEN_ADDR";
/// Base URL of the `tasks` service: `TASKS_URL` (required).
pub const TASKS_URL_VAR: &str = "TASKS_URL";
/// Upper bound, in milliseconds, for one upstream call: `UPSTREAM_TIMEOUT_MS`.
pub const UPSTREAM_TIMEOUT_VAR: &str = "UPSTREAM_TIMEOUT_MS";

/// Value of `LISTEN_ADDR` when the variable is not set.
pub const DEFAULT_LISTEN_ADDR: &str = "0.0.0.0:8080";
/// Value of `UPSTREAM_TIMEOUT_MS` when the variable is not set.
pub const DEFAULT_UPSTREAM_TIMEOUT: Duration = Duration::from_millis(2000);

/// Runtime configuration of the gateway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Socket address the HTTP server binds to.
    pub listen_addr: SocketAddr,
    /// Base URL of the `tasks` service, for example `http://tasks:8080`.
    pub tasks_url: Url,
    /// Total time allowed for one upstream call, from connecting to reading
    /// the last byte of the response body.
    pub upstream_timeout: Duration,
    /// `TASKS_PEERS`: `host:port` of every copy of `tasks`, when the gateway
    /// calls them one by one (a preventive defence, see [`crate::peers`]).
    pub tasks_peers: Option<String>,
    /// Time allowed for the `tasks` service to answer the readiness check:
    /// `READINESS_TIMEOUT_MS`, 1000 when the variable is not set.
    pub readiness_timeout: Duration,
    /// Log output: `LOG_FORMAT` (`json` or `text`, `json` when the variable
    /// is not set) and `LOG_LEVEL` (`info` when the variable is not set).
    pub log: LogConfig,
}

/// A configuration variable is missing or cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// A variable without a default is not set.
    #[error("{name} is required")]
    Missing {
        /// Name of the environment variable.
        name: &'static str,
    },
    /// A variable is set to a value the gateway cannot use.
    #[error("{name} is invalid ({value:?}): {reason}")]
    Invalid {
        /// Name of the environment variable.
        name: &'static str,
        /// The rejected value.
        value: String,
        /// Why the value was rejected.
        reason: String,
    },
}

impl Config {
    /// Reads the configuration from the process environment.
    ///
    /// A value that is not valid Unicode is read lossily, so it is reported
    /// as invalid instead of being taken for an unset variable.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_vars(|name| {
            std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
        })
    }

    /// Reads the configuration through `var`, which returns the value of a
    /// variable or `None` when it is not set.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let listen_addr = match var(LISTEN_ADDR_VAR) {
            Some(value) => parse_listen_addr(&value)?,
            None => parse_listen_addr(DEFAULT_LISTEN_ADDR)?,
        };
        let tasks_url = match var(TASKS_URL_VAR) {
            Some(value) => parse_tasks_url(&value)?,
            None => {
                return Err(ConfigError::Missing {
                    name: TASKS_URL_VAR,
                })
            }
        };
        let upstream_timeout = match var(UPSTREAM_TIMEOUT_VAR) {
            Some(value) => parse_upstream_timeout(&value)?,
            None => DEFAULT_UPSTREAM_TIMEOUT,
        };
        let guard = defences::switched_on(var(defences::CONFIG_GUARD_VAR).as_deref());
        let upstream_timeout =
            defences::guard_timeout(guard, upstream_timeout, DEFAULT_UPSTREAM_TIMEOUT);
        let readiness_timeout = match var(READINESS_TIMEOUT_VAR) {
            Some(value) => {
                parse_readiness_timeout(&value).map_err(|reason| ConfigError::Invalid {
                    name: READINESS_TIMEOUT_VAR,
                    value,
                    reason,
                })?
            }
            None => DEFAULT_READINESS_TIMEOUT,
        };
        Ok(Self {
            listen_addr,
            tasks_url,
            upstream_timeout,
            tasks_peers: var(crate::peers::TASKS_PEERS_VAR)
                .filter(|value| !value.trim().is_empty()),
            readiness_timeout,
            log: log_config(&var)?,
        })
    }
}

/// Reads `LOG_FORMAT` and `LOG_LEVEL` through `var`.
///
/// `main` calls it on its own when the rest of the configuration is
/// invalid, so the error is still logged in the format that was asked for.
pub fn log_config(var: impl Fn(&str) -> Option<String>) -> Result<LogConfig, ConfigError> {
    LogConfig::from_values(
        var(LOG_FORMAT_VAR).as_deref(),
        var(LOG_LEVEL_VAR).as_deref(),
    )
    .map_err(|err| ConfigError::Invalid {
        name: err.name,
        value: err.value,
        reason: err.reason,
    })
}

fn parse_listen_addr(value: &str) -> Result<SocketAddr, ConfigError> {
    value
        .parse()
        .map_err(|err: std::net::AddrParseError| ConfigError::Invalid {
            name: LISTEN_ADDR_VAR,
            value: value.to_owned(),
            reason: err.to_string(),
        })
}

fn parse_tasks_url(value: &str) -> Result<Url, ConfigError> {
    let invalid = |reason: String| ConfigError::Invalid {
        name: TASKS_URL_VAR,
        value: value.to_owned(),
        reason,
    };
    let url = Url::parse(value).map_err(|err| invalid(err.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("the scheme must be http or https".to_owned()));
    }
    if url.host_str().is_none() {
        return Err(invalid("the URL has no host".to_owned()));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid(
            "the URL must not have a query string or a fragment".to_owned(),
        ));
    }
    Ok(url)
}

fn parse_upstream_timeout(value: &str) -> Result<Duration, ConfigError> {
    let invalid = |reason: String| ConfigError::Invalid {
        name: UPSTREAM_TIMEOUT_VAR,
        value: value.to_owned(),
        reason,
    };
    let millis: u64 = value
        .parse()
        .map_err(|err: std::num::ParseIntError| invalid(err.to_string()))?;
    if millis == 0 {
        return Err(invalid("the timeout must be greater than zero".to_owned()));
    }
    Ok(Duration::from_millis(millis))
}

#[cfg(test)]
mod tests {
    use observability::LogFormat;
    use tracing::Level;

    use super::*;

    fn config(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        Config::from_vars(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn the_config_guard_replaces_an_absurd_upstream_timeout() {
        let wrong = [
            (TASKS_URL_VAR, "http://tasks:8080"),
            (UPSTREAM_TIMEOUT_VAR, "1"),
        ];
        assert_eq!(
            config(&wrong).unwrap().upstream_timeout,
            Duration::from_millis(1)
        );

        let guarded = [
            (TASKS_URL_VAR, "http://tasks:8080"),
            (UPSTREAM_TIMEOUT_VAR, "1"),
            ("CONFIG_GUARD", "on"),
        ];
        assert_eq!(
            config(&guarded).unwrap().upstream_timeout,
            DEFAULT_UPSTREAM_TIMEOUT
        );
    }

    #[test]
    fn defaults_apply_when_only_the_tasks_url_is_set() {
        let config = config(&[(TASKS_URL_VAR, "http://tasks:8080")]).unwrap();

        assert_eq!(config.listen_addr, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(config.tasks_url.as_str(), "http://tasks:8080/");
        assert_eq!(config.upstream_timeout, Duration::from_millis(2000));
        assert_eq!(config.readiness_timeout, Duration::from_millis(1000));
        assert_eq!(config.log.format, LogFormat::Json);
        assert_eq!(config.log.level, Level::INFO);
    }

    #[test]
    fn every_variable_can_be_overridden() {
        let config = config(&[
            (LISTEN_ADDR_VAR, "127.0.0.1:9000"),
            (TASKS_URL_VAR, "https://tasks.arena.svc:8443/internal"),
            (UPSTREAM_TIMEOUT_VAR, "250"),
            (READINESS_TIMEOUT_VAR, "400"),
            (LOG_FORMAT_VAR, "text"),
            (LOG_LEVEL_VAR, "debug"),
        ])
        .unwrap();

        assert_eq!(config.listen_addr, "127.0.0.1:9000".parse().unwrap());
        assert_eq!(
            config.tasks_url.as_str(),
            "https://tasks.arena.svc:8443/internal"
        );
        assert_eq!(config.upstream_timeout, Duration::from_millis(250));
        assert_eq!(config.readiness_timeout, Duration::from_millis(400));
        assert_eq!(config.log.format, LogFormat::Text);
        assert_eq!(config.log.level, Level::DEBUG);
    }

    #[test]
    fn an_unknown_log_format_or_level_is_rejected() {
        for (name, value) in [(LOG_FORMAT_VAR, "xml"), (LOG_LEVEL_VAR, "loud")] {
            let err = config(&[(TASKS_URL_VAR, "http://tasks:8080"), (name, value)]).unwrap_err();

            assert!(
                matches!(&err, ConfigError::Invalid { name: invalid, .. } if *invalid == name),
                "{name}={value:?} gave {err:?}"
            );
        }
    }

    #[test]
    fn the_log_settings_can_be_read_without_the_rest_of_the_configuration() {
        let log = log_config(|name| (name == LOG_FORMAT_VAR).then(|| "text".to_owned())).unwrap();

        assert_eq!(log.format, LogFormat::Text);
        assert_eq!(log.level, Level::INFO);
    }

    #[test]
    fn the_tasks_url_is_required() {
        assert_eq!(
            config(&[]),
            Err(ConfigError::Missing {
                name: TASKS_URL_VAR
            })
        );
    }

    #[test]
    fn an_unparsable_listen_address_is_rejected() {
        let err = config(&[
            (LISTEN_ADDR_VAR, "localhost"),
            (TASKS_URL_VAR, "http://tasks:8080"),
        ])
        .unwrap_err();

        assert!(matches!(
            err,
            ConfigError::Invalid {
                name: LISTEN_ADDR_VAR,
                ..
            }
        ));
    }

    #[test]
    fn a_tasks_url_that_is_not_an_http_base_url_is_rejected() {
        for value in [
            "",
            "tasks:8080",
            "ftp://tasks",
            "http://",
            "http://tasks:8080/?debug=1",
            "http://tasks:8080/#top",
        ] {
            let err = config(&[(TASKS_URL_VAR, value)]).unwrap_err();

            assert!(
                matches!(
                    err,
                    ConfigError::Invalid {
                        name: TASKS_URL_VAR,
                        ..
                    }
                ),
                "{value:?} gave {err:?}"
            );
        }
    }

    #[test]
    fn a_timeout_that_is_not_a_positive_number_of_milliseconds_is_rejected() {
        for name in [UPSTREAM_TIMEOUT_VAR, READINESS_TIMEOUT_VAR] {
            for value in ["", "0", "-5", "1.5", "2s"] {
                let err =
                    config(&[(TASKS_URL_VAR, "http://tasks:8080"), (name, value)]).unwrap_err();

                assert!(
                    matches!(&err, ConfigError::Invalid { name: invalid, .. } if *invalid == name),
                    "{name}={value:?} gave {err:?}"
                );
            }
        }
    }

    #[test]
    fn errors_name_the_variable_and_the_rejected_value() {
        let err = config(&[
            (TASKS_URL_VAR, "http://tasks:8080"),
            (UPSTREAM_TIMEOUT_VAR, "0"),
        ])
        .unwrap_err();

        assert_eq!(
            err.to_string(),
            "UPSTREAM_TIMEOUT_MS is invalid (\"0\"): the timeout must be greater than zero"
        );
    }
}
