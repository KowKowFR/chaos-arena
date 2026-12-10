//! Reverse proxy to the `tasks` service.
//!
//! A proxied request keeps its method, path, query string, end-to-end headers
//! and body. The upstream answer is returned as is: same status, same
//! end-to-end headers, same body. The gateway only answers on its own when no
//! complete upstream answer exists: 504 on a timeout, 502 on any other failure.

use std::error::Error as StdError;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::{CONNECTION, CONTENT_LENGTH, HOST};
use axum::http::{HeaderMap, HeaderName, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Json;
use observability::{CheckError, ReadinessCheck, HEALTH_PATH};
use reqwest::Url;
use serde_json::json;

use crate::peers::{self, PeerPool};

/// Headers that describe one connection and never travel through a proxy
/// (RFC 9110, section 7.6.1).
const HOP_BY_HOP_HEADERS: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// The HTTP client could not be built.
#[derive(Debug, thiserror::Error)]
#[error("failed to build the HTTP client for the tasks service")]
pub struct ClientError(#[source] reqwest::Error);

/// HTTP client for the `tasks` service.
#[derive(Debug, Clone)]
pub struct TasksClient {
    http: reqwest::Client,
    base_url: Url,
    timeout: Duration,
    /// The copies of `tasks`, when the gateway calls them one by one.
    peers: Option<Arc<PeerPool>>,
}

/// Answer of the `tasks` service, read completely.
#[derive(Debug)]
struct UpstreamResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

/// Why a call to the `tasks` service produced no answer.
#[derive(Debug, thiserror::Error)]
enum ForwardError {
    #[error("the tasks service did not answer in time")]
    Timeout(#[source] reqwest::Error),
    #[error("the tasks service could not be reached")]
    Unavailable(#[source] reqwest::Error),
}

impl From<reqwest::Error> for ForwardError {
    fn from(err: reqwest::Error) -> Self {
        // The error is logged: drop the URL it quotes, whose query string
        // may hold a secret of the client.
        let err = err.without_url();
        if err.is_timeout() {
            Self::Timeout(err)
        } else {
            Self::Unavailable(err)
        }
    }
}

impl TasksClient {
    /// Builds a client that sends requests under `base_url` and gives up on a
    /// call after `timeout`, measured from connecting to the last byte of the
    /// response body.
    ///
    /// Redirects are not followed, so the caller sees the upstream answer
    /// itself, and proxy settings of the environment are ignored.
    pub fn new(base_url: Url, timeout: Duration) -> Result<Self, ClientError> {
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(ClientError)?;
        Ok(Self {
            http,
            base_url,
            timeout,
            peers: None,
        })
    }

    /// Calls the copies of `peers` one by one instead of the `tasks`
    /// service (see [`crate::peers`]).
    #[must_use]
    pub fn with_peers(mut self, peers: Arc<PeerPool>) -> Self {
        self.peers = Some(peers);
        self
    }

    async fn forward(
        &self,
        method: Method,
        uri: &Uri,
        headers: &HeaderMap,
        body: Bytes,
    ) -> Result<UpstreamResponse, ForwardError> {
        let mut headers = end_to_end_headers(headers);
        // The client sets both from the target URL and the body it sends.
        headers.remove(HOST);
        headers.remove(CONTENT_LENGTH);

        let candidates = self
            .peers
            .as_ref()
            .map(|peers| peers.candidates(Instant::now()))
            .unwrap_or_default();
        if candidates.is_empty() {
            let url = target_url(&self.base_url, uri);
            return self.send(method, url, headers, body, self.timeout).await;
        }

        // One copy after the other: a failing copy is set aside and the
        // next one gets the request.
        let attempt_timeout = self.timeout.min(peers::ATTEMPT_TIMEOUT);
        let mut last: Option<Result<UpstreamResponse, ForwardError>> = None;
        for peer in candidates {
            let Ok(base) = Url::parse(&format!("http://{peer}")) else {
                continue;
            };
            let url = target_url(&base, uri);
            let result = self
                .send(
                    method.clone(),
                    url,
                    headers.clone(),
                    body.clone(),
                    attempt_timeout,
                )
                .await;
            let failed = match &result {
                Ok(upstream) => upstream.status.is_server_error(),
                Err(_) => true,
            };
            if !failed {
                return result;
            }
            if let Some(peers) = &self.peers {
                peers.eject(peer, Instant::now());
            }
            last = Some(result);
        }
        match last {
            Some(result) => result,
            None => {
                let url = target_url(&self.base_url, uri);
                self.send(method, url, headers, body, self.timeout).await
            }
        }
    }

    async fn send(
        &self,
        method: Method,
        url: Url,
        headers: HeaderMap,
        body: Bytes,
        timeout: Duration,
    ) -> Result<UpstreamResponse, ForwardError> {
        let response = self
            .http
            .request(method, url)
            .headers(headers)
            .body(body)
            .timeout(timeout)
            .send()
            .await?;
        let status = response.status();
        let headers = end_to_end_headers(response.headers());
        let body = response.bytes().await?;
        Ok(UpstreamResponse {
            status,
            headers,
            body,
        })
    }
}

/// The gateway is ready when the `tasks` service is reachable: its liveness
/// probe answers. The call goes through the connection pool of the proxied
/// requests and is never retried.
#[async_trait]
impl ReadinessCheck for TasksClient {
    fn dependency(&self) -> &'static str {
        "tasks"
    }

    async fn check(&self) -> Result<(), CheckError> {
        let url = target_url(&self.base_url, &Uri::from_static(HEALTH_PATH));
        let response = self.http.get(url).send().await.map_err(|err| {
            CheckError::new(if err.is_timeout() {
                "no answer in time"
            } else if err.is_connect() {
                "connection failed"
            } else {
                "request failed"
            })
        })?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(CheckError::new(format!("answered {}", status.as_u16())))
        }
    }
}

/// Handler of every proxied route.
pub(crate) async fn forward(
    State(tasks): State<TasksClient>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    match tasks.forward(method, &uri, &headers, body).await {
        Ok(upstream) => {
            let mut response = Response::new(Body::from(upstream.body));
            *response.status_mut() = upstream.status;
            *response.headers_mut() = upstream.headers;
            response
        }
        Err(err) => {
            // The request id, the method and the route come with the span of
            // the request.
            let source: &(dyn StdError + 'static) = &err;
            tracing::warn!(
                error = source,
                timeout_ms = tasks.timeout.as_millis(),
                "upstream call failed"
            );
            match err {
                ForwardError::Timeout(_) => gateway_error(
                    StatusCode::GATEWAY_TIMEOUT,
                    "upstream_timeout",
                    "the tasks service did not answer in time",
                ),
                ForwardError::Unavailable(_) => gateway_error(
                    StatusCode::BAD_GATEWAY,
                    "upstream_unavailable",
                    "the tasks service could not be reached",
                ),
            }
        }
    }
}

/// An answer produced by the gateway itself, not by the upstream.
fn gateway_error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": code, "message": message }))).into_response()
}

/// URL of the upstream resource for a request received on `uri`: the path of
/// the request is appended to the base URL and the query string is kept.
fn target_url(base_url: &Url, uri: &Uri) -> Url {
    let mut url = base_url.clone();
    let prefix = base_url.path().trim_end_matches('/');
    url.set_path(&format!("{prefix}{}", uri.path()));
    url.set_query(uri.query());
    url
}

/// Copies `headers` without the hop-by-hop ones: the standard set and any
/// header listed in `Connection`.
fn end_to_end_headers(headers: &HeaderMap) -> HeaderMap {
    let listed_in_connection: Vec<HeaderName> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| HeaderName::from_bytes(name.trim().as_bytes()).ok())
        .collect();

    let mut kept = HeaderMap::with_capacity(headers.len());
    for (name, value) in headers {
        if HOP_BY_HOP_HEADERS.contains(&name.as_str()) || listed_in_connection.contains(name) {
            continue;
        }
        kept.append(name.clone(), value.clone());
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(value: &str) -> Url {
        Url::parse(value).unwrap()
    }

    fn uri(value: &str) -> Uri {
        value.parse().unwrap()
    }

    #[test]
    fn the_client_builds_with_a_base_url_and_a_timeout() {
        let client =
            TasksClient::new(url("http://tasks:8080"), Duration::from_millis(500)).unwrap();

        assert_eq!(client.base_url.as_str(), "http://tasks:8080/");
        assert_eq!(client.timeout, Duration::from_millis(500));
    }

    #[test]
    fn the_target_url_keeps_the_path_and_the_query_string() {
        let base = url("http://tasks:8080");

        assert_eq!(
            target_url(&base, &uri("/api/tasks")).as_str(),
            "http://tasks:8080/api/tasks"
        );
        assert_eq!(
            target_url(&base, &uri("/api/tasks/42?fields=id,title&q=a%20b%2Fc")).as_str(),
            "http://tasks:8080/api/tasks/42?fields=id,title&q=a%20b%2Fc"
        );
    }

    #[test]
    fn the_target_url_is_appended_to_a_base_url_with_a_path() {
        for base in ["http://tasks:8080/internal", "http://tasks:8080/internal/"] {
            assert_eq!(
                target_url(&url(base), &uri("/api/tasks?done=true")).as_str(),
                "http://tasks:8080/internal/api/tasks?done=true"
            );
        }
    }

    #[test]
    fn hop_by_hop_headers_are_dropped_and_the_others_kept() {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("accept", "application/json"),
            ("authorization", "Bearer token"),
            ("connection", "keep-alive, x-session-hint"),
            ("content-type", "application/json"),
            ("keep-alive", "timeout=5"),
            ("proxy-authorization", "Basic abc"),
            ("te", "trailers"),
            ("transfer-encoding", "chunked"),
            ("upgrade", "websocket"),
            ("x-request-id", "abc-123"),
            ("x-session-hint", "1"),
        ] {
            headers.insert(name, value.parse().unwrap());
        }

        let kept = end_to_end_headers(&headers);

        let mut names: Vec<&str> = kept.keys().map(HeaderName::as_str).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["accept", "authorization", "content-type", "x-request-id"]
        );
    }

    #[test]
    fn repeated_headers_keep_every_value() {
        let mut headers = HeaderMap::new();
        headers.append("accept", "application/json".parse().unwrap());
        headers.append("accept", "text/plain".parse().unwrap());

        let kept = end_to_end_headers(&headers);

        let values: Vec<_> = kept.get_all("accept").iter().collect();
        assert_eq!(values, ["application/json", "text/plain"]);
    }

    #[test]
    fn gateway_errors_are_json_objects_with_a_code() {
        let response = gateway_error(StatusCode::BAD_GATEWAY, "upstream_unavailable", "down");

        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/json"
        );
    }
}
