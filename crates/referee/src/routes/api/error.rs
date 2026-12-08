//! The error of the endpoints of the read API contract.

use std::error::Error as StdError;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use common::read_api::{ErrorBody, ErrorCode};

use crate::read_api::ReadError;

/// An error of the read API: a code of `common::read_api` and a message for
/// people. The cause of an `internal` error is logged, never sent.
#[derive(Debug)]
pub(crate) struct ReadApiError {
    code: ErrorCode,
    message: String,
    cause: Option<Box<dyn StdError + Send + Sync>>,
}

impl ReadApiError {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            cause: None,
        }
    }

    /// `internal`, with the cause to log.
    pub(crate) fn internal(cause: Box<dyn StdError + Send + Sync>) -> Self {
        Self {
            code: ErrorCode::Internal,
            message: "internal server error".to_owned(),
            cause: Some(cause),
        }
    }
}

/// An id that names nothing is a `round_not_found` or a
/// `tournament_not_found`; a record that cannot be read is `internal`.
impl From<ReadError> for ReadApiError {
    fn from(error: ReadError) -> Self {
        let code = match &error {
            ReadError::RoundNotFound(_) => ErrorCode::RoundNotFound,
            ReadError::TournamentNotFound(_) => ErrorCode::TournamentNotFound,
            ReadError::Db(_) => return Self::internal(Box::new(error)),
        };
        Self::new(code, error.to_string())
    }
}

impl IntoResponse for ReadApiError {
    fn into_response(self) -> Response {
        if let Some(cause) = &self.cause {
            tracing::error!(error = %cause, "request failed with an internal error");
        }
        let status = self
            .code
            .status()
            .and_then(|status| StatusCode::from_u16(status).ok())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (status, Json(ErrorBody::new(self.code, self.message))).into_response()
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use common::read_api::ErrorCode;
    use serde_json::json;

    use super::ReadApiError;
    use crate::db::DbError;
    use crate::read_api::ReadError;
    use crate::test_support::read_json;

    #[tokio::test]
    async fn each_code_has_its_status_and_internal_hides_its_cause() {
        let conflict = ReadApiError::new(ErrorCode::TournamentRunning, "one at a time");
        let internal = ReadApiError::internal("password authentication failed".into());

        let (status, body) = read_json(conflict.into_response()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            body,
            json!({ "error": { "code": "tournament_running", "message": "one at a time" } })
        );
        let (status, body) = read_json(internal.into_response()).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            body,
            json!({ "error": { "code": "internal", "message": "internal server error" } })
        );
    }

    #[tokio::test]
    async fn the_errors_of_the_read_api_loaders_have_their_codes() {
        let round = common::RoundId(sqlx::types::Uuid::from_u128(7));
        let tournament = common::TournamentId(sqlx::types::Uuid::from_u128(8));

        let cases = [
            (
                ReadError::RoundNotFound(round),
                StatusCode::NOT_FOUND,
                "round_not_found",
            ),
            (
                ReadError::TournamentNotFound(tournament),
                StatusCode::NOT_FOUND,
                "tournament_not_found",
            ),
            (
                ReadError::Db(DbError::Database(sqlx::Error::PoolClosed)),
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
            ),
        ];

        for (error, status, code) in cases {
            let (got, body) = read_json(ReadApiError::from(error).into_response()).await;
            assert_eq!(got, status);
            assert_eq!(body["error"]["code"], code);
        }
        let (_, body) =
            read_json(ReadApiError::from(ReadError::RoundNotFound(round)).into_response()).await;
        assert_eq!(
            body["error"]["message"],
            "no round has the id 00000000-0000-0000-0000-000000000007"
        );
    }
}
