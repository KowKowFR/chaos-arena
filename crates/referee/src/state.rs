//! State shared by every handler.

use std::sync::Arc;

use sqlx::PgPool;

use crate::config::Config;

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
}

impl AppState {
    /// Builds the state from the validated configuration and the connection
    /// pool opened from it (see [`crate::db::connect`]).
    pub fn new(config: Config, db: PgPool) -> Self {
        Self {
            config: Arc::new(config),
            db,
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

        let state = AppState::new(config.clone(), db);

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
}
