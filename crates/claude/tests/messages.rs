//! Client behaviour against a local fake of `POST /v1/messages`.
//!
//! The bodies in `tests/fixtures/` are not recordings yet: no API key exists
//! for the project so far. They are transcribed from the shapes and examples
//! of the API reference (Messages, Errors, Rate limits) and must be replaced
//! by real recordings once the project key is available.
//! `message_future_fields.json` is synthetic on purpose: it holds a block
//! type, a stop reason and fields that no API version defines.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::Future;
use std::net::TcpListener;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use claude::{
    CacheControl, Client, Error, Message, MessagesRequest, RetryPolicy, Sleeper, StopReason,
    TextBlock, ThinkingConfig, ThinkingDisplay, API_VERSION,
};
use serde_json::Value;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const API_KEY: &str = "sk-ant-test-0123456789";

const MESSAGE_SUCCESS: &str = include_str!("fixtures/message_success.json");
const MESSAGE_FUTURE_FIELDS: &str = include_str!("fixtures/message_future_fields.json");
const REQUEST_BASIC: &str = include_str!("fixtures/request_basic.json");
const ERROR_INVALID_REQUEST: &str = include_str!("fixtures/error_invalid_request.json");
const ERROR_AUTHENTICATION: &str = include_str!("fixtures/error_authentication.json");
const ERROR_NOT_FOUND: &str = include_str!("fixtures/error_not_found.json");
const ERROR_RATE_LIMIT: &str = include_str!("fixtures/error_rate_limit.json");
const ERROR_SPEND_LIMIT: &str = include_str!("fixtures/error_spend_limit.json");
const ERROR_API: &str = include_str!("fixtures/error_api.json");
const ERROR_OVERLOADED: &str = include_str!("fixtures/error_overloaded.json");

/// Records the waits the client asks for and returns at once.
#[derive(Debug, Default)]
struct RecordingSleeper {
    waits: Mutex<Vec<Duration>>,
}

impl RecordingSleeper {
    fn waits(&self) -> Vec<Duration> {
        self.waits.lock().unwrap().clone()
    }
}

impl Sleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        self.waits.lock().unwrap().push(duration);
        Box::pin(std::future::ready(()))
    }
}

/// Backoff of 100 ms, 200 ms, 400 ms... without jitter, so waits are exact.
fn exact_policy(max_attempts: u32) -> RetryPolicy {
    RetryPolicy {
        max_attempts,
        initial_backoff: Duration::from_millis(100),
        jitter: 0.0,
        ..RetryPolicy::default()
    }
}

fn client(base_url: &str, policy: RetryPolicy) -> (Client, Arc<RecordingSleeper>) {
    let sleeper = Arc::new(RecordingSleeper::default());
    let client = Client::builder(base_url, API_KEY)
        .retry_policy(policy)
        .sleeper(sleeper.clone())
        .build()
        .unwrap();
    (client, sleeper)
}

fn request() -> MessagesRequest {
    MessagesRequest::new(
        "claude-opus-5-5",
        1024,
        vec![
            Message::user("The checkout service is down."),
            Message::assistant("Checking the pods."),
            Message::user("Go on."),
        ],
    )
    .system("You are the on-call engineer.")
    .stop_sequences(["DONE"])
}

fn json(status: u16, body: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_raw(body, "application/json")
}

/// Mounts a response served for every request.
async fn always(server: &MockServer, response: ResponseTemplate, expected_requests: u64) {
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(response)
        .expect(expected_requests)
        .mount(server)
        .await;
}

/// Mounts a response served `times` times; later requests fall through to the
/// mocks mounted after it.
async fn first(server: &MockServer, response: ResponseTemplate, times: u64) {
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(response)
        .up_to_n_times(times)
        .expect(times)
        .mount(server)
        .await;
}

#[tokio::test]
async fn successful_message_is_returned_typed() {
    let server = MockServer::start().await;
    always(&server, json(200, MESSAGE_SUCCESS), 1).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let response = client.create_message(&request()).await.unwrap();

    assert_eq!(response.id, "msg_013Zva2CMHLNnXjNJJKqJ2EF");
    assert_eq!(response.model, "claude-opus-5-5");
    assert_eq!(response.text(), "Hi! My name is Claude.");
    assert_eq!(response.stop_reason, Some(StopReason::EndTurn));
    assert_eq!(response.usage.input_tokens, 2095);
    assert_eq!(response.usage.output_tokens, 503);
    assert_eq!(response.usage.cache_creation_input_tokens, 2051);
    assert_eq!(response.usage.cache_read_input_tokens, 1024);
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn request_carries_the_documented_headers_and_json() {
    let server = MockServer::start().await;
    always(&server, json(200, MESSAGE_SUCCESS), 1).await;
    let (client, _) = client(&server.uri(), exact_policy(3));

    client.create_message(&request()).await.unwrap();

    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    let sent = &received[0];
    assert_eq!(sent.method.as_str(), "POST");
    assert_eq!(sent.url.path(), "/v1/messages");
    assert_eq!(sent.url.query(), None);

    let header = |name: &str| sent.headers.get(name).map(|value| value.to_str().unwrap());
    assert_eq!(header("x-api-key"), Some(API_KEY));
    assert_eq!(header("anthropic-version"), Some("2026-10-21"));
    assert_eq!(header("anthropic-version"), Some(API_VERSION));
    assert_eq!(header("content-type"), Some("application/json"));
    assert_eq!(header("authorization"), None);
    assert_eq!(sent.headers.get_all("x-api-key").iter().count(), 1);

    let expected: Value = serde_json::from_str(REQUEST_BASIC).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&sent.body).unwrap(),
        expected
    );
    assert_eq!(
        String::from_utf8(sent.body.clone()).unwrap(),
        concat!(
            r#"{"model":"claude-opus-5-5","max_tokens":1024,"#,
            r#""system":"You are the on-call engineer.","#,
            r#""messages":["#,
            r#"{"role":"user","content":[{"type":"text","text":"The checkout service is down."}]},"#,
            r#"{"role":"assistant","content":[{"type":"text","text":"Checking the pods."}]},"#,
            r#"{"role":"user","content":[{"type":"text","text":"Go on."}]}],"#,
            r#""stop_sequences":["DONE"]}"#
        )
    );
}

#[tokio::test]
async fn thinking_display_is_sent_with_the_beta_it_needs() {
    let server = MockServer::start().await;
    always(&server, json(200, MESSAGE_SUCCESS), 3).await;
    let (client, _) = client(&server.uri(), exact_policy(1));

    for (thinking, beta) in [
        (None, None),
        (
            Some(ThinkingConfig::adaptive().display(ThinkingDisplay::Summarized)),
            None,
        ),
        (
            Some(ThinkingConfig::adaptive().display(ThinkingDisplay::Updates)),
            Some("thinking-display-updates-2026-08-18"),
        ),
    ] {
        let mut request = request();
        request.thinking = thinking;
        client.create_message(&request).await.unwrap();

        let requests = server.received_requests().await.unwrap();
        let last = requests.last().unwrap();
        assert_eq!(
            last.headers
                .get("anthropic-beta")
                .map(|value| value.to_str().unwrap()),
            beta
        );
        let body: Value = serde_json::from_slice(&last.body).unwrap();
        assert_eq!(
            body.get("thinking"),
            thinking
                .map(|thinking| serde_json::to_value(thinking).unwrap())
                .as_ref()
        );
    }
}

#[tokio::test]
async fn cache_breakpoints_are_sent_as_built_without_a_beta() {
    let server = MockServer::start().await;
    always(&server, json(200, MESSAGE_SUCCESS), 1).await;
    let (client, _) = client(&server.uri(), exact_policy(1));
    let mut request = request().cache_control(CacheControl::ephemeral());
    request.system = Some(
        vec![TextBlock::new("You are the on-call engineer.")
            .cache_control(CacheControl::ephemeral())]
        .into(),
    );

    let response = client.create_message(&request).await.unwrap();

    let received = server.received_requests().await.unwrap();
    assert_eq!(received[0].headers.get("anthropic-beta"), None);
    let body: Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(
        body["system"],
        serde_json::json!([{
            "type": "text",
            "text": "You are the on-call engineer.",
            "cache_control": {"type": "ephemeral"}
        }])
    );
    assert_eq!(
        body["cache_control"],
        serde_json::json!({"type": "ephemeral"})
    );
    // The messages carry no breakpoint: the automatic one is the API's.
    let expected: Value = serde_json::from_str(REQUEST_BASIC).unwrap();
    assert_eq!(body["messages"], expected["messages"]);
    // What the cache did is in the usage.
    assert_eq!(response.usage.cache_creation_input_tokens, 2051);
    assert_eq!(response.usage.cache_read_input_tokens, 1024);
}

#[tokio::test]
async fn unknown_content_block_and_stop_reason_do_not_fail_the_call() {
    let server = MockServer::start().await;
    always(&server, json(200, MESSAGE_FUTURE_FIELDS), 1).await;
    let (client, _) = client(&server.uri(), exact_policy(3));

    let response = client.create_message(&request()).await.unwrap();

    assert_eq!(response.content.len(), 3);
    assert_eq!(response.content[1].block_type(), Some("hologram"));
    assert_eq!(response.text(), "Before. After.");
    assert_eq!(
        response.stop_reason,
        Some(StopReason::Unknown("quantum_decoherence".to_owned()))
    );
}

#[tokio::test]
async fn bad_request_is_an_api_error_and_is_not_retried() {
    let server = MockServer::start().await;
    always(&server, json(400, ERROR_INVALID_REQUEST), 1).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let error = client.create_message(&request()).await.unwrap_err();

    match &error {
        Error::Api {
            status,
            error_type,
            message,
            error_code,
            request_id,
            attempts,
        } => {
            assert_eq!(*status, 400);
            assert_eq!(error_type.as_deref(), Some("invalid_request_error"));
            assert_eq!(
                message,
                "messages: roles must alternate between \"user\" and \"assistant\""
            );
            assert_eq!(error_code.as_deref(), None);
            assert_eq!(request_id.as_deref(), Some("req_011CSHoEeqs5C35K2UUqR7Fy"));
            assert_eq!(*attempts, 1);
        }
        other => panic!("expected an API error, got {other:?}"),
    }
    assert!(!error.was_retried());
    assert_eq!(error.status(), Some(400));
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn authentication_error_is_not_retried_and_does_not_leak_the_key() {
    let server = MockServer::start().await;
    always(&server, json(401, ERROR_AUTHENTICATION), 1).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let error = client.create_message(&request()).await.unwrap_err();

    assert_eq!(error.status(), Some(401));
    assert_eq!(error.error_type(), Some("authentication_error"));
    assert_eq!(error.attempts(), 1);
    assert!(sleeper.waits().is_empty());
    assert!(!format!("{error} {error:?}").contains(API_KEY));
}

#[tokio::test]
async fn not_found_is_not_retried() {
    let server = MockServer::start().await;
    always(&server, json(404, ERROR_NOT_FOUND), 1).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let error = client.create_message(&request()).await.unwrap_err();

    assert_eq!(error.status(), Some(404));
    assert_eq!(error.error_type(), Some("not_found_error"));
    assert!(!error.was_retried());
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn rate_limit_then_overload_then_success_is_retried_with_backoff() {
    let server = MockServer::start().await;
    first(&server, json(429, ERROR_RATE_LIMIT), 1).await;
    first(&server, json(529, ERROR_OVERLOADED), 1).await;
    always(&server, json(200, MESSAGE_SUCCESS), 1).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let response = client.create_message(&request()).await.unwrap();

    assert_eq!(response.text(), "Hi! My name is Claude.");
    assert_eq!(
        sleeper.waits(),
        [Duration::from_millis(100), Duration::from_millis(200)]
    );

    // Every attempt sends the same body and headers.
    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 3);
    assert!(received.iter().all(|sent| sent.body == received[0].body));
    assert!(received
        .iter()
        .all(|sent| sent.headers.get("x-api-key").unwrap() == API_KEY));
}

#[tokio::test]
async fn server_errors_are_retried_until_attempts_are_exhausted() {
    let server = MockServer::start().await;
    always(&server, json(500, ERROR_API), 4).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(4));

    let error = client.create_message(&request()).await.unwrap_err();

    match &error {
        Error::Api {
            status,
            error_type,
            message,
            attempts,
            ..
        } => {
            assert_eq!(*status, 500);
            assert_eq!(error_type.as_deref(), Some("api_error"));
            assert_eq!(message, "Internal server error");
            assert_eq!(*attempts, 4);
        }
        other => panic!("expected an API error, got {other:?}"),
    }
    assert!(error.was_retried());
    assert_eq!(sleeper.waits(), [100, 200, 400].map(Duration::from_millis));
}

#[tokio::test]
async fn overloaded_is_an_api_error_with_its_own_type() {
    let server = MockServer::start().await;
    always(&server, json(529, ERROR_OVERLOADED), 3).await;
    let (client, _) = client(&server.uri(), exact_policy(3));

    let error = client.create_message(&request()).await.unwrap_err();

    assert_eq!(error.status(), Some(529));
    assert_eq!(error.error_type(), Some("overloaded_error"));
    assert_eq!(error.attempts(), 3);
}

#[tokio::test]
async fn default_policy_waits_between_half_a_second_and_the_jittered_backoff() {
    let server = MockServer::start().await;
    always(&server, json(500, ERROR_API), 3).await;
    let (client, sleeper) = client(&server.uri(), RetryPolicy::default());

    let error = client.create_message(&request()).await.unwrap_err();

    assert_eq!(error.attempts(), 3);
    let waits = sleeper.waits();
    assert_eq!(waits.len(), 2);
    assert!(waits[0] > Duration::from_millis(375) && waits[0] <= Duration::from_millis(500));
    assert!(waits[1] > Duration::from_millis(750) && waits[1] <= Duration::from_millis(1000));
}

#[tokio::test]
async fn rate_limit_exhausted_is_reported_as_rate_limited() {
    let server = MockServer::start().await;
    always(&server, json(429, ERROR_RATE_LIMIT), 3).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let error = client.create_message(&request()).await.unwrap_err();

    match &error {
        Error::RateLimited {
            message,
            error_code,
            retry_after,
            request_id,
            attempts,
        } => {
            assert!(message.contains("rate limit"));
            assert_eq!(error_code.as_deref(), None);
            assert_eq!(*retry_after, None);
            assert_eq!(request_id.as_deref(), Some("req_018EeWyXxfu5pfWkrYcMdjWA"));
            assert_eq!(*attempts, 3);
        }
        other => panic!("expected a rate limit error, got {other:?}"),
    }
    assert!(error.was_retried());
    assert_eq!(error.status(), Some(429));
    assert_eq!(error.error_type(), Some("rate_limit_error"));
    assert_eq!(sleeper.waits().len(), 2);
}

#[tokio::test]
async fn retry_after_is_honoured_instead_of_the_backoff() {
    let server = MockServer::start().await;
    first(
        &server,
        json(429, ERROR_RATE_LIMIT).insert_header("retry-after", "7"),
        1,
    )
    .await;
    first(
        &server,
        json(529, ERROR_OVERLOADED).insert_header("retry-after", "0.25"),
        1,
    )
    .await;
    always(&server, json(200, MESSAGE_SUCCESS), 1).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    client.create_message(&request()).await.unwrap();

    assert_eq!(
        sleeper.waits(),
        [Duration::from_secs(7), Duration::from_millis(250)]
    );
}

#[tokio::test]
async fn retry_after_beyond_the_cap_returns_the_error_at_once() {
    let server = MockServer::start().await;
    always(
        &server,
        json(429, ERROR_RATE_LIMIT).insert_header("retry-after", "3600"),
        1,
    )
    .await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let error = client.create_message(&request()).await.unwrap_err();

    match &error {
        Error::RateLimited {
            retry_after,
            attempts,
            ..
        } => {
            assert_eq!(*retry_after, Some(Duration::from_secs(3600)));
            assert_eq!(*attempts, 1);
        }
        other => panic!("expected a rate limit error, got {other:?}"),
    }
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn spend_limit_is_rate_limited_with_its_code_and_is_not_retried() {
    let server = MockServer::start().await;
    always(&server, json(429, ERROR_SPEND_LIMIT), 1).await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let error = client.create_message(&request()).await.unwrap_err();

    match &error {
        Error::RateLimited {
            error_code,
            attempts,
            ..
        } => {
            assert_eq!(error_code.as_deref(), Some("enforced_spend_limit_reached"));
            assert_eq!(*attempts, 1);
        }
        other => panic!("expected a rate limit error, got {other:?}"),
    }
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn should_retry_header_is_followed() {
    let server = MockServer::start().await;
    always(
        &server,
        json(500, ERROR_API).insert_header("x-should-retry", "false"),
        1,
    )
    .await;
    let (client, sleeper) = client(&server.uri(), exact_policy(3));

    let error = client.create_message(&request()).await.unwrap_err();

    assert_eq!(error.status(), Some(500));
    assert_eq!(error.attempts(), 1);
    assert!(sleeper.waits().is_empty());
}

#[tokio::test]
async fn error_body_that_is_not_json_is_still_an_api_error() {
    let server = MockServer::start().await;
    first(
        &server,
        ResponseTemplate::new(502)
            .set_body_raw("<html>502 Bad Gateway</html>", "text/html")
            .insert_header("request-id", "req_from_header"),
        2,
    )
    .await;
    let (client, sleeper) = client(&server.uri(), exact_policy(2));

    let error = client.create_message(&request()).await.unwrap_err();

    match &error {
        Error::Api {
            status,
            error_type,
            message,
            request_id,
            attempts,
            ..
        } => {
            assert_eq!(*status, 502);
            assert_eq!(*error_type, None);
            assert_eq!(message, "<html>502 Bad Gateway</html>");
            assert_eq!(request_id.as_deref(), Some("req_from_header"));
            assert_eq!(*attempts, 2);
        }
        other => panic!("expected an API error, got {other:?}"),
    }
    assert_eq!(sleeper.waits(), [Duration::from_millis(100)]);
}

#[tokio::test]
async fn success_body_that_is_not_a_message_is_a_decode_error_and_is_not_retried() {
    for body in [
        r#"{"type": "message", "id": 42}"#,
        r#"{"id": "msg_1", "con"#,
    ] {
        let server = MockServer::start().await;
        always(&server, json(200, body), 1).await;
        let (client, sleeper) = client(&server.uri(), exact_policy(3));

        let error = client.create_message(&request()).await.unwrap_err();

        match &error {
            Error::Decode {
                status, attempts, ..
            } => {
                assert_eq!(*status, 200);
                assert_eq!(*attempts, 1);
            }
            other => panic!("expected a decode error, got {other:?}"),
        }
        assert!(!error.was_retried());
        assert!(sleeper.waits().is_empty());
    }
}

#[tokio::test]
async fn connection_failure_is_a_transport_error_and_is_retried() {
    // A port that was free a moment ago: nothing listens on it any more.
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let (client, sleeper) = client(&format!("http://127.0.0.1:{port}"), exact_policy(3));

    let error = client.create_message(&request()).await.unwrap_err();

    match &error {
        Error::Transport { source, attempts } => {
            assert!(source.is_connect(), "{source:?}");
            assert_eq!(*attempts, 3);
        }
        other => panic!("expected a transport error, got {other:?}"),
    }
    assert!(error.was_retried());
    assert_eq!(error.status(), None);
    assert_eq!(
        sleeper.waits(),
        [Duration::from_millis(100), Duration::from_millis(200)]
    );
}

#[tokio::test]
async fn timeout_is_a_transport_error_and_is_retried() {
    let server = MockServer::start().await;
    first(
        &server,
        json(200, MESSAGE_SUCCESS).set_delay(Duration::from_secs(5)),
        1,
    )
    .await;
    always(&server, json(200, MESSAGE_SUCCESS), 1).await;
    let sleeper = Arc::new(RecordingSleeper::default());
    let client = Client::builder(server.uri(), API_KEY)
        .retry_policy(exact_policy(2))
        .timeout(Duration::from_millis(200))
        .sleeper(sleeper.clone())
        .build()
        .unwrap();

    let response = client.create_message(&request()).await.unwrap();

    assert_eq!(response.id, "msg_013Zva2CMHLNnXjNJJKqJ2EF");
    assert_eq!(sleeper.waits(), [Duration::from_millis(100)]);
}

#[tokio::test]
async fn timeout_on_every_attempt_is_reported_as_a_timeout() {
    let server = MockServer::start().await;
    always(
        &server,
        json(200, MESSAGE_SUCCESS).set_delay(Duration::from_secs(5)),
        2,
    )
    .await;
    let client = Client::builder(server.uri(), API_KEY)
        .retry_policy(exact_policy(2))
        .timeout(Duration::from_millis(100))
        .sleeper(Arc::new(RecordingSleeper::default()))
        .build()
        .unwrap();

    let error = client.create_message(&request()).await.unwrap_err();

    match &error {
        Error::Transport { source, attempts } => {
            assert!(source.is_timeout(), "{source:?}");
            assert_eq!(*attempts, 2);
        }
        other => panic!("expected a transport error, got {other:?}"),
    }
}

#[tokio::test]
async fn single_attempt_policies_never_retry() {
    for policy in [RetryPolicy::none(), exact_policy(0)] {
        let server = MockServer::start().await;
        always(&server, json(529, ERROR_OVERLOADED), 1).await;
        let (client, sleeper) = client(&server.uri(), policy);

        let error = client.create_message(&request()).await.unwrap_err();

        assert_eq!(error.attempts(), 1);
        assert!(!error.was_retried());
        assert!(sleeper.waits().is_empty());
    }
}

#[tokio::test]
async fn default_sleeper_really_waits_between_attempts() {
    let server = MockServer::start().await;
    first(&server, json(529, ERROR_OVERLOADED), 1).await;
    always(&server, json(200, MESSAGE_SUCCESS), 1).await;
    let client = Client::builder(server.uri(), API_KEY)
        .retry_policy(RetryPolicy {
            initial_backoff: Duration::from_millis(30),
            jitter: 0.0,
            ..RetryPolicy::default()
        })
        .build()
        .unwrap();

    let started = std::time::Instant::now();
    client.create_message(&request()).await.unwrap();

    assert!(started.elapsed() >= Duration::from_millis(30));
}
