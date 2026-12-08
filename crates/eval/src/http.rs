//! The read API over HTTP.

use std::error::Error as StdError;
use std::time::Duration;

use async_trait::async_trait;
use common::read_api::{
    paths, ErrorBody, ModelCatalogue, Tournament, TournamentConfig, UsageQuery, UsageReport,
};
use common::TournamentId;
use reqwest::header::CONTENT_TYPE;
use reqwest::{Method, Url};
use serde::de::DeserializeOwned;

use crate::api::{ApiError, Delivery, RefereeApi, ResultsDocument};

/// Default time limit of one HTTP attempt.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Attempts of one `GET`, the first one included. They absorb a blip; an
/// outage is the business of the caller, which waits much longer between
/// its own attempts.
const GET_ATTEMPTS: u32 = 3;

/// Wait before the first retry of a `GET`; it doubles at every retry.
const GET_BACKOFF: Duration = Duration::from_millis(250);

/// Longest excerpt of a body that is not the referee's error JSON kept as
/// the error message.
const RAW_MESSAGE_MAX_CHARS: usize = 300;

/// The read API of a referee over HTTP.
///
/// A `GET` changes nothing, so it is tried up to three times when the
/// failure is transient. The creation is sent exactly once: the endpoint has
/// no idempotency key, and only the caller can decide what a lost answer
/// means.
#[derive(Debug, Clone)]
pub struct HttpReferee {
    http: reqwest::Client,
    base: Url,
    timeout: Duration,
    backoff: Duration,
}

impl HttpReferee {
    /// A client of the referee at `base_url`, its origin: the endpoints are
    /// under its `/api`.
    ///
    /// # Errors
    ///
    /// [`ApiError::Config`] when `base_url` is not an `http` or `https` URL.
    pub fn new(base_url: &str) -> Result<Self, ApiError> {
        let mut base = Url::parse(base_url)
            .map_err(|error| ApiError::Config(format!("`{base_url}`: {error}")))?;
        if !matches!(base.scheme(), "http" | "https") {
            return Err(ApiError::Config(format!(
                "`{base_url}`: the scheme must be http or https"
            )));
        }
        base.set_query(None);
        base.set_fragment(None);

        let http = reqwest::Client::builder()
            .build()
            .map_err(|error| ApiError::Config(format!("cannot build the HTTP client: {error}")))?;

        Ok(Self {
            http,
            base,
            timeout: DEFAULT_TIMEOUT,
            backoff: GET_BACKOFF,
        })
    }

    /// Sets the time limit of one HTTP attempt, from sending the request to
    /// the end of the response body.
    #[must_use]
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets the wait before the first retry of a `GET`.
    #[must_use]
    pub const fn retry_backoff(mut self, backoff: Duration) -> Self {
        self.backoff = backoff;
        self
    }

    /// The address of the referee, as the client uses it.
    #[must_use]
    pub fn base_url(&self) -> &str {
        self.base.as_str()
    }

    fn url(&self, path: &str, query: Option<&str>) -> Url {
        let mut url = self.base.clone();
        url.set_path(&format!("{}{path}", self.base.path().trim_end_matches('/')));
        url.set_query(query);
        url
    }

    /// One HTTP attempt: the status and the body of a success.
    async fn attempt(
        &self,
        method: Method,
        url: Url,
        body: Option<Vec<u8>>,
    ) -> Result<(u16, Vec<u8>), ApiError> {
        let mut request = self.http.request(method, url).timeout(self.timeout);
        if let Some(body) = body {
            request = request.header(CONTENT_TYPE, "application/json").body(body);
        }

        let response = request.send().await.map_err(transport)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(transport)?;

        if status.is_success() {
            return Ok((status.as_u16(), bytes.to_vec()));
        }
        let status = status.as_u16();
        Err(match serde_json::from_slice::<ErrorBody>(&bytes) {
            Ok(body) => ApiError::Status {
                status,
                code: Some(body.error.code),
                message: body.error.message,
            },
            Err(_) => ApiError::Status {
                status,
                code: None,
                message: raw_message(&bytes),
            },
        })
    }

    /// A `GET`, tried again while the failure is transient.
    async fn get(&self, path: &str, query: Option<&str>) -> Result<(u16, Vec<u8>), ApiError> {
        let url = self.url(path, query);
        let mut attempt = 1;
        loop {
            match self.attempt(Method::GET, url.clone(), None).await {
                Err(error) if error.is_transient() && attempt < GET_ATTEMPTS => {
                    let factor = 2u32.saturating_pow(attempt - 1);
                    tokio::time::sleep(self.backoff.saturating_mul(factor)).await;
                    attempt += 1;
                }
                other => return other,
            }
        }
    }
}

/// Reads the body of a success as a type of the contract.
fn decode<T: DeserializeOwned>(status: u16, bytes: &[u8]) -> Result<T, ApiError> {
    serde_json::from_slice(bytes).map_err(|error| ApiError::Decode {
        status,
        message: error.to_string(),
    })
}

/// A request without a complete answer. Only a connection that was never
/// established proves that the referee saw nothing.
fn transport(error: reqwest::Error) -> ApiError {
    let delivery = if error.is_connect() {
        Delivery::NotSent
    } else {
        Delivery::Unknown
    };

    let message = if error.is_timeout() {
        "timed out".to_owned()
    } else {
        // The URL is known to the caller; the causes say what failed.
        let error = error.without_url();
        let mut message = error.to_string();
        let mut source = error.source();
        while let Some(cause) = source {
            message.push_str(": ");
            message.push_str(&cause.to_string());
            source = cause.source();
        }
        message
    };
    ApiError::Transport { message, delivery }
}

/// What is kept of an error body that is not the referee's error JSON.
fn raw_message(bytes: &[u8]) -> String {
    let raw = String::from_utf8_lossy(bytes);
    let raw = raw.trim();
    if raw.is_empty() {
        "empty body".to_owned()
    } else {
        raw.chars().take(RAW_MESSAGE_MAX_CHARS).collect()
    }
}

#[async_trait]
impl RefereeApi for HttpReferee {
    async fn models(&self) -> Result<ModelCatalogue, ApiError> {
        let (status, bytes) = self.get(paths::MODELS, None).await?;
        decode(status, &bytes)
    }

    async fn create_tournament(&self, config: &TournamentConfig) -> Result<Tournament, ApiError> {
        let body = serde_json::to_vec(config).map_err(|error| {
            ApiError::Config(format!("cannot encode the configuration: {error}"))
        })?;
        let (status, bytes) = self
            .attempt(Method::POST, self.url(paths::TOURNAMENTS, None), Some(body))
            .await?;
        decode(status, &bytes)
    }

    async fn results(&self, id: TournamentId) -> Result<ResultsDocument, ApiError> {
        let (status, bytes) = self.get(&paths::results(id), None).await?;
        ResultsDocument::from_slice(&bytes).map_err(|error| ApiError::Decode {
            status,
            message: error.to_string(),
        })
    }

    async fn usage(&self, query: UsageQuery) -> Result<UsageReport, ApiError> {
        let (status, bytes) = self
            .get(paths::USAGE, Some(&query.to_query_string()))
            .await?;
        decode(status, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use common::read_api::{ErrorBody, ErrorCode, UsagePeriod, UsageQuery};
    use serde_json::json;
    use wiremock::matchers::{body_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::HttpReferee;
    use crate::api::{ApiError, Creation, Delivery, RefereeApi};
    use crate::testing::{
        ai_vs_ai, at, budget, catalogue, finished, matchup_over, results, running, tournament_id,
        usage_report,
    };

    fn client(server: &MockServer) -> HttpReferee {
        HttpReferee::new(&server.uri())
            .unwrap()
            .retry_backoff(Duration::from_millis(1))
    }

    fn error(status: u16, code: ErrorCode, message: &str) -> ResponseTemplate {
        ResponseTemplate::new(status).set_body_json(ErrorBody::new(code, message))
    }

    #[test]
    fn the_address_must_be_an_http_url() {
        for address in ["", "referee:8080", "ftp://referee", "/api"] {
            assert!(
                matches!(HttpReferee::new(address), Err(ApiError::Config(_))),
                "{address}"
            );
        }
        let client = HttpReferee::new("http://referee:8080/prefix/?x=1#y").unwrap();
        assert_eq!(client.base_url(), "http://referee:8080/prefix/");
        assert_eq!(
            client.url("/api/usage", Some("period=month")).as_str(),
            "http://referee:8080/prefix/api/usage?period=month"
        );
    }

    #[tokio::test]
    async fn models_reads_the_catalogue() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(catalogue()))
            .expect(1)
            .mount(&server)
            .await;

        assert_eq!(client(&server).models().await.unwrap(), catalogue());
    }

    #[tokio::test]
    async fn create_posts_the_configuration_once_and_reads_the_tournament() {
        let server = MockServer::start().await;
        let tournament = running(tournament_id(1), ai_vs_ai());
        Mock::given(method("POST"))
            .and(path("/api/tournaments"))
            .and(header("content-type", "application/json"))
            .and(body_json(ai_vs_ai()))
            .respond_with(ResponseTemplate::new(201).set_body_json(&tournament))
            .expect(1)
            .mount(&server)
            .await;

        let created = client(&server)
            .create_tournament(&ai_vs_ai())
            .await
            .unwrap();

        assert_eq!(created, tournament);
    }

    #[tokio::test]
    async fn a_refused_creation_carries_the_code_and_is_not_repeated() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/tournaments"))
            .respond_with(error(
                409,
                ErrorCode::TournamentRunning,
                "another tournament is running",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let refused = client(&server)
            .create_tournament(&ai_vs_ai())
            .await
            .unwrap_err();

        assert_eq!(
            refused,
            ApiError::Status {
                status: 409,
                code: Some(ErrorCode::TournamentRunning),
                message: "another tournament is running".to_owned(),
            }
        );
        assert_eq!(refused.creation(), Creation::NotCreated);
    }

    #[tokio::test]
    async fn a_failed_creation_is_never_sent_twice() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/tournaments"))
            .respond_with(ResponseTemplate::new(502).set_body_string("<html>Bad Gateway</html>"))
            .expect(1)
            .mount(&server)
            .await;

        let failed = client(&server)
            .create_tournament(&ai_vs_ai())
            .await
            .unwrap_err();

        assert_eq!(
            failed,
            ApiError::Status {
                status: 502,
                code: None,
                message: "<html>Bad Gateway</html>".to_owned(),
            }
        );
        assert_eq!(failed.creation(), Creation::Unknown);
    }

    #[tokio::test]
    async fn a_created_tournament_with_an_unreadable_body_leaves_a_doubt() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/tournaments"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": 7 })))
            .mount(&server)
            .await;

        let failed = client(&server)
            .create_tournament(&ai_vs_ai())
            .await
            .unwrap_err();

        assert!(
            matches!(failed, ApiError::Decode { status: 201, .. }),
            "{failed:?}"
        );
        assert_eq!(failed.creation(), Creation::Unknown);
    }

    #[tokio::test]
    async fn a_lost_answer_to_a_creation_leaves_a_doubt() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/tournaments"))
            .respond_with(ResponseTemplate::new(201).set_delay(Duration::from_secs(5)))
            .mount(&server)
            .await;

        let failed = client(&server)
            .timeout(Duration::from_millis(50))
            .create_tournament(&ai_vs_ai())
            .await
            .unwrap_err();

        assert_eq!(
            failed,
            ApiError::Transport {
                message: "timed out".to_owned(),
                delivery: Delivery::Unknown,
            }
        );
        assert_eq!(failed.creation(), Creation::Unknown);
    }

    #[tokio::test]
    async fn a_referee_that_is_not_listening_was_sent_nothing() {
        // A port that was free a moment ago: nothing listens on it. (A
        // dropped MockServer goes back to a pool and keeps listening.)
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let address = format!("http://127.0.0.1:{port}");

        let failed = HttpReferee::new(&address)
            .unwrap()
            .create_tournament(&ai_vs_ai())
            .await
            .unwrap_err();

        assert!(
            matches!(
                failed,
                ApiError::Transport {
                    delivery: Delivery::NotSent,
                    ..
                }
            ),
            "{failed:?}"
        );
        assert_eq!(failed.creation(), Creation::NotCreated);
        assert!(failed.is_transient());
    }

    #[tokio::test]
    async fn results_reads_the_document_and_keeps_it_as_received() {
        let server = MockServer::start().await;
        let id = tournament_id(1);
        let typed = results(id, vec![matchup_over(finished(id, ai_vs_ai()))]);
        let mut body = serde_json::to_value(&typed).unwrap();
        body["added_by_a_newer_referee"] = json!(true);
        let text = serde_json::to_string_pretty(&body).unwrap();
        Mock::given(method("GET"))
            .and(path(format!("/api/tournaments/{id}/results")))
            .respond_with(ResponseTemplate::new(200).set_body_raw(text.clone(), "application/json"))
            .mount(&server)
            .await;

        let document = client(&server).results(id).await.unwrap();

        assert_eq!(document.results, typed);
        assert_eq!(document.raw, text);
    }

    #[tokio::test]
    async fn an_unknown_tournament_is_a_refusal_with_its_code() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(error(
                404,
                ErrorCode::TournamentNotFound,
                "no such tournament",
            ))
            .expect(1)
            .mount(&server)
            .await;

        let refused = client(&server).results(tournament_id(9)).await.unwrap_err();

        assert_eq!(refused.code(), Some(&ErrorCode::TournamentNotFound));
        assert!(!refused.is_transient());
    }

    #[tokio::test]
    async fn a_get_survives_a_blip() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/models"))
            .respond_with(error(500, ErrorCode::Internal, "the referee failed"))
            .up_to_n_times(2)
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(catalogue()))
            .expect(1)
            .mount(&server)
            .await;

        assert_eq!(client(&server).models().await.unwrap(), catalogue());
    }

    #[tokio::test]
    async fn a_get_gives_up_after_three_attempts() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(503))
            .expect(3)
            .mount(&server)
            .await;

        let failed = client(&server).models().await.unwrap_err();

        assert_eq!(
            failed,
            ApiError::Status {
                status: 503,
                code: None,
                message: "empty body".to_owned(),
            }
        );
    }

    #[tokio::test]
    async fn usage_sends_the_query_of_the_contract() {
        let server = MockServer::start().await;
        let id = tournament_id(1);
        let month = usage_report(UsagePeriod::Month, None, at("15:00:00"), budget(250_000));
        let latest = usage_report(
            UsagePeriod::Tournament,
            Some(running(id, ai_vs_ai())),
            at("15:00:00"),
            budget(250_000),
        );
        Mock::given(method("GET"))
            .and(path("/api/usage"))
            .and(query_param("period", "month"))
            .respond_with(ResponseTemplate::new(200).set_body_json(&month))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/usage"))
            .and(query_param("period", "tournament"))
            .respond_with(ResponseTemplate::new(200).set_body_json(&latest))
            .expect(1)
            .mount(&server)
            .await;
        let client = client(&server);

        assert_eq!(
            client
                .usage(UsageQuery::latest(UsagePeriod::Month))
                .await
                .unwrap(),
            month
        );
        assert_eq!(
            client
                .usage(UsageQuery::latest(UsagePeriod::Tournament))
                .await
                .unwrap(),
            latest
        );
    }
}
