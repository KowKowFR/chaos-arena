//! State shared by every handler.

use std::sync::Arc;

use sqlx::PgPool;

use crate::bus::EventBus;
use crate::config::Config;
use crate::engine::Engine;

/// What handlers can reach through `axum::extract::State<AppState>`.
///
/// It is cloned for every request, so each field must be cheap to clone: wrap
/// shared values in an `Arc` and keep external systems behind
/// `Arc<dyn Trait>` so that tests can pass fakes.
///
/// To add shared state (cluster client, event bus): add a field here, set it
/// in [`AppState::new`] and in `test_support::state`.
#[derive(Clone)]
pub struct AppState {
    /// The configuration the service started with.
    pub config: Arc<Config>,
    /// The connection pool of the referee's database. Pass it to the queries
    /// of [`crate::db`] as `&state.db`. Clones share the same connections.
    pub db: PgPool,
    /// The event bus: where everything a round produces is published
    /// (`state.events.publish(..)`, `state.events.text(..)`), and what the
    /// live stream is served from. Clones are the same bus.
    pub events: EventBus,
    /// The round engine: the owner of the running tournament, which the
    /// agents' requests and the creation of a tournament go to. Clones are
    /// the same engine.
    pub engine: Engine,
}

impl AppState {
    /// Builds the state from the validated configuration, the connection
    /// pool opened from it (see [`crate::db::connect`]), the event bus
    /// started on that pool (see [`crate::bus`]) and the engine started on
    /// both (see [`crate::engine`]).
    pub fn new(config: Config, db: PgPool, events: EventBus, engine: Engine) -> Self {
        Self {
            config: Arc::new(config),
            db,
            events,
            engine,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;

    #[tokio::test]
    async fn new_keeps_the_configuration() {
        let config = test_support::config();
        let db = crate::db::connect_lazy(&config.database_url).unwrap();

        let events = EventBus::in_memory().0;
        let engine = test_support::idle_engine(events.clone());
        let state = AppState::new(config.clone(), db, events, engine);

        assert_eq!(*state.config, config);
    }

    #[tokio::test]
    async fn clones_share_the_configuration() {
        let state = test_support::state();

        let clone = state.clone();

        assert!(Arc::ptr_eq(&state.config, &clone.config));
    }

    #[tokio::test]
    async fn clones_share_the_connection_pool() {
        let state = test_support::state();

        let clone = state.clone();
        clone.db.close().await;

        assert!(state.db.is_closed());
    }

    #[tokio::test]
    async fn clones_share_the_event_bus() {
        use crate::bus::testing::{at, phase, round_id};

        let (events, store) = EventBus::in_memory();
        let state = test_support::state_with(events);
        let mut subscriber = state.events.subscribe();

        let clone = state.clone();
        let event = clone
            .events
            .publish(
                round_id(1),
                at("2026-12-07T14:45:08Z"),
                phase(common::Phase::Attack),
            )
            .await
            .unwrap();

        assert_eq!(*subscriber.try_recv().unwrap(), event);
        assert_eq!(store.events(), [event]);
    }
}
