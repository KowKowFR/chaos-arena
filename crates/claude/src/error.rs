//! Errors returned by the client.

use std::fmt;
use std::time::Duration;

use crate::accumulator::PartialMessage;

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

    /// A streamed response failed before its `message_start` event: the API
    /// answered 200, then the stream broke before the message began. Nothing
    /// was produced, so the request was retried like any other failure.
    #[error("the message stream failed before the message started, after {attempts} attempt(s)")]
    Stream {
        /// What broke the stream of the last attempt.
        #[source]
        source: StreamError,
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
            | Self::Decode { attempts, .. }
            | Self::Stream { attempts, .. } => *attempts,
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
            Self::Config(_) | Self::Encode(_) | Self::Transport { .. } | Self::Stream { .. } => {
                None
            }
        }
    }

    /// The API's `error.type`: `rate_limit_error` for [`Error::RateLimited`],
    /// the reported type for [`Error::Api`] and for the `error` event behind
    /// an [`Error::Stream`], `None` otherwise.
    pub fn error_type(&self) -> Option<&str> {
        match self {
            Self::RateLimited { .. } => Some("rate_limit_error"),
            Self::Api { error_type, .. } => error_type.as_deref(),
            Self::Stream { source, .. } => source.error_type(),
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

/// A message stream that failed, with what the caller needs to decide what
/// to do next.
///
/// # Nothing is retried once a stream has started
///
/// [`Client::stream_message`](crate::Client::stream_message) retries a
/// request, as its [`RetryPolicy`](crate::RetryPolicy) says, only while
/// nothing of the message exists: until the `message_start` event. A failure
/// after that point is returned as this error and is never retried by the
/// client, because the text already given to the caller may be in front of
/// spectators and a second attempt would produce a different message.
///
/// The caller decides with:
///
/// - [`StreamError::kind`] and [`StreamError::is_transient`]: what failed,
///   and whether another attempt can succeed;
/// - [`StreamError::nothing_yielded`]: `true` when the stream gave no update
///   before it failed, so that sending the request again shows nothing
///   twice;
/// - [`StreamError::partial`]: what was received, to keep what spectators
///   saw, to account for the tokens of the failed call, or to ask the model
///   to continue from the text it had written.
#[derive(Debug)]
pub struct StreamError(Box<StreamFailure>);

#[derive(Debug)]
struct StreamFailure {
    kind: StreamErrorKind,
    partial: PartialMessage,
    updates_yielded: usize,
}

impl StreamError {
    pub(crate) fn new(
        kind: StreamErrorKind,
        partial: PartialMessage,
        updates_yielded: usize,
    ) -> Self {
        Self(Box::new(StreamFailure {
            kind,
            partial,
            updates_yielded,
        }))
    }

    /// What broke the stream.
    pub fn kind(&self) -> &StreamErrorKind {
        &self.0.kind
    }

    /// What had been received of the message when the stream failed.
    pub fn partial(&self) -> &PartialMessage {
        &self.0.partial
    }

    /// The error taken apart: what broke the stream and what had been
    /// received.
    pub fn into_parts(self) -> (StreamErrorKind, PartialMessage) {
        (self.0.kind, self.0.partial)
    }

    /// Number of updates the stream had given to the caller before it
    /// failed.
    pub fn updates_yielded(&self) -> usize {
        self.0.updates_yielded
    }

    /// Whether the stream failed before it gave any update to the caller:
    /// nothing was shown, so sending the request again cannot show anything
    /// twice.
    pub fn nothing_yielded(&self) -> bool {
        self.0.updates_yielded == 0
    }

    /// Whether another attempt can succeed; see
    /// [`StreamErrorKind::is_transient`].
    pub fn is_transient(&self) -> bool {
        self.0.kind.is_transient()
    }

    /// The API's `error.type` when an `error` event broke the stream.
    pub fn error_type(&self) -> Option<&str> {
        match &self.0.kind {
            StreamErrorKind::Api { error_type, .. } => error_type.as_deref(),
            _ => None,
        }
    }
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.kind.fmt(f)
    }
}

impl std::error::Error for StreamError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        std::error::Error::source(&self.0.kind)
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

    fn stream_error(kind: StreamErrorKind, updates_yielded: usize) -> StreamError {
        StreamError::new(kind, PartialMessage::default(), updates_yielded)
    }

    fn api_event(error_type: Option<&str>) -> StreamErrorKind {
        StreamErrorKind::Api {
            error_type: error_type.map(str::to_owned),
            message: "Overloaded".to_owned(),
            request_id: None,
        }
    }

    #[test]
    fn stream_failure_before_the_message_counts_its_attempts_and_has_no_status() {
        let error = Error::Stream {
            source: stream_error(api_event(Some("overloaded_error")), 0),
            attempts: 3,
        };

        assert_eq!(error.attempts(), 3);
        assert!(error.was_retried());
        assert_eq!(error.status(), None);
        assert_eq!(error.error_type(), Some("overloaded_error"));
        assert_eq!(
            error.to_string(),
            "the message stream failed before the message started, after 3 attempt(s)"
        );
        assert_eq!(
            std::error::Error::source(&error).unwrap().to_string(),
            "Claude API error in the stream (overloaded_error): Overloaded"
        );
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
    fn stream_error_tells_what_failed_and_what_was_yielded() {
        let partial = PartialMessage {
            id: Some("msg_1".to_owned()),
            text: "The po".to_owned(),
            ..PartialMessage::default()
        };
        let error = StreamError::new(api_event(Some("overloaded_error")), partial.clone(), 2);

        assert!(matches!(error.kind(), StreamErrorKind::Api { .. }));
        assert_eq!(error.partial(), &partial);
        assert_eq!(error.updates_yielded(), 2);
        assert!(!error.nothing_yielded());
        assert!(error.is_transient());
        assert_eq!(error.error_type(), Some("overloaded_error"));
        let (kind, parts) = error.into_parts();
        assert!(kind.is_transient());
        assert_eq!(parts, partial);

        let early = stream_error(StreamErrorKind::Incomplete, 0);
        assert!(early.nothing_yielded());
        assert_eq!(early.error_type(), None);
    }

    #[test]
    fn stream_errors_display_their_kind_and_keep_its_source() {
        let decode = stream_error(
            StreamErrorKind::Decode {
                what: "`message_delta` event".to_owned(),
                source: json_error(),
            },
            0,
        );
        assert_eq!(
            decode.to_string(),
            "failed to decode the `message_delta` event of the stream"
        );
        assert!(std::error::Error::source(&decode).is_some());

        assert_eq!(
            stream_error(api_event(None), 0).to_string(),
            "Claude API error in the stream (unknown error type): Overloaded"
        );
        assert_eq!(
            stream_error(StreamErrorKind::Incomplete, 0).to_string(),
            "the stream ended before `message_stop`"
        );
        assert_eq!(
            stream_error(
                StreamErrorKind::IdleTimeout {
                    timeout: Duration::from_secs(90)
                },
                0
            )
            .to_string(),
            "no data received from the stream for 90s"
        );
        assert_eq!(
            stream_error(StreamErrorKind::Protocol("`ping` is odd".to_owned()), 0).to_string(),
            "unexpected event in the stream: `ping` is odd"
        );
        assert_eq!(
            stream_error(
                StreamErrorKind::InvalidToolInput {
                    index: 2,
                    id: Some("toolu_1".to_owned()),
                    name: Some("pods".to_owned()),
                    partial_json: "{\"service\": \"che".to_owned(),
                    source: json_error(),
                },
                0
            )
            .to_string(),
            "the input of the tool call `pods` (content block 2) is not valid JSON"
        );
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
