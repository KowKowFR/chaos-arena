//! Target app: public entry point that proxies requests to the tasks service.

use anyhow::Context;
use gateway::{app, Config, TasksClient};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let config = Config::from_env().context("invalid configuration")?;
    let tasks = TasksClient::new(config.tasks_url.clone(), config.upstream_timeout)?;

    let listener = TcpListener::bind(config.listen_addr)
        .await
        .with_context(|| format!("failed to listen on {}", config.listen_addr))?;
    tracing::info!(
        listen_addr = %config.listen_addr,
        tasks_url = %config.tasks_url,
        upstream_timeout_ms = config.upstream_timeout.as_millis(),
        readiness_timeout_ms = config.readiness_timeout.as_millis(),
        "gateway listening"
    );

    axum::serve(listener, app(tasks, config.readiness_timeout))
        .with_graceful_shutdown(shutdown_signal()?)
        .await
        .context("server error")?;

    tracing::info!("gateway stopped");
    Ok(())
}

/// Returns a future that completes on SIGTERM or ctrl-c. The handlers are
/// installed before the future is returned, so a failure stops the start-up.
#[cfg(unix)]
fn shutdown_signal() -> anyhow::Result<impl std::future::Future<Output = ()>> {
    use tokio::signal::unix::{signal, SignalKind};

    let mut terminate =
        signal(SignalKind::terminate()).context("failed to install the SIGTERM handler")?;
    let mut interrupt =
        signal(SignalKind::interrupt()).context("failed to install the SIGINT handler")?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => tracing::info!("SIGTERM received, shutting down"),
            _ = interrupt.recv() => tracing::info!("SIGINT received, shutting down"),
        }
    })
}

/// Returns a future that completes on ctrl-c.
#[cfg(not(unix))]
fn shutdown_signal() -> anyhow::Result<impl std::future::Future<Output = ()>> {
    Ok(async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "failed to listen for ctrl-c");
            std::future::pending::<()>().await;
        }
        tracing::info!("ctrl-c received, shutting down");
    })
}
