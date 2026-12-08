//! The error of the endpoints of the read API contract.

use std::error::Error as StdError;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use common::read_api::{ErrorBody, ErrorCode};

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
}
