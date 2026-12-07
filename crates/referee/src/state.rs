//! State shared by every handler.

use std::sync::Arc;

use crate::config::Config;

/// What handlers can reach through `axum::extract::State<AppState>`.
///
/// It is cloned for every request, so each field must be cheap to clone: wrap
/// shared values in an `Arc` and keep external systems behind
/// `Arc<dyn Trait>` so that tests can pass fakes.
///
/// To add shared state (database pool, cluster client, event bus): add a
/// field here, set it in [`AppState::new`] and in
/// `test_support::state`.
#[derive(Clone)]
pub struct AppState {
    /// The configuration the service started with.
    pub config: Arc<Config>,
}

impl AppState {
    /// Builds the state from the validated configuration.
    pub fn new(config: Config) -> Self {
        Self {
            config: Arc::new(config),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;

    #[test]
    fn new_keeps_the_configuration() {
        let config = test_support::config();

        let state = AppState::new(config.clone());

        assert_eq!(*state.config, config);
    }

    #[test]
    fn clones_share_the_configuration() {
        let state = test_support::state();

        let clone = state.clone();

        assert!(Arc::ptr_eq(&state.config, &clone.config));
    }
}
