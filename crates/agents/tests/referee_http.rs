//! `HttpReferee` against a local fake server: the exact requests it sends,
//! how it reads the answers, and what it retries.
//!
//! The bodies served here are written from the contract in
//! `docs/agent-api.md` and the types of `common::agent_api`; no referee
//! implements these endpoints yet.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::TcpListener;
use std::time::Duration;

use agents::referee_client::{HttpReferee, Referee, RefereeError, RetryPolicy};
use common::agent_api::{
    AttackRefusalReason, AttackVerdict, Cursor, ErrorCode, IdempotencyKey, TextChunk, ToolRequest,
};
use common::{
    Attack, Diagnosis, DiagnosisOutcome, FaultKind, LlmUsage, Phase, RefusalReason, RoundId,
    Service, Side, ToolName,
};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const KEY: &str = "blue-side-key-0123456789";
const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
const IDEMPOTENCY_KEY: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d03";

fn round() -> RoundId {
    ROUND.parse().unwrap()
}

fn key() -> IdempotencyKey {
    IDEMPOTENCY_KEY.parse().unwrap()
}

/// Three attempts with waits short enough for a test.
fn quick_retries() -> RetryPolicy {
    RetryPolicy {
        max_attempts: 3,
        initial_backoff: Duration::from_millis(1),
        max_backoff: Duration::from_millis(2),
    }
}

fn client(base_url: &str) -> HttpReferee {
    HttpReferee::builder(base_url, KEY)
        .retry_policy(quick_retries())
        .build()
        .unwrap()
}

fn error_body(code: &str, message: &str) -> Value {
    json!({ "error": { "code": code, "message": message } })
}

fn budget_json(calls: u32, actions: u32, diagnoses: u32) -> Value {
    json!({
        "calls": { "used": calls, "limit": 30 },
        "actions": { "used": actions, "limit": 4 },
        "diagnoses": { "used": diagnoses, "limit": 3 }
    })
}

fn current_round_json() -> Value {
    json!({
        "cursor": format!("{ROUND}:in_progress"),
        "side": "blue",
        "now": "2026-12-07T14:47:00Z",
        "status": {
            "round": {
                "id": ROUND,
                "tournament_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
                "number": 7,
                "phase": "in_progress",
                "score": { "red": 0, "blue": 0 },
                "winner": null,
                "opened_at": "2026-12-07T14:45:00Z",
                "finished_at": null
            },
            "phase_deadline": "2026-12-07T14:52:00Z",
            "budget": budget_json(0, 0, 0)
        }
    })
}

fn allowed_tool_json() -> Value {
    json!({
        "call": {
            "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
            "side": "blue",
            "tool": "logs",
            "args": { "service": "tasks", "lines": 50 },
            "verdict": { "status": "allowed" }
        },
        "result": {
            "call_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
            "output": "WARN timeout 2000 ms calling notifier (x14)",
            "is_error": false,
            "diagnosis": null
        },
        "budget": budget_json(1, 0, 0)
    })
}

fn logs_request() -> ToolRequest {
    ToolRequest::new(
        "logs",
        json!({ "service": "tasks", "lines": 50 })
            .as_object()
            .cloned()
            .unwrap(),
    )
}

fn usage() -> LlmUsage {
    LlmUsage {
        round_id: round(),
        side: Side::Blue,
        model: "claude-opus-5-5".to_owned(),
        input_tokens: 3120,
        output_tokens: 240,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: 1800,
        duration_ms: 2150,
        cost_micro_usd: 17640,
    }
}

/// Mounts a response served for every request to `verb path`.
async fn always(server: &MockServer, verb: &str, at: &str, response: ResponseTemplate) {
    Mock::given(method(verb))
        .and(path(at))
        .respond_with(response)
        .mount(server)
        .await;
}

/// Mounts a response served `times` times; later requests fall through to
/// the mocks mounted after it.
async fn first(server: &MockServer, verb: &str, at: &str, response: ResponseTemplate, times: u64) {
    Mock::given(method(verb))
        .and(path(at))
        .respond_with(response)
        .up_to_n_times(times)
        .mount(server)
        .await;
}

fn json_response(status: u16, body: &Value) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(body)
}

async fn received(server: &MockServer) -> Vec<Request> {
    server.received_requests().await.unwrap()
}

/// The only request the server received.
async fn only_request(server: &MockServer) -> Request {
    let mut requests = received(server).await;
    assert_eq!(requests.len(), 1, "{requests:?}");
    requests.remove(0)
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers
        .get(name)
        .map(|value| value.to_str().unwrap())
}

fn body(request: &Request) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

/// Checks what every request must carry, and returns its path and query.
fn target(request: &Request, verb: &str) -> String {
    assert_eq!(request.method.as_str(), verb);
    assert_eq!(
        header(request, "authorization"),
        Some("Bearer blue-side-key-0123456789")
    );
    match request.url.query() {
        Some(query) => format!("{}?{query}", request.url.path()),
        None => request.url.path().to_owned(),
    }
}

/// Checks a `POST`: its target, its idempotency key and its JSON body.
fn assert_post(request: &Request, at: &str, idempotency_key: Option<&str>, expected: &Value) {
    assert_eq!(target(request, "POST"), at);
    assert_eq!(header(request, "idempotency-key"), idempotency_key);
    assert_eq!(header(request, "content-type"), Some("application/json"));
    assert_eq!(&body(request), expected);
}

#[tokio::test]
async fn current_round_asks_for_the_state_at_once_when_it_has_no_cursor() {
    let server = MockServer::start().await;
    let at = "/agents/rounds/current";
    always(
        &server,
        "GET",
        at,
        json_response(200, &current_round_json()),
    )
    .await;

    let current = client(&server.uri())
        .current_round(None, Duration::ZERO)
        .await
        .unwrap();

    let request = only_request(&server).await;
    assert_eq!(target(&request, "GET"), "/agents/rounds/current?wait_ms=0");
    assert_eq!(header(&request, "idempotency-key"), None);
    assert!(request.body.is_empty());

    assert_eq!(current.cursor, Cursor(format!("{ROUND}:in_progress")));
    assert_eq!(current.side, Side::Blue);
    assert_eq!(current.round_id(), Some(round()));
    assert_eq!(current.phase(), Some(Phase::InProgress));
    assert!(current.is_my_turn());
    assert_eq!(current.status.unwrap().budget.calls.limit, 30);
}

#[tokio::test]
async fn current_round_sends_its_cursor_and_how_long_to_hold() {
    let server = MockServer::start().await;
    let at = "/agents/rounds/current";
    always(
        &server,
        "GET",
        at,
        json_response(200, &current_round_json()),
    )
    .await;
    let cursor = Cursor(format!("{ROUND}:attack"));

    client(&server.uri())
        .current_round(Some(&cursor), Duration::from_secs(25))
        .await
        .unwrap();

    let request = only_request(&server).await;
    assert_eq!(
        target(&request, "GET"),
        format!("/agents/rounds/current?after={ROUND}%3Aattack&wait_ms=25000")
    );
}

#[tokio::test]
async fn a_held_request_is_given_its_wait_on_top_of_the_timeout() {
    let server = MockServer::start().await;
    let held = json_response(200, &current_round_json()).set_delay(Duration::from_millis(400));
    always(&server, "GET", "/agents/rounds/current", held).await;
    let impatient = HttpReferee::builder(server.uri(), KEY)
        .retry_policy(RetryPolicy::none())
        .timeout(Duration::from_millis(100))
        .build()
        .unwrap();
    let cursor = Cursor("idle".to_owned());

    let within_the_wait = impatient
        .current_round(Some(&cursor), Duration::from_secs(5))
        .await;
    let without_a_wait = impatient.current_round(Some(&cursor), Duration::ZERO).await;

    assert!(within_the_wait.is_ok());
    assert!(matches!(
        without_a_wait,
        Err(RefereeError::Transport { attempts: 1, .. })
    ));
}

#[tokio::test]
async fn briefing_is_read_from_the_round() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/briefing");
    let briefing = json!({
        "catalogue": [{
            "kind": "network_latency",
            "targets": ["tasks", "notifier"],
            "intensity": { "unit": "ms", "min": 100, "max": 2000 },
            "available": true
        }],
        "cluster_state": "all pods ready",
        "history": []
    });
    always(&server, "GET", &at, json_response(200, &briefing)).await;

    let read = client(&server.uri()).briefing(round()).await.unwrap();

    let request = only_request(&server).await;
    assert_eq!(target(&request, "GET"), at);
    assert!(request.body.is_empty());
    assert_eq!(read.cluster_state, "all pods ready");
    assert_eq!(
        read.entry(FaultKind::NetworkLatency).unwrap().targets,
        [Service::Tasks, Service::Notifier]
    );
}

#[tokio::test]
async fn attack_is_posted_with_its_key_and_a_refusal_is_an_answer() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/attack");
    let refused = json!({
        "verdict": {
            "status": "refused",
            "reason": "out_of_bounds",
            "message": "intensity must be between 100 and 2000 ms"
        }
    });
    first(&server, "POST", &at, json_response(200, &refused), 1).await;
    let accepted = json!({ "verdict": { "status": "accepted" } });
    always(&server, "POST", &at, json_response(200, &accepted)).await;
    let attack = Attack {
        kind: FaultKind::NetworkLatency,
        target: Service::Notifier,
        intensity: Some(5000),
        justification: "Blue missed two network faults out of six.".to_owned(),
        second: None,
    };
    let referee = client(&server.uri());

    let first_answer = referee
        .submit_attack(round(), key(), &attack)
        .await
        .unwrap();
    let second_answer = referee
        .submit_attack(round(), key(), &attack)
        .await
        .unwrap();

    assert_eq!(
        first_answer.verdict,
        AttackVerdict::Refused {
            reason: AttackRefusalReason::OutOfBounds,
            message: "intensity must be between 100 and 2000 ms".to_owned(),
        }
    );
    assert!(second_answer.is_accepted());
    let requests = received(&server).await;
    assert_eq!(requests.len(), 2);
    assert_post(
        &requests[0],
        &at,
        Some(IDEMPOTENCY_KEY),
        &json!({
            "kind": "network_latency",
            "target": "notifier",
            "intensity": 5000,
            "justification": "Blue missed two network faults out of six."
        }),
    );
}

#[tokio::test]
async fn tool_call_is_posted_as_the_model_wrote_it() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/tools");
    always(
        &server,
        "POST",
        &at,
        json_response(200, &allowed_tool_json()),
    )
    .await;

    let response = client(&server.uri())
        .call_tool(round(), key(), &logs_request())
        .await
        .unwrap();

    assert_post(
        &only_request(&server).await,
        &at,
        Some(IDEMPOTENCY_KEY),
        &json!({ "tool": "logs", "args": { "service": "tasks", "lines": 50 } }),
    );
    assert!(response.is_allowed());
    assert_eq!(response.call.tool, ToolName::Logs);
    assert_eq!(
        response.result.unwrap().output,
        "WARN timeout 2000 ms calling notifier (x14)"
    );
    assert_eq!(response.budget.calls.used, 1);
}

#[tokio::test]
async fn a_refused_call_to_an_unknown_tool_is_an_answer_not_an_error() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/tools");
    let refused = json!({
        "call": {
            "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
            "side": "blue",
            "tool": "exec",
            "args": { "pod": "tasks", "cmd": "rm -rf /" },
            "verdict": {
                "status": "refused",
                "reason": "tool_not_allowed",
                "message": "exec is not a Blue tool"
            }
        },
        "result": null,
        "budget": budget_json(13, 1, 0)
    });
    always(&server, "POST", &at, json_response(200, &refused)).await;
    let invented = ToolRequest::new(
        "exec",
        json!({ "pod": "tasks", "cmd": "rm -rf /" })
            .as_object()
            .cloned()
            .unwrap(),
    );

    let response = client(&server.uri())
        .call_tool(round(), key(), &invented)
        .await
        .unwrap();

    assert_post(
        &only_request(&server).await,
        &at,
        Some(IDEMPOTENCY_KEY),
        &json!({ "tool": "exec", "args": { "pod": "tasks", "cmd": "rm -rf /" } }),
    );
    assert_eq!(
        response.refusal(),
        Some((RefusalReason::ToolNotAllowed, "exec is not a Blue tool"))
    );
    assert_eq!(response.result, None);
    assert_eq!(response.budget.calls.remaining(), 17);
}

#[tokio::test]
async fn diagnosis_is_posted_to_its_endpoint_and_comes_back_graded() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/diagnosis");
    let graded = json!({
        "call": {
            "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
            "side": "blue",
            "tool": "declare",
            "args": { "service": "tasks", "kind": "packet_loss" },
            "verdict": { "status": "allowed" }
        },
        "result": {
            "call_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
            "output": "partial",
            "is_error": false,
            "diagnosis": {
                "diagnosis": { "service": "tasks", "kind": "packet_loss" },
                "outcome": "partial",
                "attempt": 1,
                "attempts_left": 2
            }
        },
        "budget": budget_json(9, 0, 1)
    });
    always(&server, "POST", &at, json_response(200, &graded)).await;
    let diagnosis = Diagnosis {
        service: Service::Tasks,
        kind: FaultKind::PacketLoss,
    };

    let response = client(&server.uri())
        .submit_diagnosis(round(), key(), &diagnosis)
        .await
        .unwrap();

    assert_post(
        &only_request(&server).await,
        &at,
        Some(IDEMPOTENCY_KEY),
        &json!({ "service": "tasks", "kind": "packet_loss" }),
    );
    let graded = response.diagnosis().unwrap();
    assert_eq!(graded.outcome, DiagnosisOutcome::Partial);
    assert_eq!((graded.attempt, graded.attempts_left), (1, 2));
    assert_eq!(response.budget.diagnoses.remaining(), 2);
}

#[tokio::test]
async fn text_is_posted_with_its_sequence_number_and_no_idempotency_key() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/text");
    always(
        &server,
        "POST",
        &at,
        json_response(200, &json!({ "last_seq": 3 })),
    )
    .await;
    let chunk = TextChunk {
        seq: 3,
        text: "The p95 is above 300 ms.".to_owned(),
    };

    let ack = client(&server.uri())
        .send_text(round(), &chunk)
        .await
        .unwrap();

    assert_post(
        &only_request(&server).await,
        &at,
        None,
        &json!({ "seq": 3, "text": "The p95 is above 300 ms." }),
    );
    assert_eq!(ack.last_seq, 3);
}

#[tokio::test]
async fn usage_is_posted_with_the_key_of_the_model_call_and_has_no_answer_body() {
    let server = MockServer::start().await;
    always(&server, "POST", "/agents/usage", ResponseTemplate::new(204)).await;

    client(&server.uri())
        .report_usage(key(), &usage())
        .await
        .unwrap();

    assert_post(
        &only_request(&server).await,
        "/agents/usage",
        Some(IDEMPOTENCY_KEY),
        &json!({
            "round_id": ROUND,
            "side": "blue",
            "model": "claude-opus-5-5",
            "input_tokens": 3120,
            "output_tokens": 240,
            "cache_creation_input_tokens": 0,
            "cache_read_input_tokens": 1800,
            "duration_ms": 2150,
            "cost_micro_usd": 17640
        }),
    );
}

#[tokio::test]
async fn models_are_posted_without_an_idempotency_key() {
    let server = MockServer::start().await;
    always(
        &server,
        "POST",
        "/agents/models",
        ResponseTemplate::new(204),
    )
    .await;

    client(&server.uri())
        .offer_models(&common::agent_api::OfferedModels {
            models: vec![common::agent_api::OfferedModel {
                id: "claude-opus-6-0".to_owned(),
                display_name: "Claude Opus 6".to_owned(),
                created_at: Some("2027-02-01T00:00:00Z".parse().unwrap()),
            }],
        })
        .await
        .unwrap();

    assert_post(
        &only_request(&server).await,
        "/agents/models",
        None,
        &json!({
            "models": [{
                "id": "claude-opus-6-0",
                "display_name": "Claude Opus 6",
                "created_at": "2027-02-01T00:00:00Z"
            }]
        }),
    );
}

#[tokio::test]
async fn endpoints_follow_a_base_url_with_a_path() {
    let server = MockServer::start().await;
    always(
        &server,
        "POST",
        "/referee/agents/usage",
        ResponseTemplate::new(204),
    )
    .await;

    client(&format!("{}/referee/", server.uri()))
        .report_usage(key(), &usage())
        .await
        .unwrap();

    assert_eq!(
        only_request(&server).await.url.path(),
        "/referee/agents/usage"
    );
}

#[tokio::test]
async fn fields_the_client_does_not_know_are_ignored() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/tools");
    let mut newer = allowed_tool_json();
    newer["spectators"] = json!(128);
    newer["budget"]["tokens"] = json!({ "used": 4000, "limit": 100_000 });
    always(&server, "POST", &at, json_response(200, &newer)).await;

    let response = client(&server.uri())
        .call_tool(round(), key(), &logs_request())
        .await
        .unwrap();

    assert!(response.is_allowed());
}

#[tokio::test]
async fn the_end_of_the_round_is_out_of_turn_and_is_not_retried() {
    for (code, finished) in [("round_finished", true), ("wrong_phase", false)] {
        let server = MockServer::start().await;
        let at = format!("/agents/rounds/{ROUND}/tools");
        let conflict = json_response(409, &error_body(code, "the round moved on"));
        always(&server, "POST", &at, conflict).await;

        let error = client(&server.uri())
            .call_tool(round(), key(), &logs_request())
            .await
            .unwrap_err();

        assert!(
            matches!(&error, RefereeError::OutOfTurn { code: got, message, attempts: 1 }
                if got.as_str() == code && message == "the round moved on"),
            "{error:?}"
        );
        assert!(error.is_out_of_turn());
        assert_eq!(error.is_round_finished(), finished);
        assert_eq!(received(&server).await.len(), 1);
    }
}

#[tokio::test]
async fn key_problems_are_authentication_errors_and_are_not_retried() {
    let server = MockServer::start().await;
    let briefing = format!("/agents/rounds/{ROUND}/briefing");
    let unknown_key = json_response(401, &error_body("unauthorized", "unknown key"));
    always(&server, "GET", "/agents/rounds/current", unknown_key).await;
    let other_side = json_response(
        403,
        &error_body("wrong_side", "the briefing belongs to red"),
    );
    always(&server, "GET", &briefing, other_side).await;
    let referee = client(&server.uri());

    let unauthorized = referee
        .current_round(None, Duration::ZERO)
        .await
        .unwrap_err();
    let wrong_side = referee.briefing(round()).await.unwrap_err();

    assert!(matches!(
        &unauthorized,
        RefereeError::Unauthorized { message, attempts: 1 } if message == "unknown key"
    ));
    assert!(matches!(
        &wrong_side,
        RefereeError::WrongSide { message, attempts: 1 } if message == "the briefing belongs to red"
    ));
    assert!(unauthorized.is_authentication() && wrong_side.is_authentication());
    assert_eq!(received(&server).await.len(), 2);
    // The key travels in the header and nowhere else.
    for error in [unauthorized, wrong_side] {
        assert!(!format!("{error} {error:?}").contains(KEY));
    }
}

#[tokio::test]
async fn other_client_errors_are_api_errors_and_are_not_retried() {
    let cases = [
        (400, "invalid_request", ErrorCode::InvalidRequest),
        (404, "round_not_found", ErrorCode::RoundNotFound),
        (
            422,
            "idempotency_key_reused",
            ErrorCode::IdempotencyKeyReused,
        ),
    ];

    for (status, code, expected) in cases {
        let server = MockServer::start().await;
        let at = format!("/agents/rounds/{ROUND}/tools");
        always(
            &server,
            "POST",
            &at,
            json_response(status, &error_body(code, "no")),
        )
        .await;

        let error = client(&server.uri())
            .call_tool(round(), key(), &logs_request())
            .await
            .unwrap_err();

        assert!(
            matches!(&error, RefereeError::Api { status: got, code: Some(got_code), attempts: 1, .. }
                if *got == status && got_code == &expected),
            "{error:?}"
        );
        assert_eq!(received(&server).await.len(), 1);
    }
}

#[tokio::test]
async fn a_server_error_is_retried_with_the_same_key_and_body() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/tools");
    let failure = json_response(500, &error_body("internal", "internal server error"));
    first(&server, "POST", &at, failure, 2).await;
    always(
        &server,
        "POST",
        &at,
        json_response(200, &allowed_tool_json()),
    )
    .await;

    let response = client(&server.uri())
        .call_tool(round(), key(), &logs_request())
        .await
        .unwrap();

    assert!(response.is_allowed());
    let requests = received(&server).await;
    assert_eq!(requests.len(), 3);
    for request in &requests {
        assert_post(
            request,
            &at,
            Some(IDEMPOTENCY_KEY),
            &json!({ "tool": "logs", "args": { "service": "tasks", "lines": 50 } }),
        );
    }
}

#[tokio::test]
async fn a_server_error_that_lasts_is_returned_with_the_number_of_attempts() {
    let server = MockServer::start().await;
    let failure = json_response(500, &error_body("internal", "internal server error"));
    always(&server, "POST", "/agents/usage", failure).await;

    let error = client(&server.uri())
        .report_usage(key(), &usage())
        .await
        .unwrap_err();

    assert!(matches!(
        &error,
        RefereeError::Api {
            status: 500,
            code: Some(ErrorCode::Internal),
            attempts: 3,
            ..
        }
    ));
    assert_eq!(
        error.to_string(),
        "referee error 500 (internal) after 3 attempt(s): internal server error"
    );
    assert_eq!(received(&server).await.len(), 3);
}

#[tokio::test]
async fn an_error_page_that_is_not_the_referees_json_is_kept_as_the_message() {
    let server = MockServer::start().await;
    let page = ResponseTemplate::new(502).set_body_string("<html>Bad Gateway</html>");
    always(&server, "GET", "/agents/rounds/current", page).await;

    let error = client(&server.uri())
        .current_round(None, Duration::ZERO)
        .await
        .unwrap_err();

    assert!(matches!(
        &error,
        RefereeError::Api { status: 502, code: None, message, attempts: 3 }
            if message == "<html>Bad Gateway</html>"
    ));
}

#[tokio::test]
async fn retries_can_be_turned_off() {
    let server = MockServer::start().await;
    let failure = json_response(503, &error_body("internal", "starting"));
    always(&server, "POST", "/agents/usage", failure).await;
    let referee = HttpReferee::builder(server.uri(), KEY)
        .retry_policy(RetryPolicy::none())
        .build()
        .unwrap();

    let error = referee.report_usage(key(), &usage()).await.unwrap_err();

    assert_eq!(error.attempts(), 1);
    assert_eq!(received(&server).await.len(), 1);
}

#[tokio::test]
async fn a_timeout_is_retried_with_the_same_key() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/tools");
    let slow = json_response(200, &allowed_tool_json()).set_delay(Duration::from_secs(5));
    first(&server, "POST", &at, slow, 1).await;
    always(
        &server,
        "POST",
        &at,
        json_response(200, &allowed_tool_json()),
    )
    .await;
    let referee = HttpReferee::builder(server.uri(), KEY)
        .retry_policy(quick_retries())
        .timeout(Duration::from_millis(100))
        .build()
        .unwrap();

    let response = referee
        .call_tool(round(), key(), &logs_request())
        .await
        .unwrap();

    assert!(response.is_allowed());
    let requests = received(&server).await;
    assert_eq!(requests.len(), 2);
    assert!(requests
        .iter()
        .all(|request| header(request, "idempotency-key") == Some(IDEMPOTENCY_KEY)));
}

#[tokio::test]
async fn an_unreachable_referee_is_a_transport_error_after_the_retries() {
    // A port that was free a moment ago and that nothing listens on.
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };

    let error = client(&format!("http://127.0.0.1:{port}"))
        .current_round(None, Duration::ZERO)
        .await
        .unwrap_err();

    assert!(matches!(error, RefereeError::Transport { attempts: 3, .. }));
    assert_eq!(error.to_string(), "transport error after 3 attempt(s)");
}

#[tokio::test]
async fn a_success_that_is_not_the_contract_is_a_decode_error_and_is_not_retried() {
    let server = MockServer::start().await;
    let at = format!("/agents/rounds/{ROUND}/tools");
    always(
        &server,
        "POST",
        &at,
        json_response(200, &json!({ "ok": true })),
    )
    .await;

    let error = client(&server.uri())
        .call_tool(round(), key(), &logs_request())
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        RefereeError::Decode {
            status: 200,
            attempts: 1,
            ..
        }
    ));
    assert_eq!(received(&server).await.len(), 1);
}
