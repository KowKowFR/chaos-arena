//! `GET /api/tournaments/{id}/results`: the results of a tournament and of
//! the other tournaments of its series.
//!
//! An id that is not a UUID is an `invalid_request`, an id that names
//! nothing a `tournament_not_found`. The results themselves are
//! [`read_api::results`](crate::read_api::results).

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use common::read_api::{ErrorBody, ErrorCode, TournamentResults};
use common::TournamentId;

use super::error::ReadApiError;
use crate::read_api::results;
use crate::state::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/tournaments/{id}/results", get(tournament_results))
}

/// The results of a tournament and of the other tournaments of its series.
///
/// The tabs of the Results screen, the rounds strip of the Live screen and
/// the export of the tournament runner, in one request: the tournament of
/// the URL and the other tournaments of its series, oldest first, each with
/// its statistics and its rounds. Served for a running tournament too; the
/// attack of a round being played is not served, and it counts in no
/// statistic.
#[utoipa::path(
    get,
    path = "/api/tournaments/{id}/results",
    operation_id = "get_tournament_results",
    tag = "tournaments",
    params(("id" = TournamentId, Path, description = "The tournament.")),
    responses(
        (status = 200, description = "The results.", body = TournamentResults),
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
        (status = 500, description = "`internal`: the referee failed.", body = ErrorBody),
    ),
)]
pub(super) async fn tournament_results(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<TournamentResults>, ReadApiError> {
    let id: TournamentId = id.parse().map_err(|_| {
        ReadApiError::new(
            ErrorCode::InvalidRequest,
            "the tournament id of the path must be a UUID",
        )
    })?;

    Ok(Json(results::results(&state.db, id).await?))
}

#[cfg(test)]
mod tests {
    use axum::http::{Method, StatusCode};

    use crate::test_support::{request, state};

    #[tokio::test]
    async fn an_id_that_is_not_a_uuid_is_an_invalid_request() {
        for path in [
            "/api/tournaments/7/results",
            "/api/tournaments/not-a-uuid/results",
        ] {
            let (status, body) = request(crate::app(state()), Method::GET, path).await;

            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(body["error"]["code"], "invalid_request", "{path}");
            assert_eq!(
                body["error"]["message"],
                "the tournament id of the path must be a UUID"
            );
        }
    }

    #[tokio::test]
    async fn the_results_are_read_only() {
        let (status, body) = request(
            crate::app(state()),
            Method::POST,
            "/api/tournaments/0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00/results",
        )
        .await;

        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(body["error"]["code"], "method_not_allowed");
    }
}
