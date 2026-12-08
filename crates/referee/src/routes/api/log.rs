//! `GET /api/rounds/{id}/log`: one round, step by step.
//!
//! An id that is not a UUID is an `invalid_request`, an id that names
//! nothing a `round_not_found`. The log itself is
//! [`read_api::log`](crate::read_api::log).

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use common::read_api::{ErrorBody, ErrorCode, RoundLog};
use common::RoundId;

use super::error::ReadApiError;
use crate::read_api::log;
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/rounds/{id}/log", get(round_log))
}

/// One round, step by step: the Replay screen.
///
/// Red's attack, every tool call of both sides with its verdict and its
/// result, and the end of the round, each with the reasoning that led to it
/// and the score right after it. Served while the round is played too, but
/// then with Blue's steps only, no analysis and no answer sheet.
#[utoipa::path(
    get,
    path = "/api/rounds/{id}/log",
    operation_id = "get_round_log",
    tag = "rounds",
    params(("id" = RoundId, Path, description = "The round.")),
    responses(
        (status = 200, description = "The log of the round.", body = RoundLog),
        (
            status = 400,
            description = "`invalid_request`: the id is not a UUID.",
            body = ErrorBody,
        ),
        (
            status = 404,
            description = "`round_not_found`: no round has this id.",
            body = ErrorBody,
        ),
        (status = 500, description = "`internal`: the referee failed.", body = ErrorBody),
    ),
)]
pub(super) async fn round_log(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<RoundLog>, ReadApiError> {
    let id: RoundId = id.parse().map_err(|_| {
        ReadApiError::new(
            ErrorCode::InvalidRequest,
            "the round id of the path must be a UUID",
        )
    })?;

    Ok(Json(log::log(&state.db, id).await?))
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};

    use crate::test_support::{request, state};

    #[tokio::test]
    async fn an_id_that_is_not_a_uuid_is_an_invalid_request() {
        for path in ["/api/rounds/7/log", "/api/rounds/not-a-uuid/log"] {
            let (status, body) = request(crate::app(state()), Method::GET, path).await;

            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(body["error"]["code"], "invalid_request", "{path}");
            assert_eq!(
                body["error"]["message"],
                "the round id of the path must be a UUID"
            );
        }
    }

    #[tokio::test]
    async fn the_log_is_read_only() {
        let (status, body) = request(
            crate::app(state()),
            Method::DELETE,
            "/api/rounds/0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01/log",
        )
        .await;

        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(body["error"]["code"], "method_not_allowed");
    }
}
