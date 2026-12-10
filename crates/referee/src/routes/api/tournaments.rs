//! `POST /api/tournaments`: creates a tournament and starts it at once.
//!
//! The body is a `TournamentConfig`, checked in the order of the read API
//! contract: it must be one (`invalid_request`), follow the rules of
//! [`TournamentConfig::problems`] then those of the model catalogue
//! (`invalid_config`, every broken rule in the message), and the referee
//! must be free (`tournament_running`, `series_full`). The answer is the
//! `Tournament`, `201`, with every default and the seed filled in.
//!
//! `POST /api/tournaments/{id}/stop`: the operator stops the running
//! tournament ([`Engine::stop_tournament`](crate::engine::Engine::stop_tournament)).
//! The answer is the `Tournament`, `stopped`, `200`; one that is already
//! stopped is answered as it is. An id that is not a UUID is an
//! `invalid_request`, one that names nothing a `tournament_not_found`, and a
//! tournament that played its last round a `tournament_not_running`.

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use common::read_api::{ErrorBody, ErrorCode, Tournament, TournamentConfig};
use common::TournamentId;

use super::error::ReadApiError;
use crate::engine::{self, CreateError, StopError};
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/tournaments", post(create))
        .route("/tournaments/{id}/stop", post(stop))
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
        problems = state.models.catalogue().problems(&config);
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
            CreateError::TournamentRunning(_) | CreateError::Stopping(_) => {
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

/// Stops the running tournament.
///
/// The round being played, if any, ends at once without a winner (outcome
/// `stopped`) and its fault is removed like after any other round; no other
/// round opens. The tournament is recorded `stopped` with the reason
/// `stopped by the operator`, before the answer. Stopping a tournament that
/// is already stopped changes nothing and answers it as it is, so the
/// request can be sent again safely.
#[utoipa::path(
    post,
    path = "/api/tournaments/{id}/stop",
    operation_id = "stop_tournament",
    tag = "tournaments",
    params(("id" = TournamentId, Path, description = "The tournament.")),
    responses(
        (
            status = 200,
            description = "The tournament, `stopped`: by this request, or before it.",
            body = Tournament,
        ),
        (
            status = 400,
            description = "`invalid_request`: the id is not a UUID.",
            body = ErrorBody,
        ),
        (
            status = 404,
            description = "`tournament_not_found`: no tournament has this id.",
            body = ErrorBody,
        ),
        (
            status = 409,
            description = "`tournament_not_running`: the tournament played its last round: it \
                           is finished, or ends once that round is cleaned up.",
            body = ErrorBody,
        ),
        (status = 500, description = "`internal`: the referee failed; nothing was changed.", body = ErrorBody),
    ),
)]
pub(super) async fn stop(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Tournament>, ReadApiError> {
    let id: TournamentId = id.parse().map_err(|_| {
        ReadApiError::new(
            ErrorCode::InvalidRequest,
            "the tournament id of the path must be a UUID",
        )
    })?;

    match state.engine.stop_tournament(id).await {
        Ok(tournament) => Ok(Json(tournament)),
        Err(error) => Err(match error {
            StopError::NotFound(_) => {
                ReadApiError::new(ErrorCode::TournamentNotFound, error.to_string())
            }
            StopError::Finished(_) | StopError::Ending(_) => {
                ReadApiError::new(ErrorCode::TournamentNotRunning, error.to_string())
            }
            StopError::Internal(cause) => ReadApiError::internal(cause),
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

    async fn stop(state: crate::AppState, id: &str) -> (StatusCode, serde_json::Value) {
        send(
            crate::app(state),
            Method::POST,
            &format!("/api/tournaments/{id}/stop"),
            &[],
            "",
        )
        .await
    }

    #[tokio::test]
    async fn a_running_tournament_is_stopped_and_a_second_stop_answers_the_same() {
        let (status, created, state) =
            post(r#"{ "red": { "kind": "random" }, "blue": { "kind": "runbook" }, "rounds": 3 }"#)
                .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        let id = created["id"].as_str().unwrap();

        let (status, stopped) = stop(state.clone(), id).await;

        assert_eq!(status, StatusCode::OK, "{stopped}");
        assert_eq!(stopped["id"], created["id"]);
        assert_eq!(stopped["config"], created["config"]);
        assert_eq!(stopped["status"], "stopped");
        assert_eq!(stopped["stop_reason"], "stopped by the operator");
        assert!(stopped["ended_at"].is_string(), "{stopped}");
        let (status, again) = stop(state, id).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again, stopped);
    }

    #[tokio::test]
    async fn an_unknown_or_malformed_id_and_a_finished_tournament_are_refused() {
        use std::sync::Arc;

        use common::read_api::{BluePlayer, RedPlayer, Tournament, TournamentConfig};
        use common::TournamentId;
        use sqlx::types::Uuid;

        use crate::engine::{Engine, MemoryGameStore};
        use crate::test_support::{deps, state_with_engine};

        let at = "2026-12-08T09:00:00Z".parse().unwrap();
        let finished = Tournament::new(
            TournamentId(Uuid::from_u128(7)),
            TournamentConfig::new(RedPlayer::Random { seed: Some(1) }, BluePlayer::Runbook),
            at,
            Some(at),
            None,
        );
        let store = MemoryGameStore::new();
        store.put_tournament(finished.clone(), None);
        let events = EventBus::in_memory().0;
        let engine = Engine::idle(crate::engine::Deps {
            store: Arc::new(store),
            ..deps(events.clone())
        });
        let state = state_with_engine(events, engine);

        let cases = [
            (
                finished.id.to_string(),
                StatusCode::CONFLICT,
                "tournament_not_running",
            ),
            (
                Uuid::from_u128(8).to_string(),
                StatusCode::NOT_FOUND,
                "tournament_not_found",
            ),
            ("7".to_owned(), StatusCode::BAD_REQUEST, "invalid_request"),
        ];
        for (id, expected, code) in cases {
            let (status, body) = stop(state.clone(), &id).await;

            assert_eq!(status, expected, "{id}: {body}");
            assert_eq!(body["error"]["code"], code, "{id}");
        }
        let (_, body) = stop(state.clone(), &finished.id.to_string()).await;
        assert_eq!(
            body["error"]["message"],
            "tournament 00000000-0000-0000-0000-000000000007 is finished: every round was played, \
             there is nothing to stop"
        );
        let (status, body) = crate::test_support::request(
            crate::app(state),
            Method::GET,
            &format!("/api/tournaments/{}/stop", finished.id),
        )
        .await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(body["error"]["code"], "method_not_allowed");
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

    #[tokio::test]
    async fn a_model_the_agents_discovered_can_play() {
        let body = r#"{ "red": { "kind": "ai", "model": "claude-opus-6-0" }, "blue": { "kind": "runbook" } }"#;
        let (status, answer, _) = post(body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");

        let state = state_with(EventBus::in_memory().0);
        state.models.replace(vec![common::agent_api::OfferedModel {
            id: "claude-opus-6-0".to_owned(),
            display_name: "Claude Opus 6".to_owned(),
            created_at: None,
        }]);
        let (status, answer) = send(
            crate::app(state),
            Method::POST,
            "/api/tournaments",
            &[("content-type", "application/json")],
            body,
        )
        .await;

        assert_eq!(status, StatusCode::CREATED, "{answer}");
        assert_eq!(answer["config"]["red"]["model"], "claude-opus-6-0");
    }
}
