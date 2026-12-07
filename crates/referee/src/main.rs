//! Runs rounds, applies faults, executes agent tools, scores and streams events.

use anyhow::Context;
use referee::{db, server, telemetry, AppState, Config};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Config::from_env().context("invalid configuration")?;
    telemetry::init(&config.log)?;

    let shutdown = server::shutdown_signal().context("failed to install the signal handlers")?;
    let listener = TcpListener::bind(config.listen_addr)
        .await
        .with_context(|| format!("failed to listen on {}", config.listen_addr))?;
    let addr = listener
        .local_addr()
        .context("failed to read the listening address")?;

    // The address is taken first: it is checked at once, while the database
    // may take a while to answer.
    let pool = db::connect(&config.database_url)
        .await
        .context("cannot connect to PostgreSQL")?;
    db::migrate(&pool)
        .await
        .context("cannot apply the database migrations")?;
    tracing::info!("database migrations applied");

    let app = referee::app(AppState::new(config, pool.clone()));

    tracing::info!(%addr, "listening");
    server::serve(listener, app, shutdown)
        .await
        .context("server failed")?;
    pool.close().await;
    tracing::info!("stopped");

    Ok(())
}
