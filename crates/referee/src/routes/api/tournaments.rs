//! `POST /api/tournaments`: creates a tournament and starts it at once.
//!
//! The body is a `TournamentConfig`, checked in the order of the read API
//! contract: it must be one (`invalid_request`), follow the rules of
//! [`TournamentConfig::problems`] then those of the model catalogue
//! (`invalid_config`, every broken rule in the message), and the referee
//! must be free (`tournament_running`, `series_full`). The answer is the
//! `Tournament`, `201`, with every default and the seed filled in.

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use common::read_api::{ErrorBody, ErrorCode, Tournament, TournamentConfig};

use super::error::ReadApiError;
use crate::engine::{self, CreateError};
use crate::models;
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/tournaments", post(create))
}

/// Creates a tournament and starts it at once.
///
/// The answer is the tournament with every default and the seed of a random
/// Red filled in. Its first round opens as soon as the load generator of
/// `arena` runs. One tournament runs at a time.
#[utoipa::path(
    post,
    path = "/api/tournaments",
    operation_id = "create_tournament",
    tag = "tournaments",
    request_body(
        content = TournamentConfig,
        description = "Only `red` and `blue` are required; every rule has the default of the \
                       design.",
    ),
    responses(
        (status = 201, description = "The tournament, running.", body = Tournament),
        (
            status = 400,
            description = "`invalid_request`: the body is not JSON, or not a configuration (a \
                           missing player, an unknown fault kind, a baseline on the wrong side).",
            body = ErrorBody,
        ),
        (
            status = 409,
            description = "`tournament_running`: another tournament is running. `series_full`: \
                           the series already holds 8 tournaments.",
            body = ErrorBody,
        ),
        (
            status = 422,
            description = "`invalid_config`: the configuration breaks rules; the message lists \
                           every one, separated by `; `.",
            body = ErrorBody,
        ),
        (status = 500, description = "`internal`: the referee failed.", body = ErrorBody),
    ),
)]
pub(super) async fn create(
    State(state): State<AppState>,
    body: Result<Bytes, BytesRejection>,
) -> Result<(StatusCode, Json<Tournament>), ReadApiError> {
    let body =
        body.map_err(|_| ReadApiError::new(ErrorCode::InvalidRequest, "the body cannot be read"))?;
    let config: TournamentConfig = serde_json::from_slice(&body).map_err(|error| {
        ReadApiError::new(
            ErrorCode::InvalidRequest,
            format!("the body is not a tournament configuration: {error}"),
        )
    })?;

    let mut problems = config.problems();
    if problems.is_empty() {
        problems = models::catalogue().problems(&config);
    }
    if !problems.is_empty() {
        return Err(ReadApiError::new(
            ErrorCode::InvalidConfig,
            engine::problems(&problems),
        ));
    }

    match state.engine.create_tournament(config).await {
        Ok(tournament) => Ok((StatusCode::CREATED, Json(tournament))),
        Err(error) => Err(match error {
            CreateError::TournamentRunning(_) => {
                ReadApiError::new(ErrorCode::TournamentRunning, error.to_string())
            }
            CreateError::SeriesFull { .. } => {
                ReadApiError::new(ErrorCode::SeriesFull, error.to_string())
            }
            CreateError::InvalidConfig(_) => {
                ReadApiError::new(ErrorCode::InvalidConfig, error.to_string())
            }
            CreateError::Internal(cause) => ReadApiError::internal(cause),
        }),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};
    use serde_json::json;

    use crate::bus::EventBus;
    use crate::test_support::{send, state_with};

    async fn post(body: &str) -> (StatusCode, serde_json::Value, crate::AppState) {
        let state = state_with(EventBus::in_memory().0);
        let app = crate::app(state.clone());
        let (status, answer) = send(
            app,
            Method::POST,
            "/api/tournaments",
            &[("content-type", "application/json")],
            body,
        )
        .await;
        (status, answer, state)
    }

    #[tokio::test]
    async fn a_tournament_is_created_with_every_default_and_starts_at_once() {
        let (status, body, state) =
            post(r#"{ "red": { "kind": "random" }, "blue": { "kind": "runbook" }, "rounds": 3 }"#)
                .await;

        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["status"], "running");
        assert_eq!(body["ended_at"], json!(null));
        assert_eq!(body["config"]["rounds"], 3);
        assert_eq!(body["config"]["max_round_duration_ms"], 600_000);
        assert_eq!(
            body["config"]["blue_budget"],
            json!({ "tool_calls": 30, "actions": 4 })
        );
        assert_eq!(body["config"]["faults"].as_array().unwrap().len(), 8);
        assert!(body["config"]["red"]["seed"].is_u64(), "{body}");

        // One at a time.
        let app = crate::app(state);
        let (status, body) = crate::test_support::send(
            app,
            Method::POST,
            "/api/tournaments",
            &[],
            r#"{ "red": { "kind": "random" }, "blue": { "kind": "runbook" } }"#,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"]["code"], "tournament_running");
    }

    #[tokio::test]
    async fn a_body_that_is_not_a_configuration_is_an_invalid_request() {
        for body in [
            "",
            "{",
            r#"{ "red": { "kind": "runbook" }, "blue": { "kind": "runbook" } }"#,
        ] {
            let (status, answer, _) = post(body).await;

            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert_eq!(answer["error"]["code"], "invalid_request", "{body}");
        }
    }

    #[tokio::test]
    async fn a_configuration_that_breaks_rules_is_refused_with_every_problem() {
        let (status, body, _) = post(
            r#"{ "red": { "kind": "random" }, "blue": { "kind": "runbook" },
                 "rounds": 40, "faults": [] }"#,
        )
        .await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body,
            json!({ "error": {
                "code": "invalid_config",
                "message": "rounds must be between 1 and 20, got 40; faults must allow at least one kind of fault"
            } })
        );
    }

    #[tokio::test]
    async fn a_model_the_referee_does_not_offer_is_an_invalid_configuration() {
        let (status, body, _) =
            post(r#"{ "red": { "kind": "ai", "model": "gpt-7" }, "blue": { "kind": "runbook" } }"#)
                .await;

        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body["error"]["message"],
            "red.model `gpt-7` is not a model of the catalogue"
        );
    }
}
