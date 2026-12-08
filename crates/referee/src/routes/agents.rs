//! Endpoints called by the Red and Blue agents, served under `/agents` on
//! the agent listener (`AGENTS_LISTEN_ADDR`) only.
//!
//! `docs/agent-api.md` is the contract. Every request carries the key of a
//! side (`Authorization: Bearer <key>`), and every error is the body of
//! `common::agent_api` with one of its codes. A request is checked in the
//! order of the contract: the key (`unauthorized`), that it can be read
//! (`invalid_request`), the side (`wrong_side`), then the engine checks the
//! round, the idempotency key and the phase, and rules on the game.
//!
//! | Endpoint | Module |
//! | --- | --- |
//! | `GET /agents/rounds/current` | `current` |
//! | `GET /agents/rounds/{id}/briefing` | `briefing` |
//! | `POST /agents/rounds/{id}/attack` | `attack` |
//! | `POST /agents/rounds/{id}/diagnosis` | `diagnosis` |
//! | `POST /agents/rounds/{id}/text` | `text` |
//! | `POST /agents/usage` | `usage` |
//!
//! Not here yet: `POST /agents/rounds/{id}/tools` (M3-07 to M3-09, which
//! route a `declare` to [`Engine::declare`](crate::engine::Engine::declare)).
//! It answers `not_found` until then.
//!
//! To add an endpoint: create `routes/agents/<name>.rs` with a
//! `pub(super) fn router() -> Router<AppState>` whose paths are relative to
//! `/agents`, declare the module here and merge its router below. Handlers
//! return `Result<_, AgentError>`.

use std::error::Error as StdError;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{FromRequestParts, Path};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use common::agent_api::{
    ErrorBody, ErrorCode, IdempotencyKey, AUTHORIZATION_SCHEME, IDEMPOTENCY_KEY_HEADER,
};
use common::{RoundId, Side};
use serde::de::DeserializeOwned;

use crate::engine::RequestError;
use crate::state::AppState;

mod attack;
mod briefing;
mod current;
mod diagnosis;
mod text;
mod usage;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .merge(current::router())
        .merge(briefing::router())
        .merge(attack::router())
        .merge(diagnosis::router())
        .merge(text::router())
        .merge(usage::router())
}

/// An error of the agent API: a code of the contract and a message for
/// people. The cause of an `internal` error is logged, never sent.
#[derive(Debug)]
pub(crate) struct AgentError {
    code: ErrorCode,
    message: String,
    cause: Option<Box<dyn StdError + Send + Sync>>,
}

impl AgentError {
    fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            cause: None,
        }
    }

    /// `unauthorized`. The message never says which part of the header was
    /// wrong, nor repeats it.
    fn unauthorized() -> Self {
        Self::new(
            ErrorCode::Unauthorized,
            "the request must carry the key of a side: `Authorization: Bearer <key>`",
        )
    }

    /// `invalid_request`.
    fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidRequest, message)
    }

    /// The code of the error.
    #[cfg(test)]
    pub(crate) fn code(&self) -> &ErrorCode {
        &self.code
    }
}

impl From<RequestError> for AgentError {
    fn from(error: RequestError) -> Self {
        let message = error.to_string();
        match error {
            RequestError::RoundNotFound(_) => Self::new(ErrorCode::RoundNotFound, message),
            RequestError::KeyReused(_) => Self::new(ErrorCode::IdempotencyKeyReused, message),
            RequestError::WrongPhase(_) => Self::new(ErrorCode::WrongPhase, message),
            RequestError::RoundFinished(_) => Self::new(ErrorCode::RoundFinished, message),
            RequestError::Internal(cause) => Self {
                code: ErrorCode::Internal,
                message,
                cause: Some(cause),
            },
        }
    }
}

impl IntoResponse for AgentError {
    fn into_response(self) -> Response {
        if let Some(cause) = &self.cause {
            tracing::error!(error = %cause, "agent request failed with an internal error");
        }
        let status = self
            .code
            .status()
            .and_then(|status| StatusCode::from_u16(status).ok())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (status, Json(ErrorBody::new(self.code, self.message))).into_response()
    }
}

/// The side of the caller, from the key it presents: `unauthorized` when the
/// header is missing or malformed, or the key belongs to neither side, and
/// for every request while the referee has no keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Caller(pub(crate) Side);

impl FromRequestParts<AppState> for Caller {
    type Rejection = AgentError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let keys = state
            .config
            .agent_keys
            .as_ref()
            .ok_or_else(AgentError::unauthorized)?;
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(AgentError::unauthorized)?;
        let (scheme, key) = header
            .trim()
            .split_once(' ')
            .ok_or_else(AgentError::unauthorized)?;
        if !scheme.eq_ignore_ascii_case(AUTHORIZATION_SCHEME) {
            return Err(AgentError::unauthorized());
        }
        keys.side_of(key.trim())
            .map(Self)
            .ok_or_else(AgentError::unauthorized)
    }
}

/// Refuses an endpoint of `owner` called by the other side: `wrong_side`.
fn only(owner: Side, side: Side, what: &str) -> Result<(), AgentError> {
    if side == owner {
        return Ok(());
    }
    Err(AgentError::new(
        ErrorCode::WrongSide,
        format!("{what} belongs to {owner}"),
    ))
}

/// The round id of the path.
fn round_id(path: Result<Path<String>, PathRejection>) -> Result<RoundId, AgentError> {
    let Path(id) = path.map_err(|_| AgentError::invalid("the path cannot be read"))?;
    id.parse()
        .map_err(|_| AgentError::invalid("the round id of the path must be a UUID"))
}

/// The idempotency key of a `POST`.
fn idempotency_key(headers: &HeaderMap) -> Result<IdempotencyKey, AgentError> {
    let value = headers
        .get(IDEMPOTENCY_KEY_HEADER)
        .ok_or_else(|| AgentError::invalid("the `Idempotency-Key` header is required"))?;
    value
        .to_str()
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .ok_or_else(|| AgentError::invalid("the `Idempotency-Key` header must be a UUID"))
}

/// The JSON body, read as `what`.
fn body<T: DeserializeOwned>(
    body: Result<Bytes, BytesRejection>,
    what: &str,
) -> Result<T, AgentError> {
    let bytes = body.map_err(|_| AgentError::invalid("the body cannot be read"))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| AgentError::invalid(format!("the body is not {what}: {error}")))
}

#[cfg(test)]
mod tests;
