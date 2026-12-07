//! Log output through `tracing`.
//!
//! With `LOG_FORMAT=json`, the default, every event is one JSON object on one
//! line of standard output. The keys always come in the same order, the
//! useful ones first, because the logs are read through tools that cut long
//! outputs:
//!
//! ```json
//! {"timestamp":"2026-01-31T12:34:56.123456Z","level":"INFO","service":"gateway","message":"request completed","request_id":"3f0c…","method":"GET","route":"/api/tasks","status":200,"duration_ms":3.2}
//! ```
//!
//! `timestamp`, `level`, `service` and `message` are on every line.
//! `request_id`, `method` and `route` are on every line written while a
//! request is handled. `status` and `duration_ms` are on the line that closes
//! a request. Any other field follows in alphabetical order, and `target`
//! closes the lines of the `DEBUG` and `TRACE` levels.
//!
//! `LOG_FORMAT=text` writes the same events as readable lines, for a
//! terminal.

use std::collections::BTreeMap;
use std::error::Error as StdError;
use std::fmt;
use std::io::{self, IsTerminal};
use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::Value;
use tracing::field::{Field, Visit};
use tracing::subscriber::NoSubscriber;
use tracing::{Dispatch, Event, Level, Subscriber};
use tracing_subscriber::fmt::format::{JsonFields, Writer};
use tracing_subscriber::fmt::time::{FormatTime, SystemTime};
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, FormattedFields, MakeWriter};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;

/// Shape of the log lines: `LOG_FORMAT`, `json` or `text`.
pub const LOG_FORMAT_VAR: &str = "LOG_FORMAT";
/// Most verbose level written: `LOG_LEVEL`, one of `trace`, `debug`, `info`,
/// `warn`, `error`.
pub const LOG_LEVEL_VAR: &str = "LOG_LEVEL";

/// Keys written right after `timestamp`, `level` and `service`, in this
/// order, when the line has them.
const LEADING_KEYS: [&str; 6] = [
    "message",
    "request_id",
    "method",
    "route",
    "status",
    "duration_ms",
];

/// Log output settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogConfig {
    /// Shape of each log line.
    pub format: LogFormat,
    /// Most verbose level that is written.
    pub level: Level,
}

/// JSON lines at the `info` level: what a deployed service must write, so a
/// forgotten variable cannot break the log contract.
impl Default for LogConfig {
    fn default() -> Self {
        Self {
            format: LogFormat::Json,
            level: Level::INFO,
        }
    }
}

impl LogConfig {
    /// Builds the settings from the values of `LOG_FORMAT` and `LOG_LEVEL`;
    /// `None` stands for a variable that is not set and keeps the default.
    pub fn from_values(
        format: Option<&str>,
        level: Option<&str>,
    ) -> Result<Self, InvalidLogSetting> {
        let invalid = |name, value: &str, reason| InvalidLogSetting {
            name,
            value: value.to_owned(),
            reason,
        };
        let default = Self::default();
        let format = match format {
            Some(value) => value
                .parse()
                .map_err(|reason| invalid(LOG_FORMAT_VAR, value, reason))?,
            None => default.format,
        };
        let level = match level {
            Some(value) => {
                parse_log_level(value).map_err(|reason| invalid(LOG_LEVEL_VAR, value, reason))?
            }
            None => default.level,
        };
        Ok(Self { format, level })
    }
}

/// `LOG_FORMAT` or `LOG_LEVEL` holds a value that cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{name} is invalid ({value:?}): {reason}")]
pub struct InvalidLogSetting {
    /// Name of the environment variable.
    pub name: &'static str,
    /// The rejected value.
    pub value: String,
    /// Why the value was rejected.
    pub reason: String,
}

/// Shape of each log line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LogFormat {
    /// Human-readable lines, for a terminal.
    Text,
    /// One JSON object per line, for a log collector.
    #[default]
    Json,
}

impl FromStr for LogFormat {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            _ => Err("expected one of text, json".to_owned()),
        }
    }
}

/// Parses a value of `LOG_LEVEL`, whatever its case. The error is the reason
/// the value was rejected.
pub fn parse_log_level(value: &str) -> Result<Level, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "trace" => Ok(Level::TRACE),
        "debug" => Ok(Level::DEBUG),
        "info" => Ok(Level::INFO),
        "warn" => Ok(Level::WARN),
        "error" => Ok(Level::ERROR),
        _ => Err("expected one of trace, debug, info, warn, error".to_owned()),
    }
}

/// The global `tracing` subscriber could not be installed.
#[derive(Debug, thiserror::Error)]
#[error("failed to install the tracing subscriber")]
pub struct InitError(#[source] Box<dyn StdError + Send + Sync>);

/// Installs the global `tracing` subscriber of `service`, which writes to
/// standard output.
///
/// Call it once, before anything is logged. A second call fails because the
/// subscriber of a process cannot be replaced.
pub fn init(service: &'static str, config: &LogConfig) -> Result<(), InitError> {
    dispatch(service, config, io::stdout)
        .try_init()
        .map_err(|error| InitError(Box::new(error)))
}

/// Builds the subscriber of `service` without installing it: every event is
/// written to `writer` in the configured format.
///
/// [`init`] is what a service calls. This one exists for the tests, which
/// give every service its own output.
pub fn dispatch<W>(service: &'static str, config: &LogConfig, writer: W) -> Dispatch
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    let builder = tracing_subscriber::fmt()
        .with_max_level(config.level)
        .with_writer(writer);
    match config.format {
        // Colours only help a person reading a terminal.
        LogFormat::Text => builder
            .with_ansi(io::stdout().is_terminal())
            .finish()
            .into(),
        LogFormat::Json => builder
            .fmt_fields(JsonFields::new())
            .event_format(JsonLines { service })
            .finish()
            .into(),
    }
}

/// Renders an error and its sources on one line: `outer: cause: root cause`.
pub fn error_chain(error: &(dyn StdError + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        // Some errors already quote their source in their own message.
        if !text.ends_with(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

/// Event formatter of the JSON format: see the module documentation.
struct JsonLines {
    service: &'static str,
}

impl<S, N> FormatEvent<S, N> for JsonLines
where
    S: Subscriber + for<'lookup> LookupSpan<'lookup>,
    N: for<'writer> FormatFields<'writer> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut fields = BTreeMap::new();
        // The fields of the spans the event happens in, from the outermost
        // to the innermost, then the fields of the event itself: the closest
        // value of a key wins.
        if let Some(scope) = ctx.event_scope() {
            for span in scope.from_root() {
                let extensions = span.extensions();
                let Some(formatted) = extensions.get::<FormattedFields<N>>() else {
                    continue;
                };
                if let Ok(Value::Object(span_fields)) = serde_json::from_str(&formatted.fields) {
                    fields.extend(span_fields);
                }
            }
        }
        event.record(&mut JsonVisitor(&mut fields));

        let metadata = event.metadata();
        writer.write_str("{\"timestamp\":\"")?;
        SystemTime.format_time(&mut writer)?;
        write!(writer, "\",\"level\":\"{}\"", metadata.level())?;
        write_entry(&mut writer, "service", &Value::from(self.service))?;
        for key in LEADING_KEYS {
            if let Some(value) = fields.remove(key) {
                write_entry(&mut writer, key, &value)?;
            }
        }
        for (key, value) in &fields {
            write_entry(&mut writer, key, value)?;
        }
        if *metadata.level() > Level::INFO {
            write_entry(&mut writer, "target", &Value::from(metadata.target()))?;
        }
        writer.write_str("}\n")
    }
}

/// Writes `,"key":value`.
fn write_entry(writer: &mut Writer<'_>, key: &str, value: &Value) -> fmt::Result {
    write!(writer, ",{}:{value}", Value::from(key))
}

/// Collects the fields of an event as JSON values.
struct JsonVisitor<'a>(&'a mut BTreeMap<String, Value>);

impl JsonVisitor<'_> {
    fn insert(&mut self, field: &Field, value: Value) {
        self.0.insert(field.name().to_owned(), value);
    }
}

impl Visit for JsonVisitor<'_> {
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.insert(field, Value::from(value));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.insert(field, Value::from(value));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.insert(field, Value::from(value));
    }

    fn record_i128(&mut self, field: &Field, value: i128) {
        let value =
            i64::try_from(value).map_or_else(|_| Value::from(value.to_string()), Value::from);
        self.insert(field, value);
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        let value =
            u64::try_from(value).map_or_else(|_| Value::from(value.to_string()), Value::from);
        self.insert(field, value);
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.insert(field, Value::from(value));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.insert(field, Value::from(value));
    }

    fn record_error(&mut self, field: &Field, value: &(dyn StdError + 'static)) {
        self.insert(field, Value::from(error_chain(value)));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.insert(field, Value::from(format!("{value:?}")));
    }
}

/// A log output kept in memory, for the tests: give a clone to [`dispatch`]
/// and read what was written with [`MemoryWriter::lines`].
///
/// A test installs its subscriber for one thread only
/// (`tracing::dispatcher::set_default`) while other tests of the same
/// process log from other threads. `tracing` caches, for every call site,
/// whether anybody listens, and as long as a single subscriber is registered
/// it only asks the thread that reaches the call site first: a thread
/// without subscriber would switch the call site off for everyone. Creating
/// a `MemoryWriter` therefore registers a second, silent subscriber for the
/// life of the process, which makes `tracing` ask every subscriber.
#[derive(Debug, Clone)]
pub struct MemoryWriter {
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl Default for MemoryWriter {
    fn default() -> Self {
        static SILENT: OnceLock<Dispatch> = OnceLock::new();
        SILENT.get_or_init(|| Dispatch::new(NoSubscriber::new()));
        Self {
            bytes: Arc::default(),
        }
    }
}

impl MemoryWriter {
    /// Creates an empty output.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the lines written so far.
    pub fn lines(&self) -> Vec<String> {
        let bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl io::Write for MemoryWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'writer> MakeWriter<'writer> for MemoryWriter {
    type Writer = Self;

    fn make_writer(&'writer self) -> Self::Writer {
        self.clone()
    }
}

#[cfg(test)]
mod tests {
    use tracing::dispatcher::with_default;

    use super::*;

    /// Runs `emit` with a subscriber of the service `tasks` and returns the
    /// lines it wrote.
    fn capture(config: &LogConfig, emit: impl FnOnce()) -> Vec<String> {
        let output = MemoryWriter::new();
        with_default(&dispatch("tasks", config, output.clone()), emit);
        output.lines()
    }

    fn capture_json(emit: impl FnOnce()) -> Vec<Value> {
        capture(&LogConfig::default(), emit)
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The keys of a JSON line, in the order they were written.
    fn keys(line: &str) -> Vec<String> {
        let mut keys = Vec::new();
        let mut rest = line;
        while let Some(start) = rest.find("\"") {
            let after = &rest[start + 1..];
            let end = after.find('"').unwrap();
            if after[end + 1..].starts_with(':') {
                keys.push(after[..end].to_owned());
            }
            rest = &after[end + 1..];
        }
        keys
    }

    #[test]
    fn the_defaults_are_json_at_the_info_level() {
        let config = LogConfig::from_values(None, None).unwrap();

        assert_eq!(config, LogConfig::default());
        assert_eq!(config.format, LogFormat::Json);
        assert_eq!(config.level, Level::INFO);
    }

    #[test]
    fn the_format_and_the_level_are_read_whatever_their_case() {
        let config = LogConfig::from_values(Some("Text"), Some("WARN")).unwrap();

        assert_eq!(config.format, LogFormat::Text);
        assert_eq!(config.level, Level::WARN);
        for (value, level) in [
            ("trace", Level::TRACE),
            ("debug", Level::DEBUG),
            ("info", Level::INFO),
            ("warn", Level::WARN),
            ("error", Level::ERROR),
        ] {
            assert_eq!(parse_log_level(value), Ok(level));
        }
    }

    #[test]
    fn invalid_log_settings_name_the_variable() {
        let format = LogConfig::from_values(Some("xml"), None).unwrap_err();
        assert_eq!(format.name, LOG_FORMAT_VAR);
        assert_eq!(
            format.to_string(),
            "LOG_FORMAT is invalid (\"xml\"): expected one of text, json"
        );

        for level in ["", "verbose", "3"] {
            let error = LogConfig::from_values(None, Some(level)).unwrap_err();
            assert_eq!(error.name, LOG_LEVEL_VAR, "{level:?}");
            assert_eq!(error.value, level);
        }
    }

    #[test]
    fn an_event_is_one_json_object_on_one_line() {
        let lines = capture(&LogConfig::default(), || {
            tracing::info!(listen_addr = "0.0.0.0:8080", workers = 4, "tasks listening");
        });

        assert_eq!(lines.len(), 1);
        let line: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(line["level"], "INFO");
        assert_eq!(line["service"], "tasks");
        assert_eq!(line["message"], "tasks listening");
        assert_eq!(line["listen_addr"], "0.0.0.0:8080");
        assert_eq!(line["workers"], 4);
        // RFC 3339 in UTC, for example 2026-01-31T12:34:56.123456Z.
        let timestamp = line["timestamp"].as_str().unwrap();
        assert_eq!(timestamp.len(), 27, "{timestamp}");
        assert!(
            timestamp.ends_with('Z') && &timestamp[10..11] == "T",
            "{timestamp}"
        );
    }

    #[test]
    fn the_keys_come_in_a_stable_order_with_the_useful_ones_first() {
        let lines = capture(&LogConfig::default(), || {
            let span = tracing::error_span!(
                "request",
                route = "/api/tasks",
                request_id = "abc-123",
                method = "POST"
            );
            let _entered = span.enter();
            tracing::info!(
                zone = "eu",
                duration_ms = 52.5,
                attempt = 2,
                status = 201,
                "request completed"
            );
        });

        assert_eq!(
            keys(&lines[0]),
            [
                "timestamp",
                "level",
                "service",
                "message",
                "request_id",
                "method",
                "route",
                "status",
                "duration_ms",
                "attempt",
                "zone"
            ]
        );
        let line: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(line["status"], 201);
        assert_eq!(line["duration_ms"], 52.5);
    }

    #[test]
    fn every_line_written_inside_a_span_carries_its_fields() {
        let lines = capture_json(|| {
            tracing::info!("before");
            let span = tracing::error_span!("request", request_id = "abc-123", method = "GET");
            span.in_scope(|| {
                tracing::info!("first");
                let inner = tracing::info_span!("query", table = "tasks");
                inner.in_scope(|| tracing::warn!(rows = 0, "second"));
            });
            tracing::info!("after");
        });

        let ids: Vec<Option<&str>> = lines
            .iter()
            .map(|line| line["request_id"].as_str())
            .collect();
        assert_eq!(ids, [None, Some("abc-123"), Some("abc-123"), None]);
        assert_eq!(lines[2]["table"], "tasks");
        assert_eq!(lines[2]["method"], "GET");
        assert_eq!(lines[2]["rows"], 0);
    }

    #[test]
    fn a_field_of_the_event_wins_over_the_same_field_of_a_span() {
        let lines = capture_json(|| {
            let span = tracing::error_span!("request", status = "pending");
            span.in_scope(|| tracing::info!(status = 200, "done"));
        });

        assert_eq!(lines[0]["status"], 200);
    }

    #[test]
    fn the_request_fields_survive_a_level_above_info() {
        let config = LogConfig {
            format: LogFormat::Json,
            level: Level::WARN,
        };

        let lines = capture(&config, || {
            let span = tracing::error_span!("request", request_id = "abc-123");
            span.in_scope(|| {
                tracing::info!("filtered out");
                tracing::warn!("kept");
            });
        });

        assert_eq!(lines.len(), 1);
        let line: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(line["message"], "kept");
        assert_eq!(line["request_id"], "abc-123");
    }

    #[test]
    fn text_with_quotes_and_line_breaks_stays_on_one_line() {
        let lines = capture(&LogConfig::default(), || {
            tracing::warn!(reason = "said \"no\"\nthen left", "odd \\ input");
        });

        assert_eq!(lines.len(), 1);
        let line: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(line["reason"], "said \"no\"\nthen left");
        assert_eq!(line["message"], "odd \\ input");
    }

    #[test]
    fn errors_are_written_with_their_causes() {
        let cause = io::Error::other("connection refused");
        let error = InitError(Box::new(cause));

        let lines = capture_json(|| {
            let error: &(dyn StdError + 'static) = &error;
            tracing::error!(error, "start-up failed");
        });

        assert_eq!(
            lines[0]["error"],
            "failed to install the tracing subscriber: connection refused"
        );
        assert_eq!(lines[0]["level"], "ERROR");
    }

    #[test]
    fn the_target_is_only_written_below_the_info_level() {
        let config = LogConfig {
            format: LogFormat::Json,
            level: Level::TRACE,
        };

        let lines = capture(&config, || {
            tracing::info!("info");
            tracing::debug!("debug");
        });

        assert!(!lines[0].contains("\"target\""), "{}", lines[0]);
        assert_eq!(keys(&lines[1]).last().unwrap(), "target");
    }

    #[test]
    fn the_text_format_is_readable_and_not_json() {
        let config = LogConfig {
            format: LogFormat::Text,
            level: Level::INFO,
        };

        let lines = capture(&config, || {
            let span = tracing::error_span!("request", request_id = "abc-123");
            span.in_scope(|| tracing::info!(status = 200, "request completed"));
        });

        assert_eq!(lines.len(), 1);
        assert!(serde_json::from_str::<Value>(&lines[0]).is_err());
        for part in ["INFO", "request completed", "abc-123", "status=200"] {
            assert!(lines[0].contains(part), "{part}: {}", lines[0]);
        }
    }

    #[test]
    fn init_installs_the_subscriber_once() {
        let config = LogConfig {
            format: LogFormat::Json,
            level: Level::WARN,
        };

        // Both calls live in one test: the subscriber is global to the process.
        init("tasks", &config).unwrap();
        assert!(tracing::enabled!(Level::WARN));
        assert!(!tracing::enabled!(Level::INFO));

        let second = init("tasks", &config).unwrap_err();
        assert_eq!(
            second.to_string(),
            "failed to install the tracing subscriber"
        );
    }
}
