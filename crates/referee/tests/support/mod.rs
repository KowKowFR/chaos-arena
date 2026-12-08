//! A PostgreSQL schema that belongs to one test.
//!
//! The tests that need PostgreSQL read `DATABASE_URL` (see `.env.example`;
//! `just db-up` starts a local server). Each of them works in a schema of its
//! own, bookkeeping table of the migrations included, so they run in parallel
//! on one database, never see each other and leave the `public` schema and
//! the schemas of the other crates' tests alone.
//!
//! Without `DATABASE_URL` the tests are skipped with a message on stderr,
//! except in CI (`CI` set), where a missing variable is a failure: the suite
//! can never be skipped there. An unreachable database always fails the tests.

// Each test binary uses its own part of this module.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use referee::bus::EventBus;
use referee::cluster::FakeCluster;
use referee::config::DatabaseUrl;
use referee::db;
use referee::engine::{
    Clock, Deps, Engine, FakeSlo, GameStore, LogOnlySync, MemoryGameStore, NoScoring, Settings,
    SloThresholds,
};
use referee::faults::Catalogue;
use referee::tools::prometheus::FakePrometheus;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use url::Url;

/// The parts of an engine on `store` and fakes, publishing on `events`.
pub fn engine_deps(store: Arc<dyn GameStore>, events: EventBus) -> Deps {
    Deps {
        store,
        cluster: Arc::new(FakeCluster::healthy()),
        prometheus: Arc::new(FakePrometheus::new()),
        slo: Arc::new(FakeSlo::green()),
        sync: Arc::new(LogOnlySync),
        scoring: Arc::new(NoScoring),
        events,
        clock: Clock::system(),
        settings: Settings::default(),
        thresholds: SloThresholds::default(),
        catalogue: Catalogue::standard(),
    }
}

/// An engine with no tournament, on an empty in-memory record and fakes,
/// publishing on `events`: for the tests that serve the application but do
/// not play.
pub async fn idle_engine(events: EventBus) -> Engine {
    Engine::start(engine_deps(Arc::new(MemoryGameStore::new()), events))
        .await
        .expect("an engine on an empty record starts")
}

/// An empty schema, and the connection string that makes it the schema of
/// every unqualified name.
pub struct TestDb {
    /// The server given by `DATABASE_URL`, without the schema of the test.
    server_url: String,
    /// What the referee is given as `DATABASE_URL`.
    url: String,
    schema: String,
}

impl TestDb {
    /// Creates the schema of the test. Returns `None` when the test must be
    /// skipped.
    pub async fn create() -> Option<Self> {
        let server_url = database_url()?;
        let schema = unique_schema_name();

        let mut url = Url::parse(&server_url).expect("DATABASE_URL must be a valid URL");
        url.query_pairs_mut()
            .append_pair("options", &format!("-c search_path={schema}"));

        let mut connection = connect(&server_url).await;
        sqlx::query(AssertSqlSafe(format!(r#"CREATE SCHEMA "{schema}""#)))
            .execute(&mut connection)
            .await
            .expect("cannot create the test schema");
        connection.close().await.unwrap();

        Some(Self {
            server_url,
            url: url.into(),
            schema,
        })
    }

    /// Creates the schema of the test and applies the migrations in it, the
    /// way the referee does at startup. Returns `None` when the test must be
    /// skipped.
    pub async fn migrated() -> Option<(Self, PgPool)> {
        let test_db = Self::create().await?;
        let pool = test_db.pool().await;
        db::migrate(&pool)
            .await
            .expect("cannot apply the migrations");
        Some((test_db, pool))
    }

    /// The connection string of the schema: what the referee gets as
    /// `DATABASE_URL`.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Opens a pool on the schema with the referee's own `db::connect`.
    pub async fn pool(&self) -> PgPool {
        let url: DatabaseUrl = self.url.parse().unwrap();
        db::connect(&url)
            .await
            .expect("cannot connect to the PostgreSQL given by DATABASE_URL")
    }

    /// Drops the schema of the test.
    pub async fn drop(self) {
        let schema = &self.schema;
        let mut connection = connect(&self.server_url).await;
        sqlx::query(AssertSqlSafe(format!(r#"DROP SCHEMA "{schema}" CASCADE"#)))
            .execute(&mut connection)
            .await
            .expect("cannot drop the test schema");
        connection.close().await.unwrap();
    }
}

async fn connect(url: &str) -> PgConnection {
    PgConnection::connect(url)
        .await
        .expect("cannot connect to the PostgreSQL given by DATABASE_URL")
}

/// Returns `DATABASE_URL`, or `None` when the tests must be skipped.
///
/// # Panics
///
/// Panics in CI when the variable is missing: skipping is only for developer
/// machines without a database.
fn database_url() -> Option<String> {
    let url = std::env::var("DATABASE_URL")
        .ok()
        .filter(|url| !url.trim().is_empty());
    if url.is_some() {
        return url;
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "DATABASE_URL is not set: the PostgreSQL integration tests must run in CI"
    );
    // Written straight to stderr so the test harness does not capture it.
    let _ = writeln!(
        std::io::stderr(),
        "SKIPPED: DATABASE_URL is not set, this test did NOT run against PostgreSQL"
    );
    None
}

fn unique_schema_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("referee_test_{}_{nanos}", std::process::id())
}
