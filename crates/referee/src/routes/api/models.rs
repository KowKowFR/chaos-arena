//! `GET /api/models`: the model catalogue, everything the New match screen
//! needs to build a configuration.
//!
//! The answer is [`DiscoveredModels::catalogue`](crate::models::DiscoveredModels::catalogue),
//! the same value `POST /api/tournaments` checks the players against, so the
//! screen never offers a model the referee would refuse: the known models,
//! then the Claude models the agents discovered. It needs nothing but the
//! referee itself: no error of its own.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use common::read_api::{ErrorBody, ModelCatalogue};

use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/models", get(catalogue))
}

/// The model catalogue.
///
/// The models in the order the New match screen lists them (the known
/// models, then the Claude models the agents discovered), the three
/// connections with whether each is set up, the configuration the screen
/// starts from, and the per-round estimates (`null` until the referee has
/// something to estimate them from).
#[utoipa::path(
    get,
    path = "/api/models",
    operation_id = "get_models",
    tag = "models",
    responses(
        (status = 200, description = "The catalogue.", body = ModelCatalogue),
        (status = 500, description = "`internal`: the referee failed.", body = ErrorBody),
    ),
)]
pub(super) async fn catalogue(State(state): State<AppState>) -> Json<ModelCatalogue> {
    Json(state.models.catalogue())
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};

    use crate::models;
    use crate::test_support::{request, state};

    #[tokio::test]
    async fn the_catalogue_of_the_referee_is_served() {
        let (status, body) = request(crate::app(state()), Method::GET, "/api/models").await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, serde_json::to_value(models::catalogue(&[])).unwrap());
        assert_eq!(body["models"][0]["id"], "claude-opus-5-5");
        assert_eq!(body["default_config"]["red"]["model"], "claude-sonnet-5-5");
        assert_eq!(
            body["connections"],
            serde_json::json!([
                { "connection": "api_credits", "available": true },
                { "connection": "claude_code_session", "available": false },
                { "connection": "local_ollama", "available": false }
            ])
        );
    }

    #[tokio::test]
    async fn the_models_the_agents_discovered_are_served() {
        let state = state();
        state.models.replace(vec![common::agent_api::OfferedModel {
            id: "claude-opus-6-0".to_owned(),
            display_name: "Claude Opus 6".to_owned(),
            created_at: None,
        }]);

        let (status, body) = request(crate::app(state.clone()), Method::GET, "/api/models").await;

        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            serde_json::to_value(state.models.catalogue()).unwrap()
        );
        assert_eq!(body["models"][5]["id"], "claude-opus-6-0");
        assert_eq!(body["models"][5]["name"], "Claude Opus 6");
        assert_eq!(body["models"][5]["speed"], "slow");
    }

    #[tokio::test]
    async fn the_catalogue_is_read_only() {
        let (status, body) = request(crate::app(state()), Method::POST, "/api/models").await;

        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(body["error"]["code"], "method_not_allowed");
    }
}
