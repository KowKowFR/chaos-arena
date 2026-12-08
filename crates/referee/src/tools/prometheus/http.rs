//! [`Prometheus`] over HTTP, on `reqwest`.

use std::error::Error as _;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use url::Url;

use super::wire::{form_body, parse_answer};
use super::{Prometheus, PrometheusError, QueryResult};

/// Path of the instant query endpoint, under the base URL.
const QUERY_PATH: &str = "/api/v1/query";

/// Time added to the evaluation timeout for the whole HTTP exchange, so that
/// Prometheus reports its own timeout before the client gives up.
const TRANSPORT_MARGIN: Duration = Duration::from_secs(2);

/// Time allowed to open a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// The real [`Prometheus`]: `POST /api/v1/query` with a form body.
///
/// POST rather than GET so that a long expression never meets a limit on the
/// length of a URL; the API accepts both.
#[derive(Debug, Clone)]
pub struct HttpPrometheus {
    http: reqwest::Client,
    endpoint: Url,
    timeout: Duration,
    max_series: usize,
}

impl HttpPrometheus {
    /// Evaluation timeout of a query unless [`with_timeout`](Self::with_timeout)
    /// says otherwise: a third of what Prometheus allows in the cluster, so
    /// that a heavy query from Blue fails long before it can starve the
    /// scoring loop.
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

    /// Most series of one answer the client reads.
    pub const MAX_SERIES: usize = 1_000;

    /// Most bytes of one answer the client reads.
    pub const MAX_ANSWER_BYTES: usize = 8 * 1024 * 1024;

    /// A client for the Prometheus server at `base_url`, e.g.
    /// `http://kube-prometheus-stack-prometheus.monitoring.svc.cluster.local:9090`.
    /// A path in the base URL is kept as a prefix (a Prometheus served under
    /// `/prometheus`).
    ///
    /// Nothing is sent: an unreachable server shows up at the first query.
    ///
    /// # Errors
    ///
    /// [`PrometheusError::Config`] when the URL is not `http` or `https`,
    /// has no host, or the HTTP client cannot be built.
    pub fn new(base_url: &Url) -> Result<Self, PrometheusError> {
        let endpoint = endpoint(base_url)?;
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .map_err(|error| {
                PrometheusError::Config(format!("cannot build the HTTP client: {error}"))
            })?;
        Ok(Self {
            http,
            endpoint,
            timeout: Self::DEFAULT_TIMEOUT,
            max_series: Self::MAX_SERIES,
        })
    }

    /// The same client with another evaluation timeout, e.g. a shorter one
    /// for a loop that polls every 2 s. Prometheus caps it at its own limit.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The URL queries are sent to.
    #[must_use]
    pub fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    async fn send(&self, query: &str) -> Result<(u16, Vec<u8>), PrometheusError> {
        let total = self.timeout + TRANSPORT_MARGIN;
        let mut response = self
            .http
            .post(self.endpoint.clone())
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(ACCEPT, "application/json")
            .timeout(total)
            .body(form_body(query, self.timeout, self.max_series))
            .send()
            .await
            .map_err(|error| transport_error(error, total))?;

        let status = response.status().as_u16();
        let limit = Self::MAX_ANSWER_BYTES;
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(PrometheusError::TooLarge { limit });
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| transport_error(error, total))?
        {
            if body.len() + chunk.len() > limit {
                return Err(PrometheusError::TooLarge { limit });
            }
            body.extend_from_slice(&chunk);
        }
        Ok((status, body))
    }
}

#[async_trait]
impl Prometheus for HttpPrometheus {
    async fn query(&self, query: &str) -> Result<QueryResult, PrometheusError> {
        let (status, body) = self.send(query).await?;
        parse_answer(status, &body, self.max_series)
    }
}

/// The query endpoint under `base_url`.
fn endpoint(base_url: &Url) -> Result<Url, PrometheusError> {
    if !matches!(base_url.scheme(), "http" | "https") || base_url.host_str().is_none() {
        return Err(PrometheusError::Config(format!(
            "`{base_url}` is not an http or https URL with a host"
        )));
    }
    let mut url = base_url.clone();
    url.set_query(None);
    url.set_fragment(None);
    url.set_path(&format!(
        "{}{QUERY_PATH}",
        base_url.path().trim_end_matches('/')
    ));
    Ok(url)
}

/// A failure of the exchange, without the URL (it names the internal
/// address of Prometheus), with the causes that `reqwest` keeps apart.
fn transport_error(error: reqwest::Error, total: Duration) -> PrometheusError {
    if error.is_timeout() {
        return PrometheusError::Timeout(total);
    }
    let error = error.without_url();
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    PrometheusError::Unreachable(message)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;
    use url::Url;
    use wiremock::matchers::{body_string_contains, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{endpoint, HttpPrometheus};
    use crate::tools::prometheus::{Prometheus, PrometheusError, QueryData, Sample};

    fn url(text: &str) -> Url {
        text.parse().unwrap()
    }

    async fn client(server: &MockServer) -> HttpPrometheus {
        HttpPrometheus::new(&url(&server.uri())).unwrap()
    }

    #[test]
    fn the_endpoint_is_under_the_base_url() {
        let cases = [
            (
                "http://kube-prometheus-stack-prometheus.monitoring.svc.cluster.local:9090",
                "http://kube-prometheus-stack-prometheus.monitoring.svc.cluster.local:9090/api/v1/query",
            ),
            ("http://localhost:9090/", "http://localhost:9090/api/v1/query"),
            (
                "https://example.com/prometheus/?x=1#top",
                "https://example.com/prometheus/api/v1/query",
            ),
        ];

        for (base, expected) in cases {
            assert_eq!(endpoint(&url(base)).unwrap().as_str(), expected);
        }
    }

    #[test]
    fn a_base_url_that_is_not_http_is_refused() {
        for base in [
            "ftp://example.com",
            "file:///tmp/prometheus",
            "unix:/run/prometheus.sock",
        ] {
            assert!(
                matches!(
                    HttpPrometheus::new(&url(base)),
                    Err(PrometheusError::Config(_))
                ),
                "{base}"
            );
        }
    }

    #[test]
    fn the_timeout_can_be_changed() {
        let client = HttpPrometheus::new(&url("http://localhost:9090")).unwrap();

        assert_eq!(client.timeout, HttpPrometheus::DEFAULT_TIMEOUT);
        assert_eq!(
            client.with_timeout(Duration::from_secs(1)).timeout,
            Duration::from_secs(1)
        );
    }

    #[tokio::test]
    async fn a_query_is_posted_as_a_form_with_its_limits() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/v1/query"))
            .and(header("content-type", "application/x-www-form-urlencoded"))
            .and(body_string_contains("query=slo%3Agateway_error_rate%3A30s"))
            .and(body_string_contains("timeout=10000ms"))
            .and(body_string_contains("limit=1001"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "success",
                "data": {
                    "resultType": "vector",
                    "result": [{ "metric": {}, "value": [1_767_229_200.0, "0.041"] }]
                }
            })))
            .expect(1)
            .mount(&server)
            .await;

        let result = client(&server)
            .await
            .query("slo:gateway_error_rate:30s")
            .await
            .unwrap();

        assert_eq!(
            result.data,
            QueryData::Vector(vec![Sample::float(&[], 0.041)])
        );
        assert_eq!(result.single_value(), Some(0.041));
    }

    #[tokio::test]
    async fn a_bad_query_returns_the_error_of_prometheus() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({
                "status": "error",
                "errorType": "bad_data",
                "error": "invalid parameter \"query\": 1:4: parse error: unexpected end of input"
            })))
            .mount(&server)
            .await;

        let error = client(&server).await.query("sum(").await.unwrap_err();

        assert_eq!(
            error,
            PrometheusError::Query {
                error_type: "bad_data".to_owned(),
                message: "invalid parameter \"query\": 1:4: parse error: unexpected end of input"
                    .to_owned(),
            }
        );
    }

    #[tokio::test]
    async fn a_timeout_of_prometheus_is_a_query_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(503).set_body_json(json!({
                "status": "error",
                "errorType": "timeout",
                "error": "query timed out in expression evaluation"
            })))
            .mount(&server)
            .await;

        let error = client(&server).await.query("up").await.unwrap_err();

        assert!(
            matches!(&error, PrometheusError::Query { error_type, .. } if error_type == "timeout"),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_server_that_does_not_answer_in_time_is_a_timeout() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "status": "success", "data": { "resultType": "scalar", "result": [1.0, "1"] } }))
                    .set_delay(Duration::from_secs(5)),
            )
            .mount(&server)
            .await;
        let client = client(&server)
            .await
            .with_timeout(Duration::from_millis(100));

        let error = client.query("up").await.unwrap_err();

        assert_eq!(
            error,
            PrometheusError::Timeout(Duration::from_millis(2_100))
        );
    }

    #[tokio::test]
    async fn an_unreachable_server_is_reported_without_its_address() {
        // A port nothing listens on: bind one, then free it.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let client = HttpPrometheus::new(&url(&format!("http://{address}"))).unwrap();

        let error = client.query("up").await.unwrap_err();

        let PrometheusError::Unreachable(message) = &error else {
            panic!("{error:?}")
        };
        assert!(!message.contains(&address.to_string()), "{message}");
        assert!(!message.contains("api/v1/query"), "{message}");
    }

    #[tokio::test]
    async fn a_proxy_error_page_is_a_status_error() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
            .mount(&server)
            .await;

        let error = client(&server).await.query("up").await.unwrap_err();

        assert_eq!(
            error,
            PrometheusError::Status {
                status: 502,
                body: "Bad Gateway".to_owned(),
            }
        );
    }

    #[tokio::test]
    async fn an_answer_larger_than_the_limit_is_not_read() {
        let server = MockServer::start().await;
        let huge = "x".repeat(HttpPrometheus::MAX_ANSWER_BYTES + 1);
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(huge))
            .mount(&server)
            .await;

        let error = client(&server).await.query("up").await.unwrap_err();

        assert_eq!(
            error,
            PrometheusError::TooLarge {
                limit: HttpPrometheus::MAX_ANSWER_BYTES
            }
        );
    }

    /// Runs against a real Prometheus when `REFEREE_TEST_PROMETHEUS_URL`
    /// points at one that scrapes itself (`job="prometheus"`), for example
    /// the official binary started with its default `prometheus.yml`.
    #[tokio::test]
    #[ignore = "needs a running Prometheus: set REFEREE_TEST_PROMETHEUS_URL"]
    async fn against_a_real_prometheus() {
        let base = std::env::var("REFEREE_TEST_PROMETHEUS_URL").unwrap();
        let client = HttpPrometheus::new(&url(&base)).unwrap();

        let up = client.query("up{job=\"prometheus\"}").await.unwrap();
        assert_eq!(up.single_value(), Some(1.0), "{up:?}");

        let scalar = client.query("scalar(vector(0.25))").await.unwrap();
        assert_eq!(scalar.data, QueryData::Scalar(0.25));

        let range = client.query("up{job=\"prometheus\"}[1m]").await.unwrap();
        assert!(
            matches!(range.data, QueryData::Matrix(ref series) if series.len() == 1),
            "{range:?}"
        );

        let error = client.query("sum(").await.unwrap_err();
        assert!(
            matches!(&error, PrometheusError::Query { error_type, .. } if error_type == "bad_data"),
            "{error:?}"
        );

        let many = client.query("{__name__=~\"prometheus_.+\"}").await.unwrap();
        assert!(
            many.truncated
                || matches!(many.data, QueryData::Vector(ref s) if s.len() <= HttpPrometheus::MAX_SERIES)
        );
    }
}
