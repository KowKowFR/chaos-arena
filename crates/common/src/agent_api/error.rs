//! The error body of the agent endpoints and its codes.

use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Why the referee did not serve a request.
///
/// In JSON it is the snake_case name of the code, e.g. `"round_finished"`.
/// Each code has one HTTP status ([`ErrorCode::status`]):
///
/// | Code | Status | Meaning |
/// | --- | --- | --- |
/// | `invalid_request` | 400 | The request cannot be read: malformed JSON, a body of the wrong shape, a missing or malformed header, query parameter or round id |
/// | `unauthorized` | 401 | The `Authorization` header is missing, malformed, or its key is the key of neither side |
/// | `wrong_side` | 403 | The key is valid but the endpoint belongs to the other side, or the body names the other side |
/// | `not_found` | 404 | No route matches the path |
/// | `round_not_found` | 404 | The round id of the path or of the body is unknown |
/// | `method_not_allowed` | 405 | The route does not accept the method |
/// | `wrong_phase` | 409 | The round is not in a phase where the caller may send this request |
/// | `round_finished` | 409 | The round is over, or its phase has passed its deadline |
/// | `idempotency_key_reused` | 422 | The idempotency key was already used by this side for a different request |
/// | `internal` | 500 | The referee failed; the cause is logged, never sent |
///
/// A refused tool call or a refused attack is not an error: the request was
/// served, and the answer carries a verdict (see
/// [`ToolResponse`](super::ToolResponse) and
/// [`AttackResponse`](super::AttackResponse)).
///
/// The vocabulary is open: a referee newer than its client can send a code
/// the client does not know. Such a code is kept as [`ErrorCode::Other`], in
/// JSON the raw string, and the client falls back on the HTTP status.
///
/// Build an `ErrorCode` from text with [`From`] or [`FromStr`] rather than
/// with the `Other` variant directly: they map known names to their variant,
/// so `Other` never holds one of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The request cannot be read.
    InvalidRequest,
    /// No valid side key was presented.
    Unauthorized,
    /// The caller is authenticated as the side that may not do this.
    WrongSide,
    /// No route matches the path.
    NotFound,
    /// The round does not exist.
    RoundNotFound,
    /// The route does not accept the method.
    MethodNotAllowed,
    /// The round is not in a phase where the caller may send this request,
    /// and it is not finished: a tool call before the fault is active, a
    /// second attack, anything from Blue once its diagnosis was correct.
    WrongPhase,
    /// The round is over, by a transition or by a timeout. An agent that gets
    /// this in the middle of its work stops working on the round.
    RoundFinished,
    /// The idempotency key was already used for a different request.
    IdempotencyKeyReused,
    /// The referee failed.
    Internal,
    /// A code this version of the contract does not define.
    #[serde(untagged)]
    Other(String),
}

impl ErrorCode {
    /// Every code of the contract, in the order of the table above.
    pub const KNOWN: [Self; 10] = [
        Self::InvalidRequest,
        Self::Unauthorized,
        Self::WrongSide,
        Self::NotFound,
        Self::RoundNotFound,
        Self::MethodNotAllowed,
        Self::WrongPhase,
        Self::RoundFinished,
        Self::IdempotencyKeyReused,
        Self::Internal,
    ];

    /// The code on the wire.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::Unauthorized => "unauthorized",
            Self::WrongSide => "wrong_side",
            Self::NotFound => "not_found",
            Self::RoundNotFound => "round_not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::WrongPhase => "wrong_phase",
            Self::RoundFinished => "round_finished",
            Self::IdempotencyKeyReused => "idempotency_key_reused",
            Self::Internal => "internal",
            Self::Other(code) => code,
        }
    }

    /// The HTTP status the referee answers this code with, or `None` for a
    /// code outside the contract.
    #[must_use]
    pub const fn status(&self) -> Option<u16> {
        match self {
            Self::InvalidRequest => Some(400),
            Self::Unauthorized => Some(401),
            Self::WrongSide => Some(403),
            Self::NotFound | Self::RoundNotFound => Some(404),
            Self::MethodNotAllowed => Some(405),
            Self::WrongPhase | Self::RoundFinished => Some(409),
            Self::IdempotencyKeyReused => Some(422),
            Self::Internal => Some(500),
            Self::Other(_) => None,
        }
    }

    /// Whether the code tells an agent that its work on the round is over:
    /// the round is finished, or it has left the phase where the agent plays.
    ///
    /// Both are an expected part of a round, not a failure: a round can end
    /// or time out while an agent is waiting for its model.
    #[must_use]
    pub const fn ends_the_turn(&self) -> bool {
        matches!(self, Self::WrongPhase | Self::RoundFinished)
    }
}

impl From<&str> for ErrorCode {
    fn from(code: &str) -> Self {
        Self::KNOWN
            .into_iter()
            .find(|known| known.as_str() == code)
            .unwrap_or_else(|| Self::Other(code.to_owned()))
    }
}

impl From<String> for ErrorCode {
    fn from(code: String) -> Self {
        Self::KNOWN
            .into_iter()
            .find(|known| known.as_str() == code)
            .unwrap_or(Self::Other(code))
    }
}

impl FromStr for ErrorCode {
    type Err = Infallible;

    fn from_str(code: &str) -> Result<Self, Self::Err> {
        Ok(Self::from(code))
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The body of every error response of the referee.
///
/// ```json
/// { "error": { "code": "round_finished", "message": "the round is finished" } }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ErrorBody {
    /// The error.
    pub error: ErrorDetail,
}

impl ErrorBody {
    /// The body of an error with this code and message.
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            error: ErrorDetail {
                code,
                message: message.into(),
            },
        }
    }
}

/// The content of an [`ErrorBody`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ErrorDetail {
    /// Stable identifier, meant for programs.
    pub code: ErrorCode,
    /// Explanation, meant for people. It never carries a secret: not a side
    /// key, and nothing about Red's attack.
    pub message: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ErrorBody, ErrorCode, ErrorDetail};
    use crate::testing::assert_json;

    const KNOWN: [(&str, u16); 10] = [
        ("invalid_request", 400),
        ("unauthorized", 401),
        ("wrong_side", 403),
        ("not_found", 404),
        ("round_not_found", 404),
        ("method_not_allowed", 405),
        ("wrong_phase", 409),
        ("round_finished", 409),
        ("idempotency_key_reused", 422),
        ("internal", 500),
    ];

    #[test]
    fn known_codes_are_snake_case_strings_with_one_status() {
        for (code, (name, status)) in ErrorCode::KNOWN.iter().zip(KNOWN) {
            assert_json(code, json!(name));
            assert_eq!(code.as_str(), name);
            assert_eq!(code.to_string(), name);
            assert_eq!(code.status(), Some(status));
        }
    }

    #[test]
    fn unknown_codes_are_kept_as_raw_strings_without_a_status() {
        let code = ErrorCode::Other("round_paused".to_owned());

        assert_json(&code, json!("round_paused"));
        assert_eq!(code.as_str(), "round_paused");
        assert_eq!(code.status(), None);
    }

    #[test]
    fn conversions_from_text_map_known_codes_to_their_variant() {
        for (code, (name, _)) in ErrorCode::KNOWN.iter().zip(KNOWN) {
            assert_eq!(&ErrorCode::from(name), code);
            assert_eq!(&ErrorCode::from(name.to_owned()), code);
            assert_eq!(&name.parse::<ErrorCode>().unwrap(), code);
        }
        assert_eq!(
            ErrorCode::from("Internal"),
            ErrorCode::Other("Internal".to_owned())
        );
        assert_eq!(
            ErrorCode::from("round_paused".to_owned()),
            ErrorCode::Other("round_paused".to_owned())
        );
    }

    #[test]
    fn only_the_two_round_conflicts_end_the_turn() {
        let ending: Vec<&ErrorCode> = ErrorCode::KNOWN
            .iter()
            .filter(|code| code.ends_the_turn())
            .collect();

        assert_eq!(ending, [&ErrorCode::WrongPhase, &ErrorCode::RoundFinished]);
        assert!(!ErrorCode::Other("round_paused".to_owned()).ends_the_turn());
    }

    #[test]
    fn error_body_json() {
        let body = ErrorBody::new(ErrorCode::RoundFinished, "the round is finished");

        assert_eq!(
            body.error,
            ErrorDetail {
                code: ErrorCode::RoundFinished,
                message: "the round is finished".to_owned(),
            }
        );
        assert_json(
            &body,
            json!({ "error": { "code": "round_finished", "message": "the round is finished" } }),
        );
    }

    #[test]
    fn the_error_bodies_the_referee_already_serves_are_read() {
        let not_found: ErrorBody = serde_json::from_value(
            json!({ "error": { "code": "not_found", "message": "resource not found" } }),
        )
        .unwrap();
        let internal: ErrorBody = serde_json::from_value(
            json!({ "error": { "code": "internal", "message": "internal server error" } }),
        )
        .unwrap();

        assert_eq!(not_found.error.code, ErrorCode::NotFound);
        assert_eq!(internal.error.code, ErrorCode::Internal);
    }

    #[test]
    fn error_body_needs_a_code_and_a_message() {
        assert!(serde_json::from_value::<ErrorBody>(json!({ "error": "nope" })).is_err());
        assert!(serde_json::from_value::<ErrorBody>(json!({ "error": { "code": 7 } })).is_err());
    }
}
