//! Errors returned by the client.

use std::time::Duration;

/// A failed call to the Messages API.
///
/// Every variant produced by a request carries `attempts`, the number of HTTP
/// attempts made before giving up: more than one means the failure was
/// retried (see [`Error::was_retried`]).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The client could not be built from its configuration.
    #[error("invalid client configuration: {0}")]
    Config(String),

    /// The request body could not be serialized.
    #[error("failed to encode the request body")]
    Encode(#[source] serde_json::Error),

    /// The API answered 429: a rate limit, a ramp limit or a spend limit.
    #[error("rate limited by the Claude API after {attempts} attempt(s): {message}")]
    RateLimited {
        /// The API's `error.message`, or the raw body when it is not the
        /// documented JSON.
        message: String,
        /// `error.details.error_code` when the API sends one, for example
        /// `enforced_spend_limit_reached` or `ramp_limit_exceeded`.
        error_code: Option<String>,
        /// The wait the API asked for in `retry-after`, if any.
        retry_after: Option<Duration>,
        /// Id of the request, to quote to support.
        request_id: Option<String>,
        /// Number of HTTP attempts made.
        attempts: u32,
    },

    /// The API answered with an error status other than 429.
    #[error(
        "Claude API error {status} ({}) after {attempts} attempt(s): {message}",
        .error_type.as_deref().unwrap_or("unknown error type")
    )]
    Api {
        /// HTTP status of the response.
        status: u16,
        /// The API's `error.type`, for example `invalid_request_error` or
        /// `overloaded_error`. `None` when the body is not the documented
        /// JSON (an error page from a proxy, for instance).
        error_type: Option<String>,
        /// The API's `error.message`, or the raw body when it is not the
        /// documented JSON.
        message: String,
        /// `error.details.error_code` when the API sends one.
        error_code: Option<String>,
        /// Id of the request, to quote to support.
        request_id: Option<String>,
        /// Number of HTTP attempts made.
        attempts: u32,
    },

    /// No complete HTTP response was received: connection failure, timeout
    /// or interrupted body.
    #[error("transport error after {attempts} attempt(s)")]
    Transport {
        /// The underlying HTTP client error.
        #[source]
        source: reqwest::Error,
        /// Number of HTTP attempts made.
        attempts: u32,
    },

    /// The API answered with a success status but the body is not a message.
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

impl Error {
    /// Number of HTTP attempts made before this error was returned; `0` when
    /// no request was sent.
    pub fn attempts(&self) -> u32 {
        match self {
            Self::Config(_) | Self::Encode(_) => 0,
            Self::RateLimited { attempts, .. }
            | Self::Api { attempts, .. }
            | Self::Transport { attempts, .. }
            | Self::Decode { attempts, .. } => *attempts,
        }
    }

    /// Whether the request was sent more than once before failing.
    pub fn was_retried(&self) -> bool {
        self.attempts() > 1
    }

    /// HTTP status of the last response, `None` when there was none.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::RateLimited { .. } => Some(429),
            Self::Api { status, .. } | Self::Decode { status, .. } => Some(*status),
            Self::Config(_) | Self::Encode(_) | Self::Transport { .. } => None,
        }
    }

    /// The API's `error.type`: `rate_limit_error` for [`Error::RateLimited`],
    /// the reported type for [`Error::Api`], `None` otherwise.
    pub fn error_type(&self) -> Option<&str> {
        match self {
            Self::RateLimited { .. } => Some("rate_limit_error"),
            Self::Api { error_type, .. } => error_type.as_deref(),
            _ => None,
        }
    }
}

/// Error types of an `error` event that another attempt can clear: the ones
/// the API uses with HTTP 429, 500, 504 and 529.
const TRANSIENT_ERROR_TYPES: [&str; 4] = [
    "rate_limit_error",
    "api_error",
    "timeout_error",
    "overloaded_error",
];

/// What broke a message stream.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StreamErrorKind {
    /// The API sent an `error` event: it failed after it had answered 200.
    #[error(
        "Claude API error in the stream ({}): {message}",
        .error_type.as_deref().unwrap_or("unknown error type")
    )]
    Api {
        /// The API's `error.type`, for example `overloaded_error`. `None`
        /// when the event does not have the documented shape.
        error_type: Option<String>,
        /// The API's `error.message`, or the raw data of the event.
        message: String,
        /// Id of the request, to quote to support.
        request_id: Option<String>,
    },

    /// The connection failed while the body was being read.
    #[error("the connection failed while the stream was being read")]
    Transport(#[source] reqwest::Error),

    /// Nothing was received for the idle timeout of the client, not even a
    /// `ping`.
    #[error("no data received from the stream for {timeout:?}")]
    IdleTimeout {
        /// The idle timeout that elapsed.
        timeout: Duration,
    },

    /// The body ended, or an event of the stream was cut, before
    /// `message_stop`.
    #[error("the stream ended before `message_stop`")]
    Incomplete,

    /// An event of a known type, a completed content block or the assembled
    /// message does not have its documented shape.
    #[error("failed to decode the {what} of the stream")]
    Decode {
        /// What could not be decoded, for example `` `message_delta` event ``.
        what: String,
        /// The JSON error.
        #[source]
        source: serde_json::Error,
    },

    /// An event cannot follow the ones before it, for example a delta for a
    /// content block that never started.
    #[error("unexpected event in the stream: {0}")]
    Protocol(String),

    /// The JSON text of a tool input does not parse, in a response whose
    /// stop reason presents it as usable. The call cannot be run and the
    /// turn cannot be sent back: ask for the turn again.
    #[error(
        "the input of the tool call `{}` (content block {index}) is not valid JSON",
        .name.as_deref().unwrap_or("unknown")
    )]
    InvalidToolInput {
        /// Position of the block in the content of the message.
        index: usize,
        /// Id of the tool call, when the block has one.
        id: Option<String>,
        /// Name of the tool, when the block has one.
        name: Option<String>,
        /// The JSON text that was received.
        partial_json: String,
        /// Why it does not parse.
        #[source]
        source: serde_json::Error,
    },
}

impl StreamErrorKind {
    /// Whether the failure comes from the network or from the service and
    /// can be gone on another attempt: a cut connection, an idle timeout, a
    /// body that ends early, or an `error` event whose type is
    /// `overloaded_error`, `api_error`, `timeout_error` or
    /// `rate_limit_error`. A stream that cannot be decoded is not transient:
    /// the same request is likely to produce it again.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Api { error_type, .. } => error_type
                .as_deref()
                .is_some_and(|error_type| TRANSIENT_ERROR_TYPES.contains(&error_type)),
            Self::Transport(_) | Self::IdleTimeout { .. } | Self::Incomplete => true,
            Self::Decode { .. } | Self::Protocol(_) | Self::InvalidToolInput { .. } => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(status: u16, error_type: Option<&str>, attempts: u32) -> Error {
        Error::Api {
            status,
            error_type: error_type.map(str::to_owned),
            message: "boom".to_owned(),
            error_code: None,
            request_id: None,
            attempts,
        }
    }

    fn rate_limited(attempts: u32) -> Error {
        Error::RateLimited {
            message: "slow down".to_owned(),
            error_code: None,
            retry_after: Some(Duration::from_secs(3)),
            request_id: None,
            attempts,
        }
    }

    fn json_error() -> serde_json::Error {
        serde_json::from_str::<u8>("nope").unwrap_err()
    }

    #[test]
    fn attempts_and_was_retried_follow_the_variant() {
        assert_eq!(api(400, None, 1).attempts(), 1);
        assert!(!api(400, None, 1).was_retried());
        assert_eq!(api(529, None, 3).attempts(), 3);
        assert!(api(529, None, 3).was_retried());
        assert!(rate_limited(2).was_retried());

        let decode = Error::Decode {
            status: 200,
            source: json_error(),
            attempts: 1,
        };
        assert_eq!(decode.attempts(), 1);
        assert!(!decode.was_retried());

        assert_eq!(Error::Config("bad".to_owned()).attempts(), 0);
        assert!(!Error::Encode(json_error()).was_retried());
    }

    #[test]
    fn status_is_the_http_status_when_there_is_one() {
        assert_eq!(api(503, None, 1).status(), Some(503));
        assert_eq!(rate_limited(1).status(), Some(429));
        assert_eq!(Error::Config("bad".to_owned()).status(), None);
    }

    #[test]
    fn error_type_is_the_api_error_type() {
        assert_eq!(
            api(529, Some("overloaded_error"), 1).error_type(),
            Some("overloaded_error")
        );
        assert_eq!(api(502, None, 1).error_type(), None);
        assert_eq!(rate_limited(1).error_type(), Some("rate_limit_error"));
        assert_eq!(Error::Config("bad".to_owned()).error_type(), None);
    }

    fn api_event(error_type: Option<&str>) -> StreamErrorKind {
        StreamErrorKind::Api {
            error_type: error_type.map(str::to_owned),
            message: "Overloaded".to_owned(),
            request_id: None,
        }
    }

    #[test]
    fn transient_stream_failures_are_the_ones_of_the_network_and_the_service() {
        for error_type in [
            "overloaded_error",
            "api_error",
            "timeout_error",
            "rate_limit_error",
        ] {
            assert!(api_event(Some(error_type)).is_transient(), "{error_type}");
        }
        assert!(StreamErrorKind::Incomplete.is_transient());
        assert!(StreamErrorKind::IdleTimeout {
            timeout: Duration::from_secs(1)
        }
        .is_transient());

        for error_type in [
            "invalid_request_error",
            "authentication_error",
            "billing_error",
            "permission_error",
        ] {
            assert!(!api_event(Some(error_type)).is_transient(), "{error_type}");
        }
        assert!(!api_event(None).is_transient());
        assert!(!StreamErrorKind::Protocol("out of order".to_owned()).is_transient());
        assert!(!StreamErrorKind::Decode {
            what: "`ping` event".to_owned(),
            source: json_error()
        }
        .is_transient());
        assert!(!StreamErrorKind::InvalidToolInput {
            index: 1,
            id: None,
            name: None,
            partial_json: "{".to_owned(),
            source: json_error()
        }
        .is_transient());
    }

    #[test]
    fn display_names_status_type_attempts_and_message() {
        assert_eq!(
            api(529, Some("overloaded_error"), 3).to_string(),
            "Claude API error 529 (overloaded_error) after 3 attempt(s): boom"
        );
        assert_eq!(
            api(502, None, 1).to_string(),
            "Claude API error 502 (unknown error type) after 1 attempt(s): boom"
        );
        assert_eq!(
            rate_limited(2).to_string(),
            "rate limited by the Claude API after 2 attempt(s): slow down"
        );
    }
}
