//! Log output through `tracing`.

use std::error::Error as StdError;
use std::io::IsTerminal;

use crate::config::{LogConfig, LogFormat};

/// The global `tracing` subscriber could not be installed.
#[derive(Debug, thiserror::Error)]
#[error("failed to install the tracing subscriber")]
pub struct TelemetryError(#[source] Box<dyn StdError + Send + Sync>);

/// Installs the global `tracing` subscriber, which writes to standard output.
///
/// Call it once, before anything is logged. A second call fails because the
/// subscriber of a process cannot be replaced.
pub fn init(log: &LogConfig) -> Result<(), TelemetryError> {
    let builder = tracing_subscriber::fmt().with_max_level(log.level);
    let installed = match log.format {
        // Colours only help a person reading a terminal.
        LogFormat::Text => builder
            .with_ansi(std::io::stdout().is_terminal())
            .try_init(),
        LogFormat::Json => builder.json().try_init(),
    };
    installed.map_err(TelemetryError)
}

#[cfg(test)]
mod tests {
    use tracing::Level;

    use super::*;

    #[test]
    fn init_installs_the_subscriber_once() {
        let log = LogConfig {
            format: LogFormat::Json,
            level: Level::WARN,
        };

        // Both calls live in one test: the subscriber is global to the process.
        init(&log).unwrap();
        assert!(tracing::enabled!(Level::WARN));
        assert!(!tracing::enabled!(Level::INFO));

        let second = init(&log).unwrap_err();
        assert_eq!(
            second.to_string(),
            "failed to install the tracing subscriber"
        );
    }
}
