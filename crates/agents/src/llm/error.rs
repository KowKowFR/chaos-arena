//! Why a turn did not return its outcome.

use std::error::Error as StdError;
use std::fmt;

use super::turn::CallUsage;

/// What kind of failure an [`LlmError`] is, sorted by what a caller can do
/// about it.
///
/// | Kind | What happened | What a loop does |
/// | --- | --- | --- |
/// | [`Misuse`](Self::Misuse) | The caller broke a rule of the conversation; nothing was sent | Nothing at run time: it is a bug of the loop |
/// | [`Config`](Self::Config) | The client could not be built or the request not encoded; nothing was sent | Stops: the configuration is wrong |
/// | [`Rejected`](Self::Rejected) | The provider refused the request and would refuse it again: unknown model, bad key, invalid request | Stops the turn; asking again changes nothing |
/// | [`QuotaExhausted`](Self::QuotaExhausted) | The account has nothing left to spend | Stops the side until someone acts |
/// | [`Unavailable`](Self::Unavailable) | Rate limit, overload, server error, network failure, a stream that was cut | May ask again; see [`LlmError::live_text_emitted`] |
/// | [`InvalidResponse`](Self::InvalidResponse) | The provider answered something that cannot be used | May ask again once; the same request can produce it again |
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LlmErrorKind {
    /// The caller broke a rule of the conversation. Nothing was sent.
    Misuse,
    /// The client or the request could not be built. Nothing was sent.
    Config,
    /// The provider refused the request and would refuse it again.
    Rejected,
    /// The account has reached its spend limit.
    QuotaExhausted,
    /// The provider or the network failed in a way another attempt can
    /// clear.
    Unavailable,
    /// The provider answered something that cannot be used as a turn.
    InvalidResponse,
}

impl LlmErrorKind {
    fn label(self) -> &'static str {
        match self {
            Self::Misuse => "the conversation was misused",
            Self::Config => "invalid model client configuration",
            Self::Rejected => "the model provider rejected the request",
            Self::QuotaExhausted => "the spend limit of the model provider is reached",
            Self::Unavailable => "the model provider is unavailable",
            Self::InvalidResponse => "the model provider sent an unusable response",
        }
    }
}

/// A turn that did not return its outcome.
///
/// The message never holds a credential: the clients underneath do not put
/// one in their errors.
#[derive(Debug)]
pub struct LlmError(Box<Failure>);

#[derive(Debug)]
struct Failure {
    kind: LlmErrorKind,
    message: String,
    status: Option<u16>,
    source: Option<Box<dyn StdError + Send + Sync>>,
    usage: Option<CallUsage>,
    live_text_emitted: bool,
}

impl LlmError {
    /// An error of the given kind. Nothing was sent, as far as it says:
    /// [`LlmError::with_usage`] records a call that was made.
    #[must_use]
    pub fn new(kind: LlmErrorKind, message: impl Into<String>) -> Self {
        Self(Box::new(Failure {
            kind,
            message: message.into(),
            status: None,
            source: None,
            usage: None,
            live_text_emitted: false,
        }))
    }

    /// Sets the HTTP status of the provider's response.
    #[must_use]
    pub fn with_status(mut self, status: u16) -> Self {
        self.0.status = Some(status);
        self
    }

    /// Sets the error of the client underneath.
    #[must_use]
    pub fn with_source(mut self, source: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        self.0.source = Some(source.into());
        self
    }

    /// Records that a request was made, with what is known of its cost.
    #[must_use]
    pub fn with_usage(mut self, usage: CallUsage) -> Self {
        self.0.usage = Some(usage);
        self
    }

    /// Records whether text of the failed turn was given to the live sink.
    #[must_use]
    pub fn with_live_text_emitted(mut self, emitted: bool) -> Self {
        self.0.live_text_emitted = emitted;
        self
    }

    /// What kind of failure it is.
    #[must_use]
    pub fn kind(&self) -> LlmErrorKind {
        self.0.kind
    }

    /// What the provider or the client said.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0.message
    }

    /// HTTP status of the provider's response, when there was one.
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        self.0.status
    }

    /// Whether another attempt can succeed: [`LlmErrorKind::Unavailable`].
    #[must_use]
    pub fn is_transient(&self) -> bool {
        self.0.kind == LlmErrorKind::Unavailable
    }

    /// What the failed call cost. `Some` whenever a request was made, even
    /// if no answer and no token count came back: the call happened and has
    /// a duration. `None` when nothing was sent.
    #[must_use]
    pub fn usage(&self) -> Option<&CallUsage> {
        self.0.usage.as_ref()
    }

    /// Whether text of the failed turn was already given to the live sink.
    ///
    /// Spectators may have read it, and asking again produces a different
    /// text: a loop that retries tells them so, or does not retry.
    #[must_use]
    pub fn live_text_emitted(&self) -> bool {
        self.0.live_text_emitted
    }
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.kind.label())?;
        if let Some(status) = self.0.status {
            write!(f, " (HTTP {status})")?;
        }
        if !self.0.message.is_empty() {
            write!(f, ": {}", self.0.message)?;
        }
        Ok(())
    }
}

impl StdError for LlmError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.0
            .source
            .as_deref()
            .map(|source| source as &(dyn StdError + 'static))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_new_error_says_that_nothing_was_sent() {
        let error = LlmError::new(LlmErrorKind::Config, "the API key is empty");

        assert_eq!(error.kind(), LlmErrorKind::Config);
        assert_eq!(error.message(), "the API key is empty");
        assert_eq!(error.status(), None);
        assert_eq!(error.usage(), None);
        assert!(!error.is_transient());
        assert!(!error.live_text_emitted());
        assert!(error.source().is_none());
        assert_eq!(
            error.to_string(),
            "invalid model client configuration: the API key is empty"
        );
    }

    #[test]
    fn a_failed_call_keeps_its_status_cost_source_and_what_was_shown() {
        let usage = CallUsage {
            model: "claude-haiku-5-5".to_owned(),
            tokens: None,
            duration: Duration::from_millis(120),
        };
        let error = LlmError::new(LlmErrorKind::Unavailable, "Overloaded")
            .with_status(529)
            .with_source(std::io::Error::other("cut"))
            .with_usage(usage.clone())
            .with_live_text_emitted(true);

        assert!(error.is_transient());
        assert_eq!(error.status(), Some(529));
        assert_eq!(error.usage(), Some(&usage));
        assert!(error.live_text_emitted());
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("cut")
        );
        assert_eq!(
            error.to_string(),
            "the model provider is unavailable (HTTP 529): Overloaded"
        );
    }

    #[test]
    fn only_unavailable_is_transient_and_every_kind_has_its_own_wording() {
        let kinds = [
            LlmErrorKind::Misuse,
            LlmErrorKind::Config,
            LlmErrorKind::Rejected,
            LlmErrorKind::QuotaExhausted,
            LlmErrorKind::Unavailable,
            LlmErrorKind::InvalidResponse,
        ];
        let mut wordings = std::collections::HashSet::new();
        for kind in kinds {
            let error = LlmError::new(kind, "");
            assert_eq!(error.is_transient(), kind == LlmErrorKind::Unavailable);
            assert!(wordings.insert(error.to_string()));
        }
    }
}
