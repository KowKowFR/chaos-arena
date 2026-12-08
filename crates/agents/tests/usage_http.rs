//! The usage reporter in front of `HttpReferee` and a local fake server:
//! every attempt to report a model call, the client's own retries and the
//! reporter's, carries the key of the call and the same body.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use agents::llm::{CallUsage, TokenUsage};
use agents::referee_client::{HttpReferee, RetryPolicy};
use agents::usage::{PriceTable, ReporterOptions, UsageReporter};
use common::{RoundId, Side};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const KEY: &str = "blue-side-key-0123456789";
const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";

fn round() -> RoundId {
    ROUND.parse().unwrap()
}

/// The client retries three times, with waits short enough for a test.
fn referee(server: &MockServer) -> HttpReferee {
    HttpReferee::builder(server.uri(), KEY)
        .retry_policy(RetryPolicy {
            max_attempts: 3,
            initial_backoff: Duration::from_millis(1),
            max_backoff: Duration::from_millis(2),
        })
        .build()
        .unwrap()
}

/// So does the reporter.
fn quick_retries() -> ReporterOptions {
    ReporterOptions {
        initial_backoff: Duration::from_millis(1),
        max_backoff: Duration::from_millis(2),
        ..ReporterOptions::default()
    }
}

fn call() -> CallUsage {
    CallUsage {
        model: "claude-sonnet-5-5".to_owned(),
        tokens: Some(TokenUsage {
            input_tokens: 10_000,
            output_tokens: 2_000,
            cache_creation_input_tokens: 1_000,
            cache_read_input_tokens: 50_000,
        }),
        duration: Duration::from_millis(3_250),
    }
}

fn error_body(code: &str) -> Value {
    json!({ "error": { "code": code, "message": "scripted" } })
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers
        .get(name)
        .map(|value| value.to_str().unwrap())
}

#[tokio::test]
async fn every_attempt_carries_the_key_of_the_call_and_the_same_body() {
    let server = MockServer::start().await;
    // The three attempts of the client fail, and so does the first one after
    // the reporter's wait; the next one is accepted.
    Mock::given(method("POST"))
        .and(path("/agents/usage"))
        .respond_with(ResponseTemplate::new(503).set_body_json(error_body("internal")))
        .up_to_n_times(4)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/agents/usage"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let reporter =
        UsageReporter::start(referee(&server), PriceTable::built_in(), quick_retries()).unwrap();

    let receipt = reporter.record(round(), Side::Blue, &call());
    let summary = reporter.shutdown(Duration::from_secs(10)).await;

    assert!(summary.undelivered.is_empty());
    assert_eq!(
        (summary.stats.delivered, summary.stats.failed_attempts),
        (1, 1)
    );
    let expected = json!({
        "round_id": ROUND,
        "side": "blue",
        "model": "claude-sonnet-5-5",
        "input_tokens": 10_000,
        "output_tokens": 2_000,
        "cache_creation_input_tokens": 1_000,
        "cache_read_input_tokens": 50_000,
        "duration_ms": 3_250,
        // 10,000 × $2 + 2,000 × $10 + 1,000 × $2.50 + 50,000 × $0.10 per
        // million tokens.
        "cost_micro_usd": 47_500
    });
    let key = receipt.key.to_string();
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 5);
    for request in &requests {
        assert_eq!(header(request, "idempotency-key"), Some(key.as_str()));
        assert_eq!(
            serde_json::from_slice::<Value>(&request.body).unwrap(),
            expected
        );
    }
}

#[tokio::test]
async fn a_record_the_referee_refuses_is_sent_once_and_dropped() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/agents/usage"))
        .respond_with(ResponseTemplate::new(404).set_body_json(error_body("round_not_found")))
        .mount(&server)
        .await;
    let reporter =
        UsageReporter::start(referee(&server), PriceTable::built_in(), quick_retries()).unwrap();

    reporter.record(round(), Side::Blue, &call());
    let summary = reporter.shutdown(Duration::from_secs(10)).await;

    assert!(summary.undelivered.is_empty());
    assert_eq!(
        (summary.stats.rejected, summary.stats.failed_attempts),
        (1, 0)
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}
