//! Runs rounds, applies faults, executes agent tools, scores and streams events.

use std::sync::Arc;

use anyhow::Context;
use referee::argocd::{ArgoCdSync, KubeApplications};
use referee::bus::{EventBus, PgEventStore, Settings};
use referee::cluster::{Cluster, KubeCluster, UnavailableCluster, ARENA_NAMESPACE};
use referee::config::ArenaSyncConfig;
use referee::db::engine_lock::{self, EngineLock};
use referee::engine::{
    self, slo, ArenaSync, Clock, Deps, Engine, LogOnlySync, PgGameStore, PrometheusSlo,
};
use referee::faults::Catalogue;
use referee::scoring::ScoringRules;
use referee::tools::prometheus::HttpPrometheus;
use referee::{db, server, telemetry, AppState, Config};
use tokio::net::TcpListener;
use tokio::sync::watch;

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
    let agents_listener = TcpListener::bind(config.agents_listen_addr)
        .await
        .with_context(|| format!("failed to listen on {}", config.agents_listen_addr))?;
    let agents_addr = agents_listener
        .local_addr()
        .context("failed to read the listening address of the agent API")?;

    // The addresses are taken first: they are checked at once, while the
    // database may take a while to answer.
    let pool = db::connect(&config.database_url)
        .await
        .context("cannot connect to PostgreSQL")?;
    db::migrate(&pool)
        .await
        .context("cannot apply the database migrations")?;
    tracing::info!("database migrations applied");

    // One engine per database: while the pod being replaced still plays, this
    // one waits for its lock before it resumes the game.
    let mut shutdown = Box::pin(shutdown);
    let engine_lock = tokio::select! {
        lock = EngineLock::acquire(&pool, engine_lock::RETRY_DELAY) => {
            lock.context("cannot take the lock of the engine")?
        }
        () = &mut shutdown => {
            pool.close().await;
            tracing::info!("stopped before the engine started");
            return Ok(());
        }
    };
    tracing::info!("engine lock taken");

    let events = EventBus::start(
        Arc::new(PgEventStore::new(pool.clone())),
        Settings {
            text_window: config.text_batch_window,
            ..Settings::default()
        },
    );
    let cluster: Arc<dyn Cluster> = match KubeCluster::connect(ARENA_NAMESPACE).await {
        Ok(cluster) => Arc::new(cluster),
        Err(error) => {
            tracing::warn!(%error, "no Kubernetes configuration: every operation on the cluster will fail");
            Arc::new(UnavailableCluster::new(error.to_string()))
        }
    };
    // The sync of `arena` after each round: a sync operation on its Argo CD
    // application, through the API server like the cluster above.
    let sync: Arc<dyn ArenaSync> = match &config.arena_sync {
        ArenaSyncConfig::ArgoCd {
            namespace,
            application,
        } => match KubeApplications::connect(namespace, application).await {
            Ok(applications) => Arc::new(ArgoCdSync::new(Arc::new(applications))),
            // No round can be played without a cluster: nothing to sync.
            Err(error) => {
                tracing::warn!(%error, "no Kubernetes configuration: `arena` is not synced after a round");
                Arc::new(LogOnlySync)
            }
        },
        ArenaSyncConfig::Off => {
            tracing::warn!("ARENA_SYNC=off: `arena` is not synced after a round");
            Arc::new(LogOnlySync)
        }
    };
    if config.agent_keys.is_none() {
        tracing::warn!(
            "RED_AGENT_KEY and BLUE_AGENT_KEY are not set: the agent API refuses every request"
        );
    }
    let engine = Engine::start(Deps {
        store: Arc::new(PgGameStore::new(pool.clone())),
        cluster,
        // Blue's `promql`, with the default evaluation timeout of a query.
        prometheus: Arc::new(
            HttpPrometheus::new(&config.prometheus_url)
                .context("cannot build the client of Prometheus")?,
        ),
        // A client of its own, with a short evaluation timeout: a reading
        // never waits behind a heavy query of Blue's `promql`.
        slo: Arc::new(PrometheusSlo::new(Arc::new(
            HttpPrometheus::new(&config.prometheus_url)
                .context("cannot build the client of Prometheus")?
                .with_timeout(slo::QUERY_TIMEOUT),
        ))),
        sync,
        // The provisional table of `docs/scoring.md`, with the thresholds of
        // green the configuration gives: one rule of green for the state
        // machine and the score. Recorded with every new tournament.
        scoring: Arc::new(ScoringRules::with_thresholds(config.slo_thresholds)),
        events: events.clone(),
        clock: Clock::system(),
        settings: engine::Settings::default(),
        thresholds: config.slo_thresholds,
        catalogue: Catalogue::standard(),
    })
    .await
    .context("cannot restore the state of the game")?;

    let state = AppState::new(config, pool.clone(), events.clone(), engine.clone());
    let app = referee::app(state.clone());
    let agents_app = referee::agents_app(state);

    // One signal stops both listeners: the open live streams and the held
    // requests of the agents are ended first, so that neither keeps a
    // listener waiting.
    let (stopping, stop) = watch::channel(false);
    tokio::spawn({
        let events = events.clone();
        let engine = engine.clone();
        async move {
            server::closing_streams(shutdown, events).await;
            engine.release_waits();
            stopping.send_replace(true);
        }
    });
    let stopped = |mut stop: watch::Receiver<bool>| async move {
        // An error means the sender is gone, which only happens once it sent.
        let _ = stop.wait_for(|stopping| *stopping).await;
    };

    tracing::info!(%addr, "listening");
    tracing::info!(addr = %agents_addr, "agent API listening");
    tokio::try_join!(
        server::serve(listener, app, stopped(stop.clone())),
        server::serve(agents_listener, agents_app, stopped(stop)),
    )
    .context("server failed")?;
    // Every request is answered: the engine stops where the game stands, to
    // be resumed by the next start, and what the agents said last is stored
    // before the database is let go.
    engine.shutdown().await;
    events.shutdown().await;
    // Only once everything is stored may the next referee resume the game.
    if let Err(error) = engine_lock.release().await {
        tracing::warn!(%error, "cannot release the lock of the engine cleanly");
    }
    pool.close().await;
    tracing::info!("stopped");

    Ok(())
}
