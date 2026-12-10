//! HTTP client for `POST /v1/messages` and `GET /v1/models`.

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE};
use reqwest::Url;
use serde::Serialize;
use serde_json::Value;

use crate::error::{Error, StreamError};
use crate::models::{ModelEntry, ModelsPage, MODELS_PAGE_LIMIT};
use crate::retry::{
    is_retryable_status, parse_retry_after, parse_should_retry, random_unit, RetryPolicy, Sleeper,
    TokioSleeper,
};
use crate::stream::MessageStream;
use crate::types::{MessagesRequest, MessagesResponse};

/// Base URL of the Claude API.
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";

/// Value sent in the `anthropic-version` header.
pub const API_VERSION: &str = "2026-10-21";

/// Default time limit of one HTTP attempt.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);

const MESSAGES_PATH: &str = "/v1/messages";
const MODELS_PATH: &str = "/v1/models";
const API_KEY_HEADER: &str = "x-api-key";
const API_VERSION_HEADER: &str = "anthropic-version";
const BETA_HEADER: &str = "anthropic-beta";
const RETRY_AFTER_HEADER: &str = "retry-after";
const SHOULD_RETRY_HEADER: &str = "x-should-retry";
const REQUEST_ID_HEADER: &str = "request-id";

/// Longest excerpt of a body that is not the documented error JSON kept as
/// the error message.
const RAW_MESSAGE_MAX_CHARS: usize = 512;

/// The API key. Never printed: `Debug` shows a placeholder.
#[derive(Clone)]
struct ApiKey(String);

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Configures and builds a [`Client`].
#[derive(Debug, Clone)]
pub struct ClientBuilder {
    base_url: String,
    api_key: ApiKey,
    retry: RetryPolicy,
    timeout: Duration,
    stream_idle_timeout: Option<Duration>,
    sleeper: Arc<dyn Sleeper>,
}

impl ClientBuilder {
    /// Sets the retry policy. Defaults to [`RetryPolicy::default`].
    #[must_use]
    pub fn retry_policy(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// Sets the time limit of one HTTP attempt, from sending the request to
    /// the end of the response body. Defaults to [`DEFAULT_TIMEOUT`].
    ///
    /// A streamed response is not held to that limit as a whole: see
    /// [`ClientBuilder::stream_idle_timeout`].
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets how long [`Client::stream_message`] waits without receiving
    /// anything: for the response to start, then between two reads of its
    /// body. Defaults to the value of [`ClientBuilder::timeout`].
    ///
    /// A stream has no limit on its total duration: a long answer is
    /// healthy as long as it keeps coming. Keep the limit generous: nothing
    /// documents how often the API sends its `ping` events, a pause of
    /// several seconds before a block is normal, and by default a tool input
    /// is sent only once each of its values is complete, so a value that is
    /// long to generate is a silence too.
    #[must_use]
    pub fn stream_idle_timeout(mut self, timeout: Duration) -> Self {
        self.stream_idle_timeout = Some(timeout);
        self
    }

    /// Replaces how the client waits between attempts. Defaults to
    /// [`TokioSleeper`].
    #[must_use]
    pub fn sleeper(mut self, sleeper: Arc<dyn Sleeper>) -> Self {
        self.sleeper = sleeper;
        self
    }

    /// Builds the client.
    ///
    /// Fails with [`Error::Config`] when the base URL is not an `http` or
    /// `https` URL, or when the API key is empty or cannot be sent as a
    /// header value.
    pub fn build(self) -> Result<Client, Error> {
        let endpoint = api_endpoint(&self.base_url, MESSAGES_PATH)?;
        let models_endpoint = api_endpoint(&self.base_url, MODELS_PATH)?;

        if self.api_key.0.is_empty() {
            return Err(Error::Config("the API key is empty".to_owned()));
        }
        let mut api_key = HeaderValue::from_str(&self.api_key.0).map_err(|_| {
            Error::Config("the API key contains characters that are not valid in a header".into())
        })?;
        api_key.set_sensitive(true);

        let mut headers = HeaderMap::new();
        headers.insert(API_KEY_HEADER, api_key);
        headers.insert(API_VERSION_HEADER, HeaderValue::from_static(API_VERSION));
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        let config_error = |error| Error::Config(format!("cannot build the HTTP client: {error}"));
        let http = reqwest::Client::builder()
            .default_headers(headers.clone())
            .timeout(self.timeout)
            .build()
            .map_err(config_error)?;
        // Streams get their own client: a read timeout instead of a limit on
        // the whole response.
        let stream_idle_timeout = self.stream_idle_timeout.unwrap_or(self.timeout);
        let stream_http = reqwest::Client::builder()
            .default_headers(headers)
            .read_timeout(stream_idle_timeout)
            .build()
            .map_err(config_error)?;

        Ok(Client {
            http,
            stream_http,
            stream_idle_timeout,
            endpoint,
            models_endpoint,
            retry: self.retry,
            sleeper: self.sleeper,
        })
    }
}

/// Resolves the endpoint at `path` (`/v1/...`) under `base_url`.
fn api_endpoint(base_url: &str, path: &str) -> Result<Url, Error> {
    let mut url = Url::parse(base_url)
        .map_err(|error| Error::Config(format!("invalid base URL `{base_url}`: {error}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::Config(format!(
            "invalid base URL `{base_url}`: the scheme must be http or https"
        )));
    }
    let path = format!("{}{path}", url.path().trim_end_matches('/'));
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// Body of a streamed request: the request with `"stream": true`.
#[derive(Serialize)]
struct StreamingBody<'a> {
    #[serde(flatten)]
    request: &'a MessagesRequest,
    stream: bool,
}

/// Client for the Claude Messages API.
///
/// Cheap to clone: clones share the connection pools.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    stream_http: reqwest::Client,
    stream_idle_timeout: Duration,
    endpoint: Url,
    models_endpoint: Url,
    retry: RetryPolicy,
    sleeper: Arc<dyn Sleeper>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("endpoint", &self.endpoint.as_str())
            .field("api_key", &"<redacted>")
            .field("retry", &self.retry)
            .field("stream_idle_timeout", &self.stream_idle_timeout)
            .field("sleeper", &self.sleeper)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// A client with the default retry policy and timeout.
    ///
    /// `base_url` is the API origin, [`DEFAULT_BASE_URL`] in production and
    /// the address of a fake server in tests. `api_key` is sent in the
    /// `x-api-key` header and is never logged.
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Result<Self, Error> {
        Self::builder(base_url, api_key).build()
    }

    /// Starts configuring a client; see [`Client::new`] for the arguments.
    pub fn builder(base_url: impl Into<String>, api_key: impl Into<String>) -> ClientBuilder {
        ClientBuilder {
            base_url: base_url.into(),
            api_key: ApiKey(api_key.into()),
            retry: RetryPolicy::default(),
            timeout: DEFAULT_TIMEOUT,
            stream_idle_timeout: None,
            sleeper: Arc::new(TokioSleeper),
        }
    }

    /// Sends the request to `POST /v1/messages` and returns the message.
    ///
    /// Failures are retried as the [`RetryPolicy`] says; the returned error
    /// is the one of the last attempt and tells how many attempts were made.
    pub async fn create_message(
        &self,
        request: &MessagesRequest,
    ) -> Result<MessagesResponse, Error> {
        let body = serde_json::to_vec(request).map_err(Error::Encode)?;
        let betas = request.beta_features();
        self.with_retries(|| self.attempt(body.clone(), &betas))
            .await
    }

    /// Sends the request to `POST /v1/messages` with `"stream": true` and
    /// returns the message as a stream, once the message has started.
    ///
    /// The [`MessageStream`] gives the text of the answer as it is written,
    /// then the same [`MessagesResponse`] that [`Client::create_message`]
    /// would have returned.
    ///
    /// # What is retried
    ///
    /// The request is retried as the [`RetryPolicy`] says, with one budget
    /// of attempts, for as long as nothing of the message exists:
    ///
    /// - before the response: a connection failure, a response that does not
    ///   start within the idle timeout, a 429 or 5xx status, exactly as for
    ///   [`Client::create_message`];
    /// - after a 200 but before the `message_start` event: an `error` event
    ///   that the API would send as a 429 or a 5xx outside streaming (an
    ///   `overloaded_error`, typically), a connection that is cut, an idle
    ///   timeout. Such a failure that outlasts the attempts, or one that
    ///   cannot be retried, is returned as [`Error::Stream`].
    ///
    /// Nothing is retried once this method has returned. From `message_start`
    /// on, the model is writing a message that the caller may be showing as
    /// it comes; a failure of the stream is returned by the
    /// [`MessageStream`] as a [`StreamError`], which holds what was received
    /// and tells whether anything was given to the caller, and the caller
    /// decides.
    ///
    /// # Timeouts
    ///
    /// A stream has no limit on its total duration. The idle timeout of the
    /// client (see [`ClientBuilder::stream_idle_timeout`]) bounds the wait
    /// for the response to start, then every wait for more of its body.
    pub async fn stream_message(&self, request: &MessagesRequest) -> Result<MessageStream, Error> {
        let body = StreamingBody {
            request,
            stream: true,
        };
        let body = serde_json::to_vec(&body).map_err(Error::Encode)?;
        let betas = request.beta_features();
        self.with_retries(|| self.open_stream(body.clone(), &betas))
            .await
    }

    /// Lists the models the key can use: `GET /v1/models`, every page.
    ///
    /// The pages are read [`MODELS_PAGE_LIMIT`] models at a time, each one
    /// after the last id of the previous one, until the API says there is no
    /// more. The models come in the order of the API, the most recent first.
    /// Each page is retried as the [`RetryPolicy`] says; a page that fails
    /// for good fails the whole list.
    pub async fn list_models(&self) -> Result<Vec<ModelEntry>, Error> {
        let mut models = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let url = models_page_url(&self.models_endpoint, after.as_deref());
            let page = self.with_retries(|| self.models_page(url.clone())).await?;
            let last = page
                .last_id
                .clone()
                .or_else(|| page.data.last().map(|model| model.id.clone()));
            models.extend(page.data);
            match last {
                // A cursor that does not move would loop for ever.
                Some(last) if page.has_more && after.as_deref() != Some(last.as_str()) => {
                    after = Some(last);
                }
                _ => return Ok(models),
            }
        }
    }

    /// One HTTP attempt of a page of `GET /v1/models`.
    async fn models_page(&self, url: Url) -> Result<ModelsPage, Box<Failure>> {
        let response = self.send(self.http.get(url)).await?;
        let status = response.status().as_u16();
        let bytes = response.bytes().await.map_err(Failure::transport)?;

        serde_json::from_slice(&bytes).map_err(|source| {
            Box::new(Failure {
                kind: FailureKind::Decode { status, source },
                retryable: false,
            })
        })
    }

    /// Runs `attempt` until it succeeds, fails for good or runs out of
    /// attempts, waiting between attempts as the retry policy says.
    async fn with_retries<T, F, Fut>(&self, mut attempt_once: F) -> Result<T, Error>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, Box<Failure>>>,
    {
        let max_attempts = self.retry.max_attempts.max(1);
        let mut attempt = 1;

        loop {
            let failure = match attempt_once().await {
                Ok(value) => return Ok(value),
                Err(failure) => failure,
            };

            let delay = if failure.retryable && attempt < max_attempts {
                self.retry
                    .delay(attempt, failure.retry_after(), random_unit())
            } else {
                None
            };
            let Some(delay) = delay else {
                return Err(failure.into_error(attempt));
            };

            tracing::warn!(
                attempt,
                max_attempts,
                delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                reason = %failure.kind,
                "Messages API request failed, retrying"
            );
            self.sleeper.sleep(delay).await;
            attempt += 1;
        }
    }

    /// One HTTP attempt of a non-streaming request.
    async fn attempt(
        &self,
        body: Vec<u8>,
        betas: &[&'static str],
    ) -> Result<MessagesResponse, Box<Failure>> {
        let response = self.send(self.post(&self.http, body, betas)).await?;
        let status = response.status().as_u16();
        let bytes = response.bytes().await.map_err(Failure::transport)?;

        serde_json::from_slice(&bytes).map_err(|source| {
            Box::new(Failure {
                kind: FailureKind::Decode { status, source },
                retryable: false,
            })
        })
    }

    /// One HTTP attempt of a streaming request, up to `message_start`.
    async fn open_stream(
        &self,
        body: Vec<u8>,
        betas: &[&'static str],
    ) -> Result<MessageStream, Box<Failure>> {
        let response = self.send(self.post(&self.stream_http, body, betas)).await?;
        let mut stream = MessageStream::new(response, self.stream_idle_timeout);
        match stream.start().await {
            Ok(()) => Ok(stream),
            Err(error) => Err(Box::new(Failure {
                retryable: error.is_transient(),
                kind: FailureKind::Stream(error),
            })),
        }
    }

    /// A `POST /v1/messages` of `body` on `http`.
    fn post(
        &self,
        http: &reqwest::Client,
        body: Vec<u8>,
        betas: &[&'static str],
    ) -> reqwest::RequestBuilder {
        let request = http.post(self.endpoint.clone()).body(body);
        if betas.is_empty() {
            request
        } else {
            request.header(BETA_HEADER, betas.join(","))
        }
    }

    /// Sends the request and returns the response when its status is a
    /// success; an error status is read and returned as the failure it
    /// describes.
    async fn send(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, Box<Failure>> {
        let response = request.send().await.map_err(Failure::transport)?;
        if response.status().is_success() {
            return Ok(response);
        }

        let status = response.status().as_u16();
        let headers = response.headers();
        let retry_after = header_str(headers, RETRY_AFTER_HEADER).and_then(parse_retry_after);
        let should_retry = header_str(headers, SHOULD_RETRY_HEADER).and_then(parse_should_retry);
        let request_id = header_str(headers, REQUEST_ID_HEADER).map(str::to_owned);

        let bytes = response.bytes().await.map_err(Failure::transport)?;

        let body = ErrorBody::parse(&bytes, status);
        let retryable = is_retryable_status(status, should_retry, body.error_code.as_deref());
        Err(Box::new(Failure {
            kind: FailureKind::Status {
                status,
                retry_after,
                request_id: body.request_id.or(request_id),
                error_type: body.error_type,
                message: body.message,
                error_code: body.error_code,
            },
            retryable,
        }))
    }
}

/// The URL of one page of `GET /v1/models`: [`MODELS_PAGE_LIMIT`] models,
/// after the model `after` when it is not the first page.
fn models_page_url(endpoint: &Url, after: Option<&str>) -> Url {
    let mut url = endpoint.clone();
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("limit", &MODELS_PAGE_LIMIT.to_string());
        if let Some(after) = after {
            query.append_pair("after_id", after);
        }
    }
    url
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

/// A connection failure, a timeout or an interrupted body can succeed on the
/// next attempt; a request that could not even be built cannot.
fn is_transient(error: &reqwest::Error) -> bool {
    error.is_timeout() || error.is_connect() || error.is_request() || error.is_body()
}

/// What the client keeps of an error response body.
struct ErrorBody {
    error_type: Option<String>,
    message: String,
    error_code: Option<String>,
    request_id: Option<String>,
}

impl ErrorBody {
    /// Reads the documented shape
    /// `{"type": "error", "error": {"type", "message", "details"}, "request_id"}`.
    /// Anything else (an error page from a proxy, an empty body) is kept as a
    /// plain message.
    fn parse(bytes: &[u8], status: u16) -> Self {
        let json: Option<Value> = serde_json::from_slice(bytes).ok();
        let text = |value: &Value, key: &str| value.get(key)?.as_str().map(str::to_owned);

        if let Some(error) = json.as_ref().and_then(|json| json.get("error")) {
            if let (Some(error_type), Some(message)) = (text(error, "type"), text(error, "message"))
            {
                return Self {
                    error_type: Some(error_type),
                    message,
                    error_code: error
                        .get("details")
                        .and_then(|details| text(details, "error_code")),
                    request_id: json.as_ref().and_then(|json| text(json, "request_id")),
                };
            }
        }

        let raw = String::from_utf8_lossy(bytes);
        let raw = raw.trim();
        let message = if raw.is_empty() {
            format!("HTTP {status} with an empty body")
        } else {
            raw.chars().take(RAW_MESSAGE_MAX_CHARS).collect()
        };
        Self {
            error_type: None,
            message,
            error_code: None,
            request_id: None,
        }
    }
}

/// A failed attempt, before the number of attempts is known.
struct Failure {
    kind: FailureKind,
    retryable: bool,
}

enum FailureKind {
    Transport(reqwest::Error),
    Decode {
        status: u16,
        source: serde_json::Error,
    },
    Status {
        status: u16,
        retry_after: Option<Duration>,
        request_id: Option<String>,
        error_type: Option<String>,
        message: String,
        error_code: Option<String>,
    },
    /// The stream of a 200 response failed before `message_start`.
    Stream(StreamError),
}

/// Short description for the retry log line. Holds no request content.
impl fmt::Display for FailureKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(error) if error.is_timeout() => f.write_str("timeout"),
            Self::Transport(_) => f.write_str("transport error"),
            Self::Decode { status, .. } => write!(f, "undecodable body (HTTP {status})"),
            Self::Status {
                status, error_type, ..
            } => match error_type {
                Some(error_type) => write!(f, "HTTP {status} {error_type}"),
                None => write!(f, "HTTP {status}"),
            },
            Self::Stream(error) => match error.error_type() {
                Some(error_type) => write!(f, "stream failure before the message ({error_type})"),
                None => f.write_str("stream failure before the message"),
            },
        }
    }
}

impl Failure {
    fn transport(error: reqwest::Error) -> Box<Self> {
        Box::new(Self {
            retryable: is_transient(&error),
            kind: FailureKind::Transport(error),
        })
    }

    fn retry_after(&self) -> Option<Duration> {
        match &self.kind {
            FailureKind::Status { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    fn into_error(self, attempts: u32) -> Error {
        match self.kind {
            FailureKind::Transport(source) => Error::Transport { source, attempts },
            FailureKind::Decode { status, source } => Error::Decode {
                status,
                source,
                attempts,
            },
            FailureKind::Status {
                status: 429,
                retry_after,
                request_id,
                message,
                error_code,
                ..
            } => Error::RateLimited {
                message,
                error_code,
                retry_after,
                request_id,
                attempts,
            },
            FailureKind::Status {
                status,
                request_id,
                error_type,
                message,
                error_code,
                ..
            } => Error::Api {
                status,
                error_type,
                message,
                error_code,
                request_id,
                attempts,
            },
            FailureKind::Stream(source) => Error::Stream { source, attempts },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "sk-ant-test-0123456789";

    fn config_message(result: Result<Client, Error>) -> String {
        match result {
            Err(Error::Config(message)) => message,
            other => panic!("expected a configuration error, got {other:?}"),
        }
    }

    #[test]
    fn endpoint_is_the_messages_path_under_the_base_url() {
        let cases = [
            (DEFAULT_BASE_URL, "https://api.anthropic.com/v1/messages"),
            (
                "https://api.anthropic.com/",
                "https://api.anthropic.com/v1/messages",
            ),
            ("http://127.0.0.1:8080", "http://127.0.0.1:8080/v1/messages"),
            (
                "http://gateway.local/claude/",
                "http://gateway.local/claude/v1/messages",
            ),
            (
                "http://gateway.local/claude?x=1#top",
                "http://gateway.local/claude/v1/messages",
            ),
        ];
        for (base_url, endpoint) in cases {
            assert_eq!(
                api_endpoint(base_url, MESSAGES_PATH).unwrap().as_str(),
                endpoint
            );
        }
    }

    #[test]
    fn models_pages_ask_for_the_limit_after_the_last_model_seen() {
        let endpoint = api_endpoint("http://gateway.local/claude/", MODELS_PATH).unwrap();

        assert_eq!(
            models_page_url(&endpoint, None).as_str(),
            "http://gateway.local/claude/v1/models?limit=100"
        );
        assert_eq!(
            models_page_url(&endpoint, Some("claude-opus-5-5")).as_str(),
            "http://gateway.local/claude/v1/models?limit=100&after_id=claude-opus-5-5"
        );
    }

    #[test]
    fn invalid_base_urls_are_configuration_errors() {
        assert!(config_message(Client::new("not a url", KEY)).contains("invalid base URL"));
        assert!(config_message(Client::new("ftp://example.com", KEY)).contains("http or https"));
    }

    #[test]
    fn unusable_api_keys_are_configuration_errors_that_do_not_show_the_key() {
        assert!(config_message(Client::new(DEFAULT_BASE_URL, "")).contains("empty"));

        let message = config_message(Client::new(DEFAULT_BASE_URL, "sk-ant-secret\nx"));
        assert!(message.contains("not valid in a header"));
        assert!(!message.contains("sk-ant-secret"));
    }

    #[test]
    fn debug_output_never_shows_the_api_key() {
        let builder = Client::builder(DEFAULT_BASE_URL, KEY);
        let client = builder.clone().build().unwrap();

        for output in [format!("{builder:?}"), format!("{client:?}")] {
            assert!(!output.contains(KEY), "{output}");
            assert!(output.contains("<redacted>"), "{output}");
        }
        assert!(format!("{client:?}").contains("https://api.anthropic.com/v1/messages"));
    }

    #[test]
    fn builder_overrides_the_defaults() {
        let builder = Client::builder(DEFAULT_BASE_URL, KEY);
        assert_eq!(builder.retry, RetryPolicy::default());
        assert_eq!(builder.timeout, DEFAULT_TIMEOUT);
        assert_eq!(builder.stream_idle_timeout, None);

        let builder = builder
            .retry_policy(RetryPolicy::none())
            .timeout(Duration::from_secs(5))
            .sleeper(Arc::new(TokioSleeper));
        assert_eq!(builder.retry, RetryPolicy::none());
        assert_eq!(builder.timeout, Duration::from_secs(5));
        assert_eq!(builder.build().unwrap().retry, RetryPolicy::none());
    }

    #[test]
    fn stream_idle_timeout_defaults_to_the_request_timeout() {
        let builder = Client::builder(DEFAULT_BASE_URL, KEY).timeout(Duration::from_secs(5));
        assert_eq!(
            builder.clone().build().unwrap().stream_idle_timeout,
            Duration::from_secs(5)
        );

        let client = builder
            .stream_idle_timeout(Duration::from_secs(90))
            .build()
            .unwrap();
        assert_eq!(client.stream_idle_timeout, Duration::from_secs(90));
    }

    #[test]
    fn streaming_body_is_the_request_with_stream_set() {
        let request = MessagesRequest::new(
            "claude-haiku-5-5",
            16,
            vec![crate::types::Message::user("Hi")],
        );

        let body = serde_json::to_string(&StreamingBody {
            request: &request,
            stream: true,
        })
        .unwrap();

        assert_eq!(
            body,
            r#"{"model":"claude-haiku-5-5","max_tokens":16,"messages":[{"role":"user","content":[{"type":"text","text":"Hi"}]}],"stream":true}"#
        );
    }

    #[test]
    fn documented_error_body_is_parsed() {
        let body = ErrorBody::parse(
            include_bytes!("../tests/fixtures/error_spend_limit.json"),
            429,
        );

        assert_eq!(body.error_type.as_deref(), Some("rate_limit_error"));
        assert!(body
            .message
            .starts_with("You have reached your API usage limits"));
        assert_eq!(
            body.error_code.as_deref(),
            Some("enforced_spend_limit_reached")
        );
        assert_eq!(
            body.request_id.as_deref(),
            Some("req_018EeWyXxfu5pfWkrYcMdjWG")
        );
    }

    #[test]
    fn other_error_bodies_are_kept_as_a_bounded_message() {
        let html = ErrorBody::parse(b"  <html>Bad Gateway</html>\n", 502);
        assert_eq!(html.error_type, None);
        assert_eq!(html.message, "<html>Bad Gateway</html>");

        let empty = ErrorBody::parse(b"", 503);
        assert_eq!(empty.message, "HTTP 503 with an empty body");

        let other_json = ErrorBody::parse(br#"{"error": "nope"}"#, 500);
        assert_eq!(other_json.error_type, None);
        assert_eq!(other_json.message, r#"{"error": "nope"}"#);

        let long = ErrorBody::parse("é".repeat(2000).as_bytes(), 500);
        assert_eq!(long.message.chars().count(), RAW_MESSAGE_MAX_CHARS);
    }
}
