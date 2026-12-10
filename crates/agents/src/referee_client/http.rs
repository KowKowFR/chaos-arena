//! The referee client over HTTP.

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use common::agent_api::{
    paths, AttackResponse, CurrentRound, Cursor, ErrorBody, IdempotencyKey, OfferedModels,
    RedBriefing, TextAck, TextChunk, ToolRequest, ToolResponse, AFTER_PARAM, AUTHORIZATION_SCHEME,
    IDEMPOTENCY_KEY_HEADER, WAIT_MS_PARAM,
};
use common::{Attack, Diagnosis, LlmUsage, RoundId};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Method, Url};
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::{Referee, RefereeError};

/// Default time limit of one HTTP attempt. A request that asks the referee
/// to wait ([`Referee::current_round`]) gets that wait on top of it.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Longest excerpt of a body that is not the referee's error JSON kept as
/// the error message.
const RAW_MESSAGE_MAX_CHARS: usize = 512;

/// How failed requests are retried.
///
/// Retried: transport errors (connection failure, timeout, interrupted
/// body), every 5xx and 429. Never retried: any other 4xx, among them the
/// two that belong to the game (`wrong_phase`, `round_finished`), and a
/// success status with an unreadable body.
///
/// Retrying is safe for every request of the agent API: the `GET`s change
/// nothing, each `POST` carries an idempotency key that makes the referee
/// answer a repeat with what it answered first, and text chunks are
/// de-duplicated by their sequence number.
///
/// The wait before retry `n` (starting at 1) is `initial_backoff * 2^(n-1)`,
/// capped at `max_backoff`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total number of attempts, the first one included. `1` disables
    /// retries; `0` is treated as `1`.
    pub max_attempts: u32,
    /// Wait before the first retry.
    pub initial_backoff: Duration,
    /// Upper bound of the wait.
    pub max_backoff: Duration,
}

impl Default for RetryPolicy {
    /// Three attempts, waiting 200 ms then 400 ms, never more than 2 s.
    fn default() -> Self {
        Self {
            max_attempts: 3,
            initial_backoff: Duration::from_millis(200),
            max_backoff: Duration::from_secs(2),
        }
    }
}

impl RetryPolicy {
    /// A policy that never retries.
    #[must_use]
    pub fn none() -> Self {
        Self {
            max_attempts: 1,
            ..Self::default()
        }
    }

    /// Wait before retry number `retry` (1 for the first retry).
    #[must_use]
    pub fn backoff(&self, retry: u32) -> Duration {
        let factor = 2u32
            .checked_pow(retry.saturating_sub(1))
            .unwrap_or(u32::MAX);
        self.initial_backoff
            .checked_mul(factor)
            .unwrap_or(self.max_backoff)
            .min(self.max_backoff)
    }
}

/// Whether a response with this error status is worth another attempt.
fn is_retryable_status(status: u16) -> bool {
    status == 429 || status >= 500
}

/// A connection failure, a timeout or an interrupted body can succeed on the
/// next attempt; a request that could not even be built cannot.
fn is_transient(error: &reqwest::Error) -> bool {
    error.is_timeout() || error.is_connect() || error.is_request() || error.is_body()
}

/// The side key. Never printed: `Debug` shows a placeholder.
#[derive(Clone)]
struct SideKey(String);

impl fmt::Debug for SideKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Configures and builds an [`HttpReferee`].
#[derive(Debug, Clone)]
pub struct HttpRefereeBuilder {
    base_url: String,
    key: SideKey,
    retry: RetryPolicy,
    timeout: Duration,
}

impl HttpRefereeBuilder {
    /// Sets the retry policy. Defaults to [`RetryPolicy::default`].
    #[must_use]
    pub fn retry_policy(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// Sets the time limit of one HTTP attempt, from sending the request to
    /// the end of the response body. Defaults to [`DEFAULT_TIMEOUT`].
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Builds the client.
    ///
    /// # Errors
    ///
    /// [`RefereeError::Config`] when the base URL is not an `http` or `https`
    /// URL, or when the key is empty or cannot be sent in a header. The
    /// message never contains the key.
    pub fn build(self) -> Result<HttpReferee, RefereeError> {
        let base = base_url(&self.base_url)?;

        if self.key.0.is_empty() {
            return Err(RefereeError::Config("the side key is empty".to_owned()));
        }
        let mut authorization = HeaderValue::from_str(&format!(
            "{AUTHORIZATION_SCHEME} {}",
            self.key.0
        ))
        .map_err(|_| {
            RefereeError::Config(
                "the side key contains characters that are not valid in a header".to_owned(),
            )
        })?;
        authorization.set_sensitive(true);

        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, authorization);

        let http = reqwest::Client::builder()
            .default_headers(headers)
            .build()
            .map_err(|error| {
                RefereeError::Config(format!("cannot build the HTTP client: {error}"))
            })?;

        Ok(HttpReferee {
            http,
            base,
            retry: self.retry,
            timeout: self.timeout,
        })
    }
}

/// Checks the base URL and drops what does not belong to it.
fn base_url(base_url: &str) -> Result<Url, RefereeError> {
    let mut url = Url::parse(base_url)
        .map_err(|error| RefereeError::Config(format!("invalid base URL `{base_url}`: {error}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(RefereeError::Config(format!(
            "invalid base URL `{base_url}`: the scheme must be http or https"
        )));
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// The URL of `path` under `base`, with its query parameters.
fn endpoint(base: &Url, path: &str, query: &[(&str, String)]) -> Url {
    let mut url = base.clone();
    url.set_path(&format!("{}{path}", base.path().trim_end_matches('/')));
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    url
}

/// One request of the agent API, before it is sent.
struct Call {
    method: Method,
    url: Url,
    key: Option<IdempotencyKey>,
    body: Option<Vec<u8>>,
    timeout: Duration,
}

/// A failed attempt, before the number of attempts is known.
enum Failure {
    Transport(reqwest::Error),
    Status {
        status: u16,
        body: Option<ErrorBody>,
        raw: String,
    },
}

impl Failure {
    fn is_retryable(&self) -> bool {
        match self {
            Self::Transport(error) => is_transient(error),
            Self::Status { status, .. } => is_retryable_status(*status),
        }
    }

    fn into_error(self, attempts: u32) -> RefereeError {
        match self {
            Self::Transport(source) => RefereeError::Transport {
                source: Box::new(source),
                attempts,
            },
            Self::Status { status, body, raw } => {
                RefereeError::from_response(status, body, &raw, attempts)
            }
        }
    }
}

/// Short description for the retry log line. Holds no request content.
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(error) if error.is_timeout() => f.write_str("timeout"),
            Self::Transport(_) => f.write_str("transport error"),
            Self::Status { status, .. } => write!(f, "HTTP {status}"),
        }
    }
}

/// What is kept of an error body that is not the referee's error JSON.
fn raw_message(bytes: &[u8], status: u16) -> String {
    let raw = String::from_utf8_lossy(bytes);
    let raw = raw.trim();
    if raw.is_empty() {
        format!("HTTP {status} with an empty body")
    } else {
        raw.chars().take(RAW_MESSAGE_MAX_CHARS).collect()
    }
}

/// The referee over HTTP, for the side the key belongs to.
///
/// Cheap to clone: clones share the connection pool.
///
/// ```no_run
/// use std::time::Duration;
///
/// use agents::referee_client::{HttpReferee, Referee};
///
/// # async fn example(key: String) -> Result<(), agents::referee_client::RefereeError> {
/// let referee = HttpReferee::new("http://referee.arena-system.svc:8080", key)?;
/// let current = referee.current_round(None, Duration::ZERO).await?;
/// println!("playing {} in {:?}", current.side, current.phase());
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct HttpReferee {
    http: reqwest::Client,
    base: Url,
    retry: RetryPolicy,
    timeout: Duration,
}

impl fmt::Debug for HttpReferee {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpReferee")
            .field("base", &self.base.as_str())
            .field("key", &"<redacted>")
            .field("retry", &self.retry)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl HttpReferee {
    /// A client with the default retry policy and timeout.
    ///
    /// `base_url` is the origin of the referee (the agent endpoints are under
    /// its `/agents`). `key` is the secret of the side this agent plays; it
    /// is sent as `Authorization: Bearer <key>` and is never logged.
    ///
    /// # Errors
    ///
    /// See [`HttpRefereeBuilder::build`].
    pub fn new(base_url: impl Into<String>, key: impl Into<String>) -> Result<Self, RefereeError> {
        Self::builder(base_url, key).build()
    }

    /// Starts configuring a client; see [`HttpReferee::new`] for the
    /// arguments.
    pub fn builder(base_url: impl Into<String>, key: impl Into<String>) -> HttpRefereeBuilder {
        HttpRefereeBuilder {
            base_url: base_url.into(),
            key: SideKey(key.into()),
            retry: RetryPolicy::default(),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// The Claude models the agents' API key can use:
    /// `POST /agents/models`. Either side, at any time; the list replaces
    /// the one the referee holds, so sending it again is harmless.
    ///
    /// Not a method of [`Referee`]: it is no part of playing a round, and
    /// only the process that lists the models sends it.
    pub async fn offer_models(&self, models: &OfferedModels) -> Result<(), RefereeError> {
        self.send(self.post(paths::MODELS, None, models)?)
            .await
            .map(|_| ())
    }

    fn get(&self, path: &str, query: &[(&str, String)], extra_wait: Duration) -> Call {
        Call {
            method: Method::GET,
            url: endpoint(&self.base, path, query),
            key: None,
            body: None,
            timeout: self.timeout.saturating_add(extra_wait),
        }
    }

    fn post<B: Serialize>(
        &self,
        path: &str,
        key: Option<IdempotencyKey>,
        body: &B,
    ) -> Result<Call, RefereeError> {
        Ok(Call {
            method: Method::POST,
            url: endpoint(&self.base, path, &[]),
            key,
            body: Some(serde_json::to_vec(body).map_err(RefereeError::Encode)?),
            timeout: self.timeout,
        })
    }

    /// Sends the request, retrying as the policy says, and decodes the body
    /// of the successful answer.
    async fn fetch<T: DeserializeOwned>(&self, call: Call) -> Result<T, RefereeError> {
        let (status, bytes, attempts) = self.send(call).await?;
        serde_json::from_slice(&bytes).map_err(|source| RefereeError::Decode {
            status,
            source,
            attempts,
        })
    }

    /// Sends the request, retrying as the policy says. Returns the status
    /// and the body of the successful answer, and the attempts it took.
    async fn send(&self, call: Call) -> Result<(u16, Vec<u8>, u32), RefereeError> {
        let max_attempts = self.retry.max_attempts.max(1);
        let mut attempt = 1;

        loop {
            let failure = match self.attempt(&call).await {
                Ok((status, bytes)) => return Ok((status, bytes, attempt)),
                Err(failure) => failure,
            };

            if !failure.is_retryable() || attempt >= max_attempts {
                return Err(failure.into_error(attempt));
            }

            let delay = self.retry.backoff(attempt);
            tracing::warn!(
                attempt,
                max_attempts,
                delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                method = %call.method,
                path = call.url.path(),
                reason = %failure,
                "referee request failed, retrying"
            );
            tokio::time::sleep(delay).await;
            attempt += 1;
        }
    }

    /// One HTTP attempt.
    async fn attempt(&self, call: &Call) -> Result<(u16, Vec<u8>), Failure> {
        let mut request = self
            .http
            .request(call.method.clone(), call.url.clone())
            .timeout(call.timeout);
        if let Some(key) = call.key {
            request = request.header(IDEMPOTENCY_KEY_HEADER, key.to_string());
        }
        if let Some(body) = &call.body {
            request = request
                .header(CONTENT_TYPE, "application/json")
                .body(body.clone());
        }

        let response = request.send().await.map_err(Failure::Transport)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(Failure::Transport)?;

        if status.is_success() {
            return Ok((status.as_u16(), bytes.to_vec()));
        }

        let status = status.as_u16();
        Err(Failure::Status {
            status,
            body: serde_json::from_slice(&bytes).ok(),
            raw: raw_message(&bytes, status),
        })
    }
}

#[async_trait]
impl Referee for HttpReferee {
    async fn current_round(
        &self,
        after: Option<&Cursor>,
        wait: Duration,
    ) -> Result<CurrentRound, RefereeError> {
        let wait_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
        let mut query = Vec::with_capacity(2);
        if let Some(after) = after {
            query.push((AFTER_PARAM, after.as_str().to_owned()));
        }
        query.push((WAIT_MS_PARAM, wait_ms.to_string()));

        self.fetch(self.get(paths::CURRENT_ROUND, &query, wait))
            .await
    }

    async fn briefing(&self, round: RoundId) -> Result<RedBriefing, RefereeError> {
        self.fetch(self.get(&paths::briefing(round), &[], Duration::ZERO))
            .await
    }

    async fn submit_attack(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        attack: &Attack,
    ) -> Result<AttackResponse, RefereeError> {
        self.fetch(self.post(&paths::attack(round), Some(key), attack)?)
            .await
    }

    async fn call_tool(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        request: &ToolRequest,
    ) -> Result<ToolResponse, RefereeError> {
        self.fetch(self.post(&paths::tools(round), Some(key), request)?)
            .await
    }

    async fn submit_diagnosis(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        diagnosis: &Diagnosis,
    ) -> Result<ToolResponse, RefereeError> {
        self.fetch(self.post(&paths::diagnosis(round), Some(key), diagnosis)?)
            .await
    }

    async fn send_text(&self, round: RoundId, chunk: &TextChunk) -> Result<TextAck, RefereeError> {
        self.fetch(self.post(&paths::text(round), None, chunk)?)
            .await
    }

    async fn report_usage(
        &self,
        key: IdempotencyKey,
        usage: &LlmUsage,
    ) -> Result<(), RefereeError> {
        self.send(self.post(paths::USAGE, Some(key), usage)?)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "blue-side-key-0123456789";

    fn config_message(result: Result<HttpReferee, RefereeError>) -> String {
        match result {
            Err(RefereeError::Config(message)) => message,
            other => panic!("expected a configuration error, got {other:?}"),
        }
    }

    #[test]
    fn default_policy_matches_the_documented_values() {
        let policy = RetryPolicy::default();

        assert_eq!(policy.max_attempts, 3);
        assert_eq!(policy.initial_backoff, Duration::from_millis(200));
        assert_eq!(policy.max_backoff, Duration::from_secs(2));
        assert_eq!(RetryPolicy::none().max_attempts, 1);
    }

    #[test]
    fn backoff_doubles_until_the_cap_and_never_overflows() {
        let policy = RetryPolicy::default();
        let waits: Vec<_> = (1..=6).map(|retry| policy.backoff(retry)).collect();

        assert_eq!(
            waits,
            [200, 400, 800, 1600, 2000, 2000].map(Duration::from_millis)
        );
        assert_eq!(policy.backoff(0), Duration::from_millis(200));
        assert_eq!(policy.backoff(u32::MAX), Duration::from_secs(2));
    }

    #[test]
    fn server_errors_and_429_are_retried_and_other_statuses_are_not() {
        for status in [429, 500, 502, 503, 504] {
            assert!(is_retryable_status(status), "{status}");
        }
        for status in [400, 401, 403, 404, 405, 409, 422] {
            assert!(!is_retryable_status(status), "{status}");
        }
    }

    #[test]
    fn endpoints_sit_under_the_base_url_whatever_its_path() {
        let cases = [
            ("http://referee:8080", "http://referee:8080/agents/usage"),
            ("http://referee:8080/", "http://referee:8080/agents/usage"),
            (
                "https://arena.example/referee/",
                "https://arena.example/referee/agents/usage",
            ),
            (
                "http://referee:8080/?debug=1#top",
                "http://referee:8080/agents/usage",
            ),
        ];

        for (base, expected) in cases {
            let url = endpoint(&base_url(base).unwrap(), paths::USAGE, &[]);

            assert_eq!(url.as_str(), expected);
        }
    }

    #[test]
    fn query_parameters_are_percent_encoded() {
        let base = base_url("http://referee:8080").unwrap();
        let query = [
            (AFTER_PARAM, "0193a0c2:in_progress &x".to_owned()),
            (WAIT_MS_PARAM, "25000".to_owned()),
        ];

        let url = endpoint(&base, paths::CURRENT_ROUND, &query);

        assert_eq!(
            url.as_str(),
            "http://referee:8080/agents/rounds/current?after=0193a0c2%3Ain_progress+%26x&wait_ms=25000"
        );
    }

    #[test]
    fn invalid_base_urls_are_configuration_errors() {
        assert!(config_message(HttpReferee::new("not a url", KEY)).contains("invalid base URL"));
        assert!(config_message(HttpReferee::new("ftp://referee", KEY)).contains("http or https"));
    }

    #[test]
    fn unusable_keys_are_configuration_errors_that_do_not_show_the_key() {
        assert!(config_message(HttpReferee::new("http://referee", "")).contains("empty"));

        let message = config_message(HttpReferee::new("http://referee", "blue-secret\nx"));
        assert!(message.contains("not valid in a header"));
        assert!(!message.contains("blue-secret"));
    }

    #[test]
    fn debug_output_never_shows_the_key() {
        let builder = HttpReferee::builder("http://referee:8080", KEY);
        let client = builder.clone().build().unwrap();

        for output in [format!("{builder:?}"), format!("{client:?}")] {
            assert!(!output.contains(KEY), "{output}");
            assert!(output.contains("<redacted>"), "{output}");
        }
        assert!(format!("{client:?}").contains("http://referee:8080/"));
    }

    #[test]
    fn builder_overrides_the_defaults() {
        let builder = HttpReferee::builder("http://referee:8080", KEY);
        assert_eq!(builder.retry, RetryPolicy::default());
        assert_eq!(builder.timeout, DEFAULT_TIMEOUT);

        let client = builder
            .retry_policy(RetryPolicy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        assert_eq!(client.retry, RetryPolicy::none());
        assert_eq!(client.timeout, Duration::from_secs(5));
    }

    #[test]
    fn a_request_that_waits_gets_the_wait_on_top_of_the_timeout() {
        let client = HttpReferee::new("http://referee:8080", KEY).unwrap();

        let held = client.get(paths::CURRENT_ROUND, &[], Duration::from_secs(25));
        let plain = client.get(paths::CURRENT_ROUND, &[], Duration::ZERO);

        assert_eq!(held.timeout, DEFAULT_TIMEOUT + Duration::from_secs(25));
        assert_eq!(plain.timeout, DEFAULT_TIMEOUT);
    }

    #[test]
    fn error_bodies_that_are_not_json_are_kept_as_a_bounded_message() {
        assert_eq!(
            raw_message(b"  <html>Bad Gateway</html>\n", 502),
            "<html>Bad Gateway</html>"
        );
        assert_eq!(raw_message(b"", 503), "HTTP 503 with an empty body");
        assert_eq!(
            raw_message("é".repeat(2000).as_bytes(), 500)
                .chars()
                .count(),
            RAW_MESSAGE_MAX_CHARS
        );
    }
}
