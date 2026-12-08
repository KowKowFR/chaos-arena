//! The part of the read API the runner calls, behind a trait.
//!
//! [`RefereeApi`] is what the run logic sees; [`HttpReferee`](crate::http::HttpReferee)
//! speaks it over HTTP and the tests use fakes. [`ApiError`] sorts a failure
//! by what the runner can conclude from it: whether trying again can help,
//! and, for a creation, whether the tournament may exist.

use async_trait::async_trait;
use common::read_api::{
    ErrorCode, ModelCatalogue, Tournament, TournamentConfig, TournamentResults, UsageQuery,
    UsageReport,
};
use common::TournamentId;
use serde_json::value::RawValue;
use thiserror::Error;

/// The endpoints of the read API the runner needs.
#[async_trait]
pub trait RefereeApi: Send + Sync {
    /// `GET /api/models`.
    async fn models(&self) -> Result<ModelCatalogue, ApiError>;

    /// `POST /api/tournaments`. The request is sent once and never repeated
    /// by the implementation: the endpoint is not idempotent.
    async fn create_tournament(&self, config: &TournamentConfig) -> Result<Tournament, ApiError>;

    /// `GET /api/tournaments/{id}/results`.
    async fn results(&self, id: TournamentId) -> Result<ResultsDocument, ApiError>;

    /// `GET /api/usage`.
    async fn usage(&self, query: UsageQuery) -> Result<UsageReport, ApiError>;
}

/// The results of a tournament, as the runner reads them and as the referee
/// sent them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultsDocument {
    /// The document, read with the types of the contract.
    pub results: TournamentResults,
    /// The document as received, without the whitespace around it. The JSON
    /// export carries this text: a field added by a newer referee is
    /// exported even though this runner does not know it, and no number is
    /// rewritten on the way.
    pub raw: String,
}

impl ResultsDocument {
    /// Reads a response body.
    ///
    /// # Errors
    ///
    /// The body is not JSON, or not a results document.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let raw: Box<RawValue> = serde_json::from_slice(bytes)?;
        let results = serde_json::from_str(raw.get())?;
        Ok(Self {
            results,
            raw: raw.get().to_owned(),
        })
    }
}

/// Whether a request that got no answer reached the referee.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// The connection was never established: the referee saw nothing.
    NotSent,
    /// The request may have been received and served: the answer was lost
    /// (a timeout, a connection cut while waiting).
    Unknown,
}

/// What a failed creation says about the tournament.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Creation {
    /// The referee did not create it.
    NotCreated,
    /// The referee may have created it.
    Unknown,
}

/// A request to the referee that did not return its answer.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ApiError {
    /// The client cannot be built: nothing was sent.
    #[error("invalid referee address: {0}")]
    Config(String),
    /// No complete HTTP response.
    #[error("cannot reach the referee: {message}")]
    Transport {
        /// What failed.
        message: String,
        /// Whether the request may have been served.
        delivery: Delivery,
    },
    /// An error status. `code` is the code of the error body when the body
    /// is the referee's; `message` is its message, or an excerpt of the body.
    #[error("the referee answered HTTP {status}{}: {message}", code_suffix(code.as_ref()))]
    Status {
        /// The HTTP status.
        status: u16,
        /// The code of the contract, when the referee sent one.
        code: Option<ErrorCode>,
        /// The explanation.
        message: String,
    },
    /// A success status with a body that is not what the contract says.
    #[error("the referee answered HTTP {status} with a body this runner cannot read: {message}")]
    Decode {
        /// The HTTP status.
        status: u16,
        /// What is wrong with the body.
        message: String,
    },
}

fn code_suffix(code: Option<&ErrorCode>) -> String {
    code.map(|code| format!(" `{code}`")).unwrap_or_default()
}

impl ApiError {
    /// The error code of the contract, when the referee sent one.
    #[must_use]
    pub const fn code(&self) -> Option<&ErrorCode> {
        match self {
            Self::Status { code, .. } => code.as_ref(),
            _ => None,
        }
    }

    /// Whether the same request can succeed later without anybody changing
    /// anything: no answer at all, a 408, a 429 or any 5xx. A refusal (any
    /// other 4xx) and an unreadable answer are not.
    #[must_use]
    pub const fn is_transient(&self) -> bool {
        match self {
            Self::Transport { .. } => true,
            Self::Status { status, .. } => matches!(*status, 408 | 429) || *status >= 500,
            Self::Config(_) | Self::Decode { .. } => false,
        }
    }

    /// What this failure of `POST /api/tournaments` says about the
    /// tournament.
    ///
    /// Only two answers prove that nothing was created: a connection that
    /// was never established, and a refusal of the referee (a 4xx other than
    /// 408). Everything else leaves a doubt: a lost answer, a 5xx (the
    /// referee can fail after it stored the tournament, and a proxy can
    /// answer 502 or 504 for a request the referee served), a 408, a
    /// success with an unreadable body.
    #[must_use]
    pub const fn creation(&self) -> Creation {
        match self {
            Self::Config(_)
            | Self::Transport {
                delivery: Delivery::NotSent,
                ..
            } => Creation::NotCreated,
            Self::Status { status, .. } if *status >= 400 && *status < 500 && *status != 408 => {
                Creation::NotCreated
            }
            Self::Transport { .. } | Self::Status { .. } | Self::Decode { .. } => Creation::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use common::read_api::ErrorCode;
    use serde_json::json;

    use super::{ApiError, Creation, Delivery, ResultsDocument};
    use crate::testing::{ai_vs_ai, finished, matchup_over, results, tournament_id};

    fn status(status: u16, code: Option<ErrorCode>) -> ApiError {
        ApiError::Status {
            status,
            code,
            message: "why".to_owned(),
        }
    }

    fn transport(delivery: Delivery) -> ApiError {
        ApiError::Transport {
            message: "connection refused".to_owned(),
            delivery,
        }
    }

    fn decode() -> ApiError {
        ApiError::Decode {
            status: 201,
            message: "missing field `id`".to_owned(),
        }
    }

    #[test]
    fn a_results_document_keeps_the_text_as_received() {
        let id = tournament_id(1);
        let typed = results(id, vec![matchup_over(finished(id, ai_vs_ai()))]);
        let mut value = serde_json::to_value(&typed).unwrap();
        value["added_by_a_newer_referee"] = json!({ "answer": 42 });
        let text = serde_json::to_string_pretty(&value).unwrap();

        let document = ResultsDocument::from_slice(format!("\n {text}\n").as_bytes()).unwrap();

        assert_eq!(document.results, typed);
        assert_eq!(document.raw, text);
        assert!(ResultsDocument::from_slice(b"{\"tournament_id\": 3}").is_err());
        assert!(ResultsDocument::from_slice(b"<html>").is_err());
    }

    #[test]
    fn transient_failures_are_the_ones_time_can_fix() {
        for error in [
            transport(Delivery::NotSent),
            transport(Delivery::Unknown),
            status(408, None),
            status(429, None),
            status(500, Some(ErrorCode::Internal)),
            status(502, None),
            status(503, None),
        ] {
            assert!(error.is_transient(), "{error}");
        }
        for error in [
            status(400, Some(ErrorCode::InvalidRequest)),
            status(404, Some(ErrorCode::TournamentNotFound)),
            status(409, Some(ErrorCode::TournamentRunning)),
            status(422, Some(ErrorCode::InvalidConfig)),
            decode(),
            ApiError::Config("no scheme".to_owned()),
        ] {
            assert!(!error.is_transient(), "{error}");
        }
    }

    #[test]
    fn only_a_refusal_or_an_unsent_request_proves_nothing_was_created() {
        for error in [
            transport(Delivery::NotSent),
            status(400, Some(ErrorCode::InvalidRequest)),
            status(404, None),
            status(409, Some(ErrorCode::TournamentRunning)),
            status(409, Some(ErrorCode::SeriesFull)),
            status(422, Some(ErrorCode::InvalidConfig)),
            status(429, None),
            ApiError::Config("no scheme".to_owned()),
        ] {
            assert_eq!(error.creation(), Creation::NotCreated, "{error}");
        }
        for error in [
            transport(Delivery::Unknown),
            status(408, None),
            status(500, Some(ErrorCode::Internal)),
            status(502, None),
            status(504, None),
            status(302, None),
            decode(),
        ] {
            assert_eq!(error.creation(), Creation::Unknown, "{error}");
        }
    }

    #[test]
    fn errors_read_like_sentences_and_expose_the_code() {
        let refused = status(409, Some(ErrorCode::TournamentRunning));

        assert_eq!(
            refused.to_string(),
            "the referee answered HTTP 409 `tournament_running`: why"
        );
        assert_eq!(refused.code(), Some(&ErrorCode::TournamentRunning));
        assert_eq!(
            status(502, None).to_string(),
            "the referee answered HTTP 502: why"
        );
        assert_eq!(status(502, None).code(), None);
        assert_eq!(transport(Delivery::Unknown).code(), None);
        assert_eq!(
            transport(Delivery::Unknown).to_string(),
            "cannot reach the referee: connection refused"
        );
    }
}
