//! Errors of the referee client.

use std::error::Error as StdError;

use common::agent_api::{ErrorBody, ErrorCode};

/// A call to the referee that did not return its answer.
///
/// A refused tool call or a refused attack is not an error: the referee
/// served the request, and the answer carries the verdict. The variants here
/// are everything else, sorted by what the caller can do about it:
///
/// | Variant | What happened | What an agent does |
/// | --- | --- | --- |
/// | [`OutOfTurn`](Self::OutOfTurn) | The round is over, or not in a phase where the agent plays | Stops working on the round and waits for its next turn; this is part of the game |
/// | [`Unauthorized`](Self::Unauthorized) | The key is not a side key | Stops: the configuration is wrong |
/// | [`WrongSide`](Self::WrongSide) | The key belongs to the other side | Stops: the configuration is wrong |
/// | [`Api`](Self::Api) | Any other error status | Logs it; a 5xx was already retried |
/// | [`Transport`](Self::Transport) | No complete HTTP response | Logs it; it was already retried |
/// | [`Decode`](Self::Decode) | A success status with an unreadable body | Logs it: client and referee disagree on the contract |
/// | [`Encode`](Self::Encode), [`Config`](Self::Config) | Nothing was sent | Fixes the caller |
///
/// Every variant produced by a request carries `attempts`, the number of HTTP
/// attempts made before giving up.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RefereeError {
    /// The client could not be built from its configuration.
    #[error("invalid referee client configuration: {0}")]
    Config(String),

    /// The request body could not be serialized.
    #[error("failed to encode the request body")]
    Encode(#[source] serde_json::Error),

    /// The referee turned the request down because of the state of the
    /// round: `wrong_phase` or `round_finished`.
    ///
    /// This is how an agent learns that the round ended or timed out in the
    /// middle of its work. It is an expected outcome, not a failure.
    #[error("not this side's turn ({code}): {message}")]
    OutOfTurn {
        /// [`ErrorCode::WrongPhase`] or [`ErrorCode::RoundFinished`].
        code: ErrorCode,
        /// The referee's explanation.
        message: String,
        /// Number of HTTP attempts made.
        attempts: u32,
    },

    /// The referee did not recognise the key: 401 `unauthorized`.
    #[error("the referee does not recognise the side key: {message}")]
    Unauthorized {
        /// The referee's explanation.
        message: String,
        /// Number of HTTP attempts made.
        attempts: u32,
    },

    /// The key is valid but belongs to the side that may not send this
    /// request: 403 `wrong_side`.
    #[error("the request belongs to the other side: {message}")]
    WrongSide {
        /// The referee's explanation.
        message: String,
        /// Number of HTTP attempts made.
        attempts: u32,
    },

    /// The referee answered with any other error status.
    #[error(
        "referee error {status} ({}) after {attempts} attempt(s): {message}",
        .code.as_ref().map_or("no error code", ErrorCode::as_str)
    )]
    Api {
        /// HTTP status of the response.
        status: u16,
        /// The `error.code` of the body. `None` when the body is not the
        /// referee's error JSON (an error page from a proxy, for instance).
        code: Option<ErrorCode>,
        /// The `error.message` of the body, or an excerpt of the raw body.
        message: String,
        /// Number of HTTP attempts made.
        attempts: u32,
    },

    /// No complete HTTP response was received: connection failure, timeout
    /// or interrupted body.
    #[error("transport error after {attempts} attempt(s)")]
    Transport {
        /// The underlying error.
        #[source]
        source: Box<dyn StdError + Send + Sync>,
        /// Number of HTTP attempts made.
        attempts: u32,
    },

    /// The referee answered with a success status but the body is not what
    /// the contract says.
    #[error("failed to decode the response body (HTTP {status})")]
    Decode {
        /// HTTP status of the response.
        status: u16,
        /// The JSON error.
        #[source]
        source: serde_json::Error,
        /// Number of HTTP attempts made.
        attempts: u32,
    },
}

impl RefereeError {
    /// Sorts an error response into its variant.
    ///
    /// The code of the body decides. Without a body the referee wrote (`body`
    /// is `None`), only a 401 is recognised from its status; everything else
    /// is an [`Api`](Self::Api) error whose message is `raw`.
    #[must_use]
    pub fn from_response(status: u16, body: Option<ErrorBody>, raw: &str, attempts: u32) -> Self {
        let Some(ErrorBody { error }) = body else {
            let message = raw.to_owned();
            return if status == 401 {
                Self::Unauthorized { message, attempts }
            } else {
                Self::Api {
                    status,
                    code: None,
                    message,
                    attempts,
                }
            };
        };

        let message = error.message;
        match error.code {
            code if code.ends_the_turn() => Self::OutOfTurn {
                code,
                message,
                attempts,
            },
            ErrorCode::Unauthorized => Self::Unauthorized { message, attempts },
            ErrorCode::WrongSide => Self::WrongSide { message, attempts },
            code => Self::Api {
                status,
                code: Some(code),
                message,
                attempts,
            },
        }
    }

    /// The error a referee answering with `code` produces, for
    /// implementations of the trait that do not go through HTTP.
    #[must_use]
    pub fn from_code(code: ErrorCode, message: impl Into<String>) -> Self {
        let status = code.status().unwrap_or(500);
        let message = message.into();
        Self::from_response(status, Some(ErrorBody::new(code, message)), "", 1)
    }

    /// Number of HTTP attempts made before this error was returned; `0` when
    /// no request was sent.
    #[must_use]
    pub fn attempts(&self) -> u32 {
        match self {
            Self::Config(_) | Self::Encode(_) => 0,
            Self::OutOfTurn { attempts, .. }
            | Self::Unauthorized { attempts, .. }
            | Self::WrongSide { attempts, .. }
            | Self::Api { attempts, .. }
            | Self::Transport { attempts, .. }
            | Self::Decode { attempts, .. } => *attempts,
        }
    }

    /// The error code the referee sent, when it sent one.
    #[must_use]
    pub fn code(&self) -> Option<&ErrorCode> {
        match self {
            Self::OutOfTurn { code, .. } => Some(code),
            Self::Unauthorized { .. } => Some(&ErrorCode::Unauthorized),
            Self::WrongSide { .. } => Some(&ErrorCode::WrongSide),
            Self::Api { code, .. } => code.as_ref(),
            Self::Config(_) | Self::Encode(_) | Self::Transport { .. } | Self::Decode { .. } => {
                None
            }
        }
    }

    /// Whether the referee said the agent has nothing more to do in the
    /// round for now: the round is finished or in another phase.
    #[must_use]
    pub fn is_out_of_turn(&self) -> bool {
        matches!(self, Self::OutOfTurn { .. })
    }

    /// Whether the referee said the round is over.
    #[must_use]
    pub fn is_round_finished(&self) -> bool {
        matches!(
            self,
            Self::OutOfTurn {
                code: ErrorCode::RoundFinished,
                ..
            }
        )
    }

    /// Whether the key is the problem: unknown, or the key of the other
    /// side. Retrying cannot help; the agent is misconfigured.
    #[must_use]
    pub fn is_authentication(&self) -> bool {
        matches!(self, Self::Unauthorized { .. } | Self::WrongSide { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(code: &str, message: &str) -> Option<ErrorBody> {
        Some(ErrorBody::new(ErrorCode::from(code), message))
    }

    #[test]
    fn round_conflicts_are_out_of_turn() {
        for code in [ErrorCode::WrongPhase, ErrorCode::RoundFinished] {
            let error =
                RefereeError::from_response(409, body(code.as_str(), "not now"), "ignored", 1);

            assert!(
                matches!(&error, RefereeError::OutOfTurn { code: got, message, attempts: 1 }
                    if got == &code && message == "not now"),
                "{error:?}"
            );
            assert!(error.is_out_of_turn());
            assert!(!error.is_authentication());
            assert_eq!(error.code(), Some(&code));
        }
    }

    #[test]
    fn only_round_finished_says_the_round_is_over() {
        let finished = RefereeError::from_code(ErrorCode::RoundFinished, "over");
        let wrong_phase = RefereeError::from_code(ErrorCode::WrongPhase, "not yet");

        assert!(finished.is_round_finished());
        assert!(!wrong_phase.is_round_finished());
    }

    #[test]
    fn key_problems_are_authentication_errors() {
        let unauthorized =
            RefereeError::from_response(401, body("unauthorized", "unknown key"), "", 1);
        let wrong_side = RefereeError::from_response(403, body("wrong_side", "Red only"), "", 1);

        assert!(
            matches!(&unauthorized, RefereeError::Unauthorized { message, .. }
            if message == "unknown key")
        );
        assert!(
            matches!(&wrong_side, RefereeError::WrongSide { message, .. }
            if message == "Red only")
        );
        for error in [unauthorized, wrong_side] {
            assert!(error.is_authentication());
            assert!(!error.is_out_of_turn());
        }
    }

    #[test]
    fn other_codes_are_api_errors_with_their_status() {
        let cases = [
            (400, "invalid_request"),
            (404, "round_not_found"),
            (422, "idempotency_key_reused"),
            (500, "internal"),
            (503, "round_paused"),
        ];

        for (status, code) in cases {
            let error = RefereeError::from_response(status, body(code, "boom"), "", 2);

            assert!(
                matches!(&error, RefereeError::Api { status: got, code: Some(got_code), message, attempts: 2 }
                    if *got == status && got_code.as_str() == code && message == "boom"),
                "{error:?}"
            );
            assert!(!error.is_out_of_turn() && !error.is_authentication());
        }
    }

    #[test]
    fn a_body_the_referee_did_not_write_is_judged_by_its_status() {
        let proxy = RefereeError::from_response(502, None, "<html>Bad Gateway</html>", 3);
        let forbidden = RefereeError::from_response(403, None, "blocked by policy", 1);
        let unauthorized = RefereeError::from_response(401, None, "", 1);

        assert!(
            matches!(&proxy, RefereeError::Api { status: 502, code: None, message, attempts: 3 }
                if message == "<html>Bad Gateway</html>")
        );
        assert!(matches!(
            forbidden,
            RefereeError::Api {
                status: 403,
                code: None,
                ..
            }
        ));
        assert!(matches!(unauthorized, RefereeError::Unauthorized { .. }));
    }

    #[test]
    fn from_code_uses_the_status_of_the_code() {
        let not_found = RefereeError::from_code(ErrorCode::RoundNotFound, "no such round");
        let unknown = RefereeError::from_code(ErrorCode::from("round_paused"), "paused");

        assert!(matches!(
            not_found,
            RefereeError::Api {
                status: 404,
                code: Some(ErrorCode::RoundNotFound),
                attempts: 1,
                ..
            }
        ));
        assert!(matches!(unknown, RefereeError::Api { status: 500, .. }));
    }

    #[test]
    fn attempts_follow_the_variant() {
        let json_error = || serde_json::from_str::<u8>("nope").unwrap_err();

        assert_eq!(RefereeError::Config("bad".to_owned()).attempts(), 0);
        assert_eq!(RefereeError::Encode(json_error()).attempts(), 0);
        assert_eq!(
            RefereeError::from_response(500, body("internal", "x"), "", 3).attempts(),
            3
        );
        assert_eq!(
            RefereeError::Transport {
                source: "connection reset".into(),
                attempts: 2
            }
            .attempts(),
            2
        );
        assert_eq!(
            RefereeError::Decode {
                status: 200,
                source: json_error(),
                attempts: 1
            }
            .attempts(),
            1
        );
    }

    #[test]
    fn errors_without_a_referee_body_have_no_code() {
        assert_eq!(RefereeError::Config("bad".to_owned()).code(), None);
        assert_eq!(RefereeError::from_response(502, None, "", 1).code(), None);
        assert_eq!(
            RefereeError::from_response(401, None, "", 1).code(),
            Some(&ErrorCode::Unauthorized)
        );
    }

    #[test]
    fn display_names_the_code_and_the_message() {
        assert_eq!(
            RefereeError::from_code(ErrorCode::RoundFinished, "round 7 is finished").to_string(),
            "not this side's turn (round_finished): round 7 is finished"
        );
        assert_eq!(
            RefereeError::from_response(500, body("internal", "internal server error"), "", 3)
                .to_string(),
            "referee error 500 (internal) after 3 attempt(s): internal server error"
        );
        assert_eq!(
            RefereeError::from_response(502, None, "Bad Gateway", 1).to_string(),
            "referee error 502 (no error code) after 1 attempt(s): Bad Gateway"
        );
    }
}
