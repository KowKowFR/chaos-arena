//! The error type shared by every HTTP handler.
//!
//! Handlers return `Result<T, ApiError>`. Every error leaves the service with
//! the same JSON body, whatever the endpoint:
//!
//! ```json
//! { "error": { "code": "not_found", "message": "resource not found" } }
//! ```
//!
//! `code` is stable and meant for programs; `message` is meant for people.
//!
//! To add an error: add a variant to [`ApiError`], then its status in
//! [`ApiError::status`] and its code in [`ApiError::code`].

use std::error::Error as StdError;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;

/// An error returned by a handler.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// No route or resource matches the request.
    #[error("resource not found")]
    NotFound,
    /// The route exists but does not accept the request method.
    #[error("method not allowed")]
    MethodNotAllowed,
    /// Something failed on the referee's side. The cause is logged and never
    /// sent to the client.
    #[error("internal server error")]
    Internal(#[source] Box<dyn StdError + Send + Sync>),
}

impl ApiError {
    /// Wraps an unexpected failure. The client only sees a generic message.
    pub fn internal(source: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self::Internal(source.into())
    }

    /// HTTP status of the response.
    pub fn status(&self) -> StatusCode {
        match self {
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Stable, machine-readable identifier of the error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::Internal(_) => "internal",
        }
    }
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Debug, Serialize)]
struct ErrorDetail {
    code: &'static str,
    message: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let Self::Internal(source) = &self {
            tracing::error!(error = %source, "request failed with an internal error");
        }

        let body = ErrorBody {
            error: ErrorDetail {
                code: self.code(),
                message: self.to_string(),
            },
        };
        (self.status(), Json(body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::test_support::read_json;

    #[tokio::test]
    async fn not_found_maps_to_404() {
        let (status, body) = read_json(ApiError::NotFound.into_response()).await;

        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            body,
            json!({ "error": { "code": "not_found", "message": "resource not found" } })
        );
    }

    #[tokio::test]
    async fn method_not_allowed_maps_to_405() {
        let (status, body) = read_json(ApiError::MethodNotAllowed.into_response()).await;

        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(
            body,
            json!({
                "error": { "code": "method_not_allowed", "message": "method not allowed" }
            })
        );
    }

    #[tokio::test]
    async fn internal_maps_to_500_and_hides_the_cause() {
        let error = ApiError::internal("connection to 10.0.0.5 refused");

        let (status, body) = read_json(error.into_response()).await;

        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            body,
            json!({ "error": { "code": "internal", "message": "internal server error" } })
        );
    }

    #[test]
    fn internal_keeps_the_cause_as_its_source() {
        let error = ApiError::internal(std::io::Error::other("disk full"));

        let source = error.source().map(ToString::to_string);

        assert_eq!(source.as_deref(), Some("disk full"));
    }

    #[test]
    fn error_responses_are_json() {
        let response = ApiError::NotFound.into_response();

        let content_type = response.headers().get("content-type").unwrap();
        assert_eq!(content_type, "application/json");
    }
}
