//! `POST /agents/models`: the Claude models the agents' API key can use.
//! Both sides, at any time, without an idempotency key: each list replaces
//! the previous one, so sending it again changes nothing. The referee keeps
//! it in memory ([`DiscoveredModels`](crate::models::DiscoveredModels)) and
//! adds the models it does not know to its catalogue.

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::Router;
use common::agent_api::{OfferedModel, OfferedModels};

use super::{body, AgentError, Caller};
use crate::state::AppState;

/// The most models one list may hold.
pub(crate) const MAX_MODELS: usize = 1_000;

/// The longest id or name of a model, in characters.
pub(crate) const MAX_TEXT_CHARS: usize = 200;

/// The prefix of the id of every Claude model.
const CLAUDE_PREFIX: &str = "claude-";

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/models", post(models))
}

/// `204` without a body.
async fn models(
    State(state): State<AppState>,
    Caller(side): Caller,
    payload: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, AgentError> {
    let offered: OfferedModels = body(payload, "a list of models")?;
    if let Some(problem) = invalid(&offered) {
        return Err(AgentError::invalid(problem));
    }
    tracing::info!(%side, models = offered.models.len(), "Claude models received");
    state.models.replace(offered.models);
    Ok(StatusCode::NO_CONTENT)
}

/// Why a list cannot be part of the catalogue, or `None` when it can: too
/// many models, or a model whose id is not a Claude id or whose id or name
/// is blank, too long or holds control characters.
fn invalid(offered: &OfferedModels) -> Option<String> {
    if offered.models.len() > MAX_MODELS {
        return Some(format!(
            "{} models: the referee takes at most {MAX_MODELS}",
            offered.models.len()
        ));
    }
    offered.models.iter().find_map(invalid_model)
}

fn invalid_model(model: &OfferedModel) -> Option<String> {
    let id = &model.id;
    if !id.starts_with(CLAUDE_PREFIX) || id.len() == CLAUDE_PREFIX.len() {
        return Some(format!("`{id}` is not the id of a Claude model"));
    }
    if id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Some(format!(
            "the id `{id}` holds a space or a control character"
        ));
    }
    let name = model.display_name.trim();
    if name.is_empty() {
        return Some(format!("the name of `{id}` is blank"));
    }
    if model.display_name.chars().any(char::is_control) {
        return Some(format!("the name of `{id}` holds a control character"));
    }
    for (field, value) in [("id", id), ("display_name", &model.display_name)] {
        if value.chars().count() > MAX_TEXT_CHARS {
            return Some(format!(
                "the `{field}` of a model is longer than {MAX_TEXT_CHARS} characters"
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use serde_json::{json, Value};

    use super::{invalid, MAX_MODELS, MAX_TEXT_CHARS};
    use crate::test_support::{send, state, BLUE_KEY, RED_KEY};
    use common::agent_api::{paths, OfferedModel, OfferedModels};

    fn offered(id: &str, name: &str) -> OfferedModel {
        OfferedModel {
            id: id.to_owned(),
            display_name: name.to_owned(),
            created_at: None,
        }
    }

    fn list(models: Vec<OfferedModel>) -> OfferedModels {
        OfferedModels { models }
    }

    async fn post(
        state: &crate::state::AppState,
        key: Option<&str>,
        body: &str,
    ) -> (StatusCode, Value) {
        let authorization = key.map(|key| format!("Bearer {key}"));
        let mut headers = vec![("content-type", "application/json")];
        if let Some(authorization) = &authorization {
            headers.push(("authorization", authorization.as_str()));
        }
        send(
            crate::agents_app(state.clone()),
            Method::POST,
            paths::MODELS,
            &headers,
            body,
        )
        .await
    }

    #[tokio::test]
    async fn either_side_replaces_the_list() {
        let state = state();
        let first = json!({ "models": [
            { "id": "claude-opus-6-0", "display_name": "Claude Opus 6", "created_at": "2027-02-01T00:00:00Z" },
            { "id": "claude-sonnet-6-0", "display_name": "Claude Sonnet 6" }
        ]});

        let (status, body) = post(&state, Some(RED_KEY), &first.to_string()).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(state.models.get().len(), 2);
        assert_eq!(
            state.models.get()[0].created_at,
            Some("2027-02-01T00:00:00Z".parse().unwrap())
        );

        let second =
            json!({ "models": [{ "id": "claude-haiku-6-0", "display_name": "Claude Haiku 6" }]});
        let (status, _) = post(&state, Some(BLUE_KEY), &second.to_string()).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(
            state.models.get(),
            [offered("claude-haiku-6-0", "Claude Haiku 6")]
        );
        assert_eq!(
            state
                .models
                .catalogue()
                .models
                .last()
                .map(|model| model.id.as_str()),
            Some("claude-haiku-6-0")
        );
    }

    #[tokio::test]
    async fn a_request_without_a_key_of_a_side_is_unauthorized() {
        let state = state();
        let body = json!({ "models": [] }).to_string();

        for key in [None, Some("not-a-key")] {
            let (status, answer) = post(&state, key, &body).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);
            assert_eq!(answer["error"]["code"], "unauthorized");
        }
    }

    #[tokio::test]
    async fn a_body_that_is_not_a_valid_list_changes_nothing() {
        let state = state();
        state
            .models
            .replace(vec![offered("claude-opus-6-0", "Claude Opus 6")]);

        for body in [
            "not json".to_owned(),
            json!({ "models": [{ "id": "claude-x" }] }).to_string(),
            json!({ "models": [{ "id": "gpt-7", "display_name": "GPT 7" }] }).to_string(),
        ] {
            let (status, answer) = post(&state, Some(RED_KEY), &body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert_eq!(answer["error"]["code"], "invalid_request");
        }
        assert_eq!(
            state.models.get(),
            [offered("claude-opus-6-0", "Claude Opus 6")]
        );
    }

    #[test]
    fn only_lists_of_claude_models_with_readable_names_are_taken() {
        assert_eq!(invalid(&list(Vec::new())), None);
        assert_eq!(
            invalid(&list(vec![offered("claude-opus-6-0", "Claude Opus 6")])),
            None
        );

        let too_long = "x".repeat(MAX_TEXT_CHARS + 1);
        for model in [
            offered("gpt-7", "GPT 7"),
            offered("claude-", "Claude"),
            offered("claude-opus 6", "Claude Opus 6"),
            offered("claude-opus-6-0", "  "),
            offered("claude-opus-6-0", "Claude\nOpus"),
            offered(&format!("claude-{too_long}"), "Claude"),
            offered("claude-opus-6-0", &too_long),
        ] {
            assert!(invalid(&list(vec![model.clone()])).is_some(), "{model:?}");
        }

        let many = vec![offered("claude-opus-6-0", "Claude Opus 6"); MAX_MODELS + 1];
        assert!(invalid(&list(many)).is_some());
    }
}
