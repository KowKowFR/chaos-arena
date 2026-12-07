//! Runs rounds, applies faults, executes agent tools, scores and streams events.

use anyhow::Context;
use referee::{server, telemetry, AppState, Config};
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

    let app = referee::app(AppState::new(config));

    tracing::info!(%addr, "listening");
    server::serve(listener, app, shutdown)
        .await
        .context("server failed")?;
    tracing::info!("stopped");

    Ok(())
}
