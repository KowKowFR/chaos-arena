//! Target app: tasks REST API backed by PostgreSQL.

use std::future::pending;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use observability::logging;
use sqlx::postgres::PgPoolOptions;
use tasks::notifier::{HttpNotifier, QueuedNotifier};
use tasks::{app, Config, ConfigError, MIGRATOR, SERVICE};
use tokio::net::TcpListener;

/// How long a request waits for a database connection before it fails with
/// `500`, so a database outage shows up as errors rather than hanging requests.
const DB_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(3);

fn main() -> ExitCode {
    let config = Config::from_env();
    // An invalid configuration must still be reported in the log format that
    // was asked for; the default (JSON) applies when that part is invalid too.
    let log = match &config {
        Ok(config) => config.log,
        Err(_) => Config::log_from_lookup(|name| std::env::var(name).ok()).unwrap_or_default(),
    };
    if let Err(error) = logging::init(SERVICE, &log) {
        eprintln!("{SERVICE}: {error}");
        return ExitCode::FAILURE;
    }

    match run(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %format!("{error:#}"), "tasks failed");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main]
async fn run(config: Result<Config, ConfigError>) -> anyhow::Result<()> {
    let config = config.context("invalid configuration")?;
    // Never the connection string itself: it holds the password.
    let database = config.database_location();

    let pool = PgPoolOptions::new()
        .acquire_timeout(DB_ACQUIRE_TIMEOUT)
        .connect(&config.database_url)
        .await
        .with_context(|| format!("cannot connect to PostgreSQL at {database}"))?;
    MIGRATOR
        .run(&pool)
        .await
        .context("cannot apply the database migrations")?;

    let notifier = HttpNotifier::new(&config.notifier_url, config.notifier_timeout)
        .context("cannot build the notifier client")?;

    let listener = TcpListener::bind(config.listen_addr)
        .await
        .with_context(|| format!("cannot listen on {}", config.listen_addr))?;
    tracing::info!(
        listen_addr = %config.listen_addr,
        database = %database,
        notifier_url = %config.notifier_url,
        notifier_timeout_ms = config.notifier_timeout.as_millis(),
        readiness_timeout_ms = config.readiness_timeout.as_millis(),
        "tasks listening"
    );

    let notifier: Arc<dyn tasks::notifier::Notifier> = if config.notify_queue {
        tracing::info!("notification queue on");
        Arc::new(QueuedNotifier::start(
            Arc::new(notifier),
            tasks::notifier::QUEUE_RETRY_DELAY,
        ))
    } else {
        Arc::new(notifier)
    };
    let app = app(pool.clone(), notifier, config.readiness_timeout);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")?;

    pool.close().await;
    tracing::info!("tasks stopped");
    Ok(())
}

/// Resolves on ctrl-c or SIGTERM, whichever comes first.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "cannot listen for ctrl-c");
            pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{signal, SignalKind};

        match signal(SignalKind::terminate()) {
            Ok(mut sigterm) => {
                sigterm.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "cannot listen for SIGTERM");
                pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}
