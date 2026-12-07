//! Target app: receives task events and simulates notifications.

use std::future::pending;
use std::process::ExitCode;

use anyhow::Context;
use notifier::{app, Config, ConfigError, SERVICE};
use observability::logging;
use tokio::net::TcpListener;

fn main() -> ExitCode {
    let config = Config::from_env();
    // An invalid configuration must still be reported in the log format that
    // was asked for; the default (JSON) applies when that part is invalid too.
    let log = match &config {
        Ok(config) => config.log,
        Err(_) => Config::log_from_env().unwrap_or_default(),
    };
    if let Err(error) = logging::init(SERVICE, &log) {
        eprintln!("{SERVICE}: {error}");
        return ExitCode::FAILURE;
    }

    match run(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %format!("{error:#}"), "notifier failed");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main]
async fn run(config: Result<Config, ConfigError>) -> anyhow::Result<()> {
    let config = config.context("invalid configuration")?;
    let listener = TcpListener::bind(config.listen_addr)
        .await
        .with_context(|| format!("cannot listen on {}", config.listen_addr))?;
    let local_addr = listener
        .local_addr()
        .context("cannot read the listening address")?;
    tracing::info!(
        listen_addr = %local_addr,
        notify_delay_ms = config.notify_delay.as_millis(),
        "notifier listening"
    );

    axum::serve(listener, app(&config))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")?;

    tracing::info!("notifier stopped");
    Ok(())
}

/// Completes on SIGTERM or ctrl-c, whichever comes first.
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
            Ok(mut stream) => {
                stream.recv().await;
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
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
