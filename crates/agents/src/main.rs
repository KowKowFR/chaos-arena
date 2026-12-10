//! The agents process: plays one side, Red or Blue, through the referee.
//!
//! `AGENT_SIDE` chooses the side. The `process` module of the library holds
//! the configuration (`agents::process::config`) and says what the process
//! does in each situation; this file only wires it together.

use std::future::Future;
use std::process::ExitCode;

use agents::llm::Models;
use agents::model_discovery;
use agents::process::config::log_config;
use agents::process::{
    supervise, AgentConfig, Config, ConfigError, SideAgent, SERVICE, USAGE_FLUSH_TIMEOUT,
};
use agents::referee_client::HttpReferee;
use agents::usage::{PriceTable, ReporterOptions, UsageReporter};
use anyhow::Context;
use observability::logging;
use tracing::Instrument;

fn main() -> ExitCode {
    let config = Config::from_env();
    // An invalid configuration must still be reported in the log format that
    // was asked for; the default (JSON) applies when that part is invalid too.
    let log = match &config {
        Ok(config) => config.log,
        Err(_) => log_config(|name| std::env::var(name).ok()).unwrap_or_default(),
    };
    if let Err(error) = logging::init(SERVICE, &log) {
        eprintln!("{SERVICE}: {error}");
        return ExitCode::FAILURE;
    }

    match run(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %format!("{error:#}"), "agents failed");
            ExitCode::FAILURE
        }
    }
}

/// One thread is enough: an agent waits on the referee and on its model,
/// and the usage reporter runs beside it.
#[tokio::main(flavor = "current_thread")]
async fn run(config: Result<Config, ConfigError>) -> anyhow::Result<()> {
    let config = config.context("invalid configuration")?;
    // Every line written from here on carries the side.
    let span = tracing::info_span!("agent", side = %config.side());
    play(config).instrument(span).await
}

async fn play(config: Config) -> anyhow::Result<()> {
    // First, so that a signal that comes while the process starts is not
    // lost.
    let shutdown = shutdown_signal().context("cannot listen for the stop signals")?;
    let prices = PriceTable::from_env().context("LLM_PRICES is invalid")?;
    let referee = HttpReferee::new(config.referee_url.as_str(), config.key.expose())
        .context("cannot build the referee client")?;
    let usage = UsageReporter::start(referee.clone(), prices, ReporterOptions::default())
        .context("cannot start the usage reporter")?;
    let discovery = start_model_discovery(&config, &referee)?;
    log_start(&config);

    let supervised = supervise(
        || -> anyhow::Result<_> {
            // The model of each round is the one the referee names; the
            // configured one plays when it names none.
            let models = Models::select(config.player.clone(), config.llm.clone());
            SideAgent::new(&config.agent, referee.clone(), models, usage.clone())
                .context("cannot build the agent")
        },
        shutdown,
    )
    .await;

    if let Some(discovery) = discovery {
        discovery.abort();
    }
    let summary = usage.shutdown(USAGE_FLUSH_TIMEOUT).await;
    supervised?;
    tracing::info!(
        recorded = summary.stats.recorded,
        delivered = summary.stats.delivered,
        rejected = summary.stats.rejected,
        dropped = summary.stats.dropped,
        undelivered = summary.undelivered.len(),
        "agents stopped"
    );
    Ok(())
}

/// Starts listing the Claude models for the referee's catalogue
/// (`agents::model_discovery`), when the process has a key of the Claude
/// API. A key the client cannot use is left to the rounds, which report it;
/// only an invalid interval stops the start.
fn start_model_discovery(
    config: &Config,
    referee: &HttpReferee,
) -> anyhow::Result<Option<tokio::task::JoinHandle<()>>> {
    let every = model_discovery::refresh_interval(|name| std::env::var(name).ok())
        .context("invalid model refresh interval")?;
    match config.llm.claude_client() {
        None => {
            tracing::info!("no key of the Claude API: the Claude models are not listed");
            Ok(None)
        }
        Some(Err(error)) => {
            tracing::warn!(%error, "the Claude models cannot be listed");
            Ok(None)
        }
        Some(Ok(client)) => Ok(Some(tokio::spawn(model_discovery::run(
            client,
            referee.clone(),
            every,
        )))),
    }
}

/// The settings of the process that are safe to show, once, so that a run
/// can be traced back to the prompt it played with. `model` is the
/// configured one, played only in rounds whose player the referee does not
/// name; each round logs the model it is played with.
fn log_start(config: &Config) {
    let referee_url = config.referee_url.as_str();
    let model = config.player.model.as_str();
    let connection = config.player.connection.as_str();
    match &config.agent {
        AgentConfig::Red(red) => tracing::info!(
            referee_url,
            model,
            connection,
            prompt = %red.prompt,
            "agents started"
        ),
        AgentConfig::Blue(blue) => {
            let input = &blue.prompt_input;
            tracing::info!(
                referee_url,
                model,
                connection,
                prompt = %blue.prompt,
                round_time_limit_ms = u64::try_from(input.round_time_limit.as_millis()).unwrap_or(u64::MAX),
                error_rate_threshold = input.error_rate_threshold,
                latency_p95_threshold_ms = input.latency_p95_threshold.as_secs_f64() * 1_000.0,
                service_latency_series = %input.service_latency_series,
                scoring_table = %input.scoring_table,
                "agents started"
            );
        }
    }
}

/// Completes on SIGTERM or SIGINT. The handlers are installed before the
/// future is returned, so a failure stops the start.
#[cfg(unix)]
fn shutdown_signal() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{signal, SignalKind};

    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        let received = tokio::select! {
            _ = terminate.recv() => "SIGTERM",
            _ = interrupt.recv() => "SIGINT",
        };
        tracing::info!(signal = received, "stop signal received");
    })
}

/// Completes on ctrl-c.
#[cfg(not(unix))]
fn shutdown_signal() -> std::io::Result<impl Future<Output = ()>> {
    Ok(async {
        match tokio::signal::ctrl_c().await {
            Ok(()) => tracing::info!(signal = "ctrl-c", "stop signal received"),
            Err(error) => {
                // Without a handler there is nothing to wait for: keep playing.
                tracing::error!(%error, "cannot listen for ctrl-c");
                std::future::pending::<()>().await;
            }
        }
    })
}
