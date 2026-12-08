//! The error body of the read API and its codes.

use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Why the referee did not serve a request of the read API.
///
/// In JSON it is the snake_case name of the code, e.g.
/// `"tournament_running"`. Each code has one HTTP status
/// ([`ErrorCode::status`]):
///
/// | Code | Status | Meaning |
/// | --- | --- | --- |
/// | `invalid_request` | 400 | The request cannot be read: malformed JSON, a body that is not a configuration, a malformed id in the path, a missing, unknown or inconsistent query parameter |
/// | `not_found` | 404 | No route matches the path |
/// | `tournament_not_found` | 404 | The tournament id of the path or of the query is unknown |
/// | `round_not_found` | 404 | The round id of the path or of the query is unknown |
/// | `method_not_allowed` | 405 | The route does not accept the method |
/// | `tournament_running` | 409 | A tournament cannot be created while another one is running |
/// | `tournament_not_running` | 409 | The tournament to stop has played its last round: it is finished, or ending |
/// | `series_full` | 409 | The series of the configuration already holds its maximum of tournaments |
/// | `invalid_config` | 422 | The body is a configuration, but it breaks a rule; the message names the rule |
/// | `internal` | 500 | The referee failed; the cause is logged, never sent |
///
/// The vocabulary is open: a referee newer than its client can send a code
/// the client does not know. Such a code is kept as [`ErrorCode::Other`], in
/// JSON the raw string, and the client falls back on the HTTP status.
///
/// Build an `ErrorCode` from text with [`From`] or [`FromStr`] rather than
/// with the `Other` variant directly: they map known names to their variant,
/// so `Other` never holds one of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The request cannot be read.
    InvalidRequest,
    /// No route matches the path.
    NotFound,
    /// The tournament does not exist.
    TournamentNotFound,
    /// The round does not exist.
    RoundNotFound,
    /// The route does not accept the method.
    MethodNotAllowed,
    /// Another tournament is running.
    TournamentRunning,
    /// The tournament has played its last round: there is nothing to stop.
    TournamentNotRunning,
    /// The series cannot take another tournament.
    SeriesFull,
    /// The configuration breaks a rule.
    InvalidConfig,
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
        Self::NotFound,
        Self::TournamentNotFound,
        Self::RoundNotFound,
        Self::MethodNotAllowed,
        Self::TournamentRunning,
        Self::TournamentNotRunning,
        Self::SeriesFull,
        Self::InvalidConfig,
        Self::Internal,
    ];

    /// The code on the wire.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::NotFound => "not_found",
            Self::TournamentNotFound => "tournament_not_found",
            Self::RoundNotFound => "round_not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::TournamentRunning => "tournament_running",
            Self::TournamentNotRunning => "tournament_not_running",
            Self::SeriesFull => "series_full",
            Self::InvalidConfig => "invalid_config",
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
            Self::NotFound | Self::TournamentNotFound | Self::RoundNotFound => Some(404),
            Self::MethodNotAllowed => Some(405),
            Self::TournamentRunning | Self::TournamentNotRunning | Self::SeriesFull => Some(409),
            Self::InvalidConfig => Some(422),
            Self::Internal => Some(500),
            Self::Other(_) => None,
        }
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

/// An open vocabulary: a string in the schema, not an enum.
#[cfg(feature = "openapi")]
impl utoipa::PartialSchema for ErrorCode {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        crate::openapi::open_vocabulary(
            "Why the referee did not serve a request: a stable identifier, meant for \
             programs. Each code of the contract has one HTTP status: `invalid_request` 400, \
             `not_found` 404, `tournament_not_found` 404, `round_not_found` 404, \
             `method_not_allowed` 405, `tournament_running` 409, \
             `tournament_not_running` 409, `series_full` 409, `invalid_config` 422, \
             `internal` 500. The vocabulary is open: a client must \
             accept a code it does not know and falls back on the HTTP status.",
            Self::KNOWN.iter().map(Self::as_str),
        )
    }
}

#[cfg(feature = "openapi")]
impl utoipa::ToSchema for ErrorCode {
    fn name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("ErrorCode")
    }
}

/// The body of every error response of the referee.
///
/// ```json
/// { "error": { "code": "invalid_config", "message": "rounds must be between 1 and 20, got 40" } }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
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
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ErrorDetail {
    /// Stable identifier, meant for programs.
    pub code: ErrorCode,
    /// Explanation, meant for people. It never says anything about the
    /// attack of a round that is not finished.
    pub message: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ErrorBody, ErrorCode, ErrorDetail};
    use crate::read_api::ConfigError;
    use crate::testing::assert_json;

    const KNOWN: [(&str, u16); 10] = [
        ("invalid_request", 400),
        ("not_found", 404),
        ("tournament_not_found", 404),
        ("round_not_found", 404),
        ("method_not_allowed", 405),
        ("tournament_running", 409),
        ("tournament_not_running", 409),
        ("series_full", 409),
        ("invalid_config", 422),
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
        let code = ErrorCode::Other("tournament_paused".to_owned());

        assert_json(&code, json!("tournament_paused"));
        assert_eq!(code.as_str(), "tournament_paused");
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
            ErrorCode::from("tournament_paused".to_owned()),
            ErrorCode::Other("tournament_paused".to_owned())
        );
    }

    #[test]
    fn error_body_json() {
        let body = ErrorBody::new(
            ErrorCode::InvalidConfig,
            ConfigError::Rounds { rounds: 40 }.to_string(),
        );

        assert_eq!(
            body.error,
            ErrorDetail {
                code: ErrorCode::InvalidConfig,
                message: "rounds must be between 1 and 20, got 40".to_owned(),
            }
        );
        assert_json(
            &body,
            json!({
                "error": {
                    "code": "invalid_config",
                    "message": "rounds must be between 1 and 20, got 40"
                }
            }),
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
