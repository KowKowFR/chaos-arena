//! The PostgreSQL database of the referee: connection, migrations and typed
//! queries.
//!
//! The schema is created by the migrations in `migrations/`, embedded in the
//! binary and applied at startup by [`migrate`]. `docs/referee-database.md`
//! describes every table, its constraints and indexes, and how to add a
//! migration.
//!
//! # Layout
//!
//! One module per table. Each holds the queries on its table as free functions
//! that take the database first and speak the domain types of the `common`
//! crate, so nothing outside this module depends on column names or SQL types:
//!
//! | Module         | Table        | Domain type                                    |
//! | -------------- | ------------ | ---------------------------------------------- |
//! | [`tournaments`] | `tournaments` | [`Tournament`](common::read_api::Tournament), or a JSON configuration |
//! | [`rounds`]      | `rounds`      | [`Round`](common::Round)                       |
//! | [`attacks`]     | `attacks`     | [`Attack`](common::Attack)                     |
//! | [`injections`]  | `injections`  | [`Injection`](crate::faults::Injection)        |
//! | [`tool_calls`]  | `tool_calls`  | [`ToolCall`](common::ToolCall), [`ToolResult`](common::ToolResult) |
//! | [`diagnoses`]   | `diagnoses`   | [`GradedDiagnosis`](common::GradedDiagnosis)   |
//! | [`llm_calls`]   | `llm_calls`   | [`LlmUsage`](common::LlmUsage)                 |
//! | [`events`]      | `events`      | [`Event`](common::Event)                       |
//! | [`idempotency_keys`] | `idempotency_keys` | the answers given to the agents' keyed requests |
//! | [`read_api`]    | several       | the read-only queries of the read API, which join tables |
//!
//! [`engine_lock`] holds no table: it is the advisory lock that keeps a
//! second engine from playing on the same database.
//!
//! A new query goes next to the others of its table. Every function is one SQL
//! statement and accepts any executor: the pool (`&state.db`), a connection or
//! a transaction (`&mut *tx`), so callers decide what is atomic.
//!
//! Queries are checked at run time: no database exists when the crate is
//! built. The tests in `tests/postgres.rs` run every query against a real
//! PostgreSQL.
//!
//! # What the database cannot hold
//!
//! - An unsigned 64-bit integer above `i64::MAX`: rejected with
//!   [`DbError::OutOfRange`] before anything is sent.
//! - More than microseconds in a timestamp: the extra digits are dropped.
//!   Functions that return what they stored (see [`events::append`]) return
//!   the stored instant.
//! - The character U+0000 in a text or JSON value: PostgreSQL refuses it, and
//!   the query fails with [`DbError::Database`].
//!
//! # Errors
//!
//! Constraint violations come back as [`DbError::Database`];
//! [`DbError::constraint`] gives the name of the violated constraint, which is
//! stable and listed in the schema document (`attacks_pkey` is "this round
//! already has an attack").

use std::str::FromStr;
use std::time::Duration;

use common::UnknownName;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, Connection, PgPool};

use crate::config::DatabaseUrl;

pub mod attacks;
pub mod diagnoses;
pub mod engine_lock;
pub mod events;
pub mod idempotency_keys;
pub mod injections;
pub mod llm_calls;
pub mod read_api;
pub mod rounds;
pub mod tool_calls;
pub mod tournaments;

/// Migrations of the referee, embedded at compile time from `migrations/`.
pub static MIGRATOR: Migrator = sqlx::migrate!();

/// How long [`connect`] keeps trying the first connection before it gives up.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The wait before the first new attempt at a refused connection; it doubles
/// after each attempt, up to [`MAX_RETRY_DELAY`]. A new pod's traffic can be
/// refused for about half a second while the network policies are programmed.
pub const FIRST_RETRY_DELAY: Duration = Duration::from_millis(100);

/// The longest wait between two attempts at the first connection.
pub const MAX_RETRY_DELAY: Duration = Duration::from_secs(1);

/// How long a query waits for a free connection of the pool before it fails,
/// so a database outage shows up as errors rather than hanging requests.
pub const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

/// Largest number of connections the pool opens.
pub const MAX_CONNECTIONS: u32 = 10;

/// Name the referee's connections report to PostgreSQL (`pg_stat_activity`).
const APPLICATION_NAME: &str = "referee";

/// An error of the database layer.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// The server did not answer the first connection in time.
    #[error("PostgreSQL did not answer within {} s", .0.as_secs())]
    ConnectTimeout(Duration),
    /// The connection or a query failed. Constraint violations are here; see
    /// [`DbError::constraint`].
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    /// A migration could not be applied.
    #[error(transparent)]
    Migrate(#[from] MigrateError),
    /// A value is too large for its column. Nothing was written.
    #[error("{field} is too large to be stored: {value}")]
    OutOfRange {
        /// The field of the domain type.
        field: &'static str,
        /// The rejected value.
        value: u64,
    },
    /// A value could not be turned into JSON. Nothing was written.
    #[error("{field} cannot be written as JSON")]
    Encode {
        /// The field of the domain type.
        field: &'static str,
        /// What serde reported.
        #[source]
        source: serde_json::Error,
    },
    /// A stored value does not fit the domain type it is read into: the row
    /// was written by something other than this module, or by a newer version
    /// of it.
    #[error("stored value of {column} is invalid: {reason}")]
    InvalidStoredValue {
        /// The column, as `table.column`.
        column: &'static str,
        /// What is wrong with the value.
        reason: String,
    },
}

impl DbError {
    /// The name of the constraint a query violated, e.g. `"attacks_pkey"`;
    /// `None` for every other failure.
    #[must_use]
    pub fn constraint(&self) -> Option<&str> {
        match self {
            Self::Database(sqlx::Error::Database(error)) => error.constraint(),
            _ => None,
        }
    }
}

/// Opens the connection pool of the referee.
///
/// The server must be reachable now: the first connection is opened before
/// the function returns, and a failure reports its real cause (connection
/// refused, wrong password, unknown database). A connection that fails for a
/// passing reason (refused or reset, or a server still starting up) is tried
/// again with a short backoff, for at most [`CONNECT_TIMEOUT`] in all.
///
/// Every connection uses the UTC time zone (`sqlx` sets it), so SQL such as
/// `date_trunc('month', now())` works on UTC months.
pub async fn connect(url: &DatabaseUrl) -> Result<PgPool, DbError> {
    connect_within(url, CONNECT_TIMEOUT).await
}

/// [`connect`], trying the first connection for at most `timeout`.
async fn connect_within(url: &DatabaseUrl, timeout: Duration) -> Result<PgPool, DbError> {
    let options = connect_options(url)?;

    // The pool retries a refused connection until its own timeout, then only
    // says that it timed out. One plain connection first reports the cause.
    let probe = retry_passing_failures(timeout, || options.connect()).await?;
    probe.close().await?;

    let pool = PgPoolOptions::new()
        .max_connections(MAX_CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect_with(options)
        .await?;
    Ok(pool)
}

/// Runs `attempt` until it succeeds, fails for a reason that does not pass,
/// or `timeout` is spent. Waits [`FIRST_RETRY_DELAY`] after the first
/// passing failure, then twice as long each time, up to [`MAX_RETRY_DELAY`].
///
/// When the time is spent while an attempt is pending, the result is
/// [`DbError::ConnectTimeout`]; when the next wait would end after it, the
/// last failure is returned, so its real cause is reported.
async fn retry_passing_failures<T, F, Fut>(timeout: Duration, mut attempt: F) -> Result<T, DbError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, sqlx::Error>>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    let mut delay = FIRST_RETRY_DELAY;
    loop {
        let error = match tokio::time::timeout_at(deadline, attempt()).await {
            Err(_) => return Err(DbError::ConnectTimeout(timeout)),
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(error)) => error,
        };
        if !is_passing(&error) || tokio::time::Instant::now() + delay >= deadline {
            return Err(error.into());
        }
        tracing::warn!(%error, retry_in_ms = delay.as_millis(), "PostgreSQL refused the connection, trying again");
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(MAX_RETRY_DELAY);
    }
}

/// Whether a failed connection may succeed when tried again soon: the server
/// is not reachable yet (refused, reset) or is still starting up (`57P03`).
/// A wrong password or an unknown database is not.
fn is_passing(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Io(_) => true,
        sqlx::Error::Database(error) => error.code().as_deref() == Some("57P03"),
        _ => false,
    }
}

/// Builds a pool that opens its first connection only when a query needs one.
///
/// For code that needs an [`AppState`](crate::AppState) but may never touch
/// the database, such as tests of handlers that do not query it. Must be
/// called from within a Tokio runtime.
pub fn connect_lazy(url: &DatabaseUrl) -> Result<PgPool, DbError> {
    let pool = PgPoolOptions::new()
        .max_connections(MAX_CONNECTIONS)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect_lazy_with(connect_options(url)?);
    Ok(pool)
}

/// Applies the migrations that are not applied yet, in order.
///
/// Safe to call from several processes at once: `sqlx` takes a lock in the
/// database while it runs. It fails when the database holds a migration this
/// binary does not know, or one whose content changed since it was applied.
pub async fn migrate(pool: &PgPool) -> Result<(), DbError> {
    MIGRATOR.run(pool).await?;
    Ok(())
}

fn connect_options(url: &DatabaseUrl) -> Result<PgConnectOptions, DbError> {
    let options = PgConnectOptions::from_str(url.connection_string())?;
    Ok(options.application_name(APPLICATION_NAME))
}

/// Converts an unsigned 64-bit integer to the `bigint` it is stored as.
fn to_bigint(field: &'static str, value: u64) -> Result<i64, DbError> {
    i64::try_from(value).map_err(|_| DbError::OutOfRange { field, value })
}

/// Converts a stored integer to the integer type of the domain.
fn from_stored<S, T>(column: &'static str, value: S) -> Result<T, DbError>
where
    S: Copy + std::fmt::Display,
    T: TryFrom<S>,
{
    T::try_from(value).map_err(|_| DbError::InvalidStoredValue {
        column,
        reason: format!("{value} is out of range"),
    })
}

/// Parses a stored wire name into its enum.
fn parse_name<T>(column: &'static str, value: &str) -> Result<T, DbError>
where
    T: FromStr<Err = UnknownName>,
{
    value
        .parse()
        .map_err(|error: UnknownName| DbError::InvalidStoredValue {
            column,
            reason: error.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use common::{DiagnosisOutcome, FaultKind, Phase, RefusalReason, Service, Side, ToolKind};

    use super::*;

    fn sql() -> String {
        MIGRATOR
            .iter()
            .map(|migration| migration.sql.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn migrations_are_embedded_in_version_order() {
        let versions: Vec<i64> = MIGRATOR.iter().map(|migration| migration.version).collect();

        assert_eq!(versions.first(), Some(&1));
        assert!(
            versions.windows(2).all(|pair| pair[0] < pair[1]),
            "{versions:?}"
        );
    }

    #[test]
    fn migrations_create_the_nine_tables() {
        let sql = sql();

        for table in [
            "tournaments",
            "rounds",
            "attacks",
            "injections",
            "tool_calls",
            "diagnoses",
            "llm_calls",
            "events",
            "idempotency_keys",
        ] {
            assert!(sql.contains(&format!("CREATE TABLE {table} (")), "{table}");
        }
    }

    /// A cheap guard that runs without a database: a wire name added to
    /// `common` must appear in a migration. The tests against PostgreSQL
    /// check that every name is really accepted by its column.
    #[test]
    fn migrations_mention_every_wire_name_of_the_closed_vocabularies() {
        let sql = sql();
        let names = Phase::ALL
            .map(Phase::as_str)
            .into_iter()
            .chain(Side::ALL.map(Side::as_str))
            .chain(FaultKind::ALL.map(FaultKind::as_str))
            .chain(Service::ALL.map(Service::as_str))
            .chain(ToolKind::ALL.map(ToolKind::as_str))
            .chain(RefusalReason::ALL.map(RefusalReason::as_str))
            .chain(DiagnosisOutcome::ALL.map(DiagnosisOutcome::as_str));

        for name in names {
            assert!(
                sql.contains(&format!("'{name}'")),
                "{name} is in no migration"
            );
        }
    }

    #[test]
    fn to_bigint_accepts_everything_up_to_the_largest_bigint() {
        assert_eq!(to_bigint("field", 0).unwrap(), 0);
        assert_eq!(to_bigint("field", i64::MAX as u64).unwrap(), i64::MAX);
    }

    #[test]
    fn to_bigint_rejects_larger_values_and_names_the_field() {
        let error = to_bigint("cost_micro_usd", u64::MAX).unwrap_err();

        assert!(matches!(
            error,
            DbError::OutOfRange {
                field: "cost_micro_usd",
                value: u64::MAX
            }
        ));
        assert_eq!(
            error.to_string(),
            "cost_micro_usd is too large to be stored: 18446744073709551615"
        );
    }

    #[test]
    fn from_stored_converts_values_in_range() {
        assert_eq!(from_stored::<i64, u32>("rounds.number", 7).unwrap(), 7);
        assert_eq!(
            from_stored::<i64, u64>("events.seq", i64::MAX).unwrap(),
            i64::MAX as u64
        );
        assert_eq!(from_stored::<i16, u8>("diagnoses.attempt", 3).unwrap(), 3);
    }

    #[test]
    fn from_stored_rejects_values_out_of_range_and_names_the_column() {
        let error = from_stored::<i64, u32>("rounds.number", -1).unwrap_err();

        assert_eq!(
            error.to_string(),
            "stored value of rounds.number is invalid: -1 is out of range"
        );
        assert!(from_stored::<i64, u32>("rounds.number", 4_294_967_296).is_err());
        assert!(from_stored::<i16, u8>("diagnoses.attempt", 256).is_err());
    }

    #[test]
    fn parse_name_reads_wire_names() {
        assert_eq!(
            parse_name::<Phase>("rounds.phase", "in_progress").unwrap(),
            Phase::InProgress
        );
        assert_eq!(
            parse_name::<Side>("rounds.winner", "blue").unwrap(),
            Side::Blue
        );
    }

    #[test]
    fn parse_name_rejects_unknown_names_and_names_the_column() {
        let error = parse_name::<Phase>("rounds.phase", "paused").unwrap_err();

        assert_eq!(
            error.to_string(),
            "stored value of rounds.phase is invalid: unknown phase: `paused`"
        );
    }

    #[test]
    fn constraint_is_none_for_errors_that_are_not_violations() {
        let out_of_range = DbError::OutOfRange {
            field: "seq",
            value: u64::MAX,
        };
        let closed = DbError::Database(sqlx::Error::PoolClosed);

        assert_eq!(out_of_range.constraint(), None);
        assert_eq!(closed.constraint(), None);
    }

    #[test]
    fn connect_options_reject_a_url_sqlx_cannot_use_without_echoing_it() {
        let url: DatabaseUrl = "postgres://arena:s3cret@127.0.0.1:5432/arena?sslmode=nope"
            .parse()
            .unwrap();

        let error = connect_options(&url).unwrap_err().to_string();

        assert!(!error.contains("s3cret"), "{error}");
    }

    #[tokio::test]
    async fn connect_lazy_opens_no_connection() {
        // Nothing listens on port 1: a real connection attempt would fail.
        let url: DatabaseUrl = "postgres://arena:arena@127.0.0.1:1/arena".parse().unwrap();

        let pool = connect_lazy(&url).unwrap();

        assert_eq!(pool.size(), 0);
    }

    #[tokio::test]
    async fn connect_reports_why_the_server_is_unreachable() {
        // A port that was free a moment ago: the connection is refused.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url: DatabaseUrl = format!("postgres://arena:s3cret@127.0.0.1:{port}/arena")
            .parse()
            .unwrap();

        // Tried again for the given time, then the cause is reported.
        let error = connect_within(&url, Duration::from_millis(500))
            .await
            .unwrap_err();

        assert!(
            matches!(error, DbError::Database(sqlx::Error::Io(_))),
            "{error:?}"
        );
        assert!(
            !format!("{error} {error:?}").contains("s3cret"),
            "{error:?}"
        );
    }

    fn refused() -> sqlx::Error {
        sqlx::Error::Io(std::io::ErrorKind::ConnectionRefused.into())
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_refused_at_first_is_tried_again_until_it_succeeds() {
        let started = tokio::time::Instant::now();
        let mut attempts = 0;

        let result = retry_passing_failures(CONNECT_TIMEOUT, || {
            attempts += 1;
            let outcome = if attempts <= 3 {
                Err(refused())
            } else {
                Ok(attempts)
            };
            async move { outcome }
        })
        .await;

        assert_eq!(result.unwrap(), 4);
        // 100 ms, then 200 ms, then 400 ms: about the half second a new pod
        // waits for its network policies, well within the bound.
        assert_eq!(started.elapsed(), Duration::from_millis(700));
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_refused_for_good_fails_with_its_cause_within_the_bound() {
        let started = tokio::time::Instant::now();
        let mut attempts = 0;

        let result: Result<(), DbError> = retry_passing_failures(CONNECT_TIMEOUT, || {
            attempts += 1;
            async { Err(refused()) }
        })
        .await;

        let error = result.unwrap_err();
        assert!(
            matches!(error, DbError::Database(sqlx::Error::Io(_))),
            "{error:?}"
        );
        assert!(
            started.elapsed() < CONNECT_TIMEOUT,
            "{:?}",
            started.elapsed()
        );
        assert!(attempts > 5, "{attempts}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_that_does_not_pass_is_not_tried_again() {
        let mut attempts = 0;

        let result: Result<(), DbError> = retry_passing_failures(CONNECT_TIMEOUT, || {
            attempts += 1;
            async { Err(sqlx::Error::Configuration("wrong".into())) }
        })
        .await;

        assert!(matches!(
            result,
            Err(DbError::Database(sqlx::Error::Configuration(_)))
        ));
        assert_eq!(attempts, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn an_attempt_that_never_answers_times_out() {
        let result: Result<(), DbError> =
            retry_passing_failures(CONNECT_TIMEOUT, std::future::pending).await;

        assert!(
            matches!(result, Err(DbError::ConnectTimeout(timeout)) if timeout == CONNECT_TIMEOUT)
        );
    }
}
