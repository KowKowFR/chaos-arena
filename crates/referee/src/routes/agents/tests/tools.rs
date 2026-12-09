//! `POST /agents/rounds/{id}/tools` over HTTP, on an engine on the fake
//! cluster, the fake Prometheus and Tokio's paused clock: the checks of the
//! request in the order of the contract, the verdicts of each side, the
//! idempotency keys, and a round that Blue wins with its tools.

use axum::http::{Method, StatusCode};
use common::agent_api::paths;
use common::{Phase, RoundId};
use serde_json::{json, Value};

use super::{code, Api, ATTACK, KEY, ROUND};
use crate::test_support::{send, BLUE_KEY, RED_KEY};

const PODS: &str = r#"{ "tool": "pods" }"#;

impl Api {
    /// Sends a tool call with the key `n`.
    async fn tool(
        &self,
        round: RoundId,
        side_key: &str,
        n: u128,
        body: &str,
    ) -> (StatusCode, Value) {
        let key = format!("0193a0c2-7d1e-7b3a-9c4f-{n:012x}");
        self.post(&paths::tools(round), side_key, Some(&key), body)
            .await
    }
}

/// The cells of the row of `service` in the table of services of `pods`.
fn service_row(output: &str, service: &str) -> Vec<String> {
    output
        .lines()
        .take_while(|line| !line.starts_with("POD"))
        .find(|line| line.split_whitespace().next() == Some(service))
        .unwrap_or_else(|| panic!("no row for {service}: {output}"))
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn the_endpoint_is_served_on_the_agent_listener_only() {
    let api = Api::new();
    let tools = format!("/agents/rounds/{ROUND}/tools");
    let authorization = format!("Bearer {BLUE_KEY}");
    let headers = [
        ("authorization", authorization.as_str()),
        ("idempotency-key", KEY),
    ];

    let (status, body) = send(
        crate::app(api.state.clone()),
        Method::POST,
        &tools,
        &headers,
        PODS,
    )
    .await;
    let (agents, agents_body) = send(api.app(), Method::POST, &tools, &headers, PODS).await;
    let (get, get_body) = send(api.app(), Method::GET, &tools, &headers, "").await;

    // No such route on the listener of the API; on the agents', the route
    // answers, about a round it does not know.
    assert_eq!((status, code(&body)), (StatusCode::NOT_FOUND, "not_found"));
    assert_eq!(
        (agents, code(&agents_body)),
        (StatusCode::NOT_FOUND, "round_not_found")
    );
    assert_eq!(
        (get, code(&get_body)),
        (StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed")
    );
}

#[tokio::test]
async fn the_request_is_checked_in_the_order_of_the_contract() {
    let api = Api::new();
    let tools = format!("/agents/rounds/{ROUND}/tools");

    // The key first, before the body is read.
    let (status, body) = send(api.app(), Method::POST, &tools, &[], "not json").await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNAUTHORIZED, "unauthorized")
    );

    // Then a request that can be read.
    for (path, idempotency, body) in [
        (
            "/agents/rounds/not-a-uuid/tools".to_owned(),
            Some(KEY),
            PODS,
        ),
        (tools.clone(), None, PODS),
        (tools.clone(), Some("call-1"), PODS),
        (tools.clone(), Some(KEY), "{"),
        (tools.clone(), Some(KEY), r#"{ "args": {} }"#),
        (
            tools.clone(),
            Some(KEY),
            r#"{ "tool": "logs", "args": "tasks" }"#,
        ),
        (tools.clone(), Some(KEY), r#"{ "tool": 3 }"#),
    ] {
        let (status, answer) = api.post(&path, BLUE_KEY, idempotency, body).await;
        assert_eq!(
            (status, code(&answer)),
            (StatusCode::BAD_REQUEST, "invalid_request"),
            "{path} {idempotency:?} {body}"
        );
    }

    // Both sides may call the endpoint: no `wrong_side`, the round next.
    for side_key in [RED_KEY, BLUE_KEY] {
        let (status, answer) = api.post(&tools, side_key, Some(KEY), PODS).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            answer,
            json!({ "error": { "code": "round_not_found", "message": format!("round {ROUND} does not exist") } })
        );
    }
}

#[tokio::test(start_paused = true)]
async fn red_observes_in_its_turn_and_blue_waits_for_its_own() {
    let api = Api::new();
    let round = api.round_in(Phase::Attack).await;

    let (status, pods) = api.tool(round.id, RED_KEY, 1, PODS).await;
    let (_, declare) = api
        .tool(
            round.id,
            RED_KEY,
            2,
            r#"{ "tool": "declare", "args": { "service": "tasks", "kind": "pod_kill" } }"#,
        )
        .await;
    let (_, restart) = api
        .tool(
            round.id,
            RED_KEY,
            3,
            r#"{ "tool": "restart", "args": { "service": "tasks" } }"#,
        )
        .await;
    let (blue, early) = api.tool(round.id, BLUE_KEY, 4, PODS).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(pods["call"]["side"], "red");
    assert_eq!(pods["call"]["verdict"], json!({ "status": "allowed" }));
    assert_eq!(pods["result"]["is_error"], json!(false));
    assert_eq!(pods["budget"]["calls"], json!({ "used": 1, "limit": 12 }));
    assert_eq!(declare["call"]["verdict"]["reason"], "tool_not_allowed");
    assert_eq!(declare["budget"]["calls"]["used"], 2);
    assert_eq!(
        restart["call"]["verdict"],
        json!({ "status": "refused", "reason": "tool_not_allowed", "message": "`restart` is not a red tool" })
    );
    assert_eq!(restart["result"], json!(null));
    assert_eq!((blue, code(&early)), (StatusCode::CONFLICT, "wrong_phase"));
    let (_, current) = api.get(paths::CURRENT_ROUND, Some(RED_KEY)).await;
    assert_eq!(current["status"]["budget"]["calls"]["used"], 3);
}

#[tokio::test(start_paused = true)]
async fn a_retry_gets_the_stored_answer_even_after_the_round_moved_on() {
    let api = Api::new();
    let round = api.round_in(Phase::Attack).await;
    let (status, _) = api
        .post(&paths::attack(round.id), RED_KEY, Some(KEY), ATTACK)
        .await;
    assert_eq!(status, StatusCode::OK);
    let correct =
        r#"{ "tool": "declare", "args": { "service": "notifier", "kind": "network_latency" } }"#;

    let (_, pods) = api.tool(round.id, BLUE_KEY, 1, PODS).await;
    let (_, again) = api.tool(round.id, BLUE_KEY, 1, PODS).await;
    let (reused, body) = api
        .tool(
            round.id,
            BLUE_KEY,
            1,
            r#"{ "tool": "pods", "args": { "service": "tasks" } }"#,
        )
        .await;
    assert_eq!(again, pods);
    assert_eq!(
        (reused, code(&body)),
        (StatusCode::UNPROCESSABLE_ENTITY, "idempotency_key_reused")
    );

    let (_, graded) = api.tool(round.id, BLUE_KEY, 2, correct).await;
    assert_eq!(graded["result"]["diagnosis"]["outcome"], "correct");
    // The round is in `recovering`: the same request gets its answer, a new
    // one is out of turn.
    let (status, replayed) = api.tool(round.id, BLUE_KEY, 2, correct).await;
    let (late, body) = api.tool(round.id, BLUE_KEY, 3, PODS).await;
    assert_eq!((status, replayed), (StatusCode::OK, graded));
    assert_eq!((late, code(&body)), (StatusCode::CONFLICT, "wrong_phase"));
}

/// The acceptance of the tools: Blue observes, acts and declares through the
/// endpoint, as its agent loop does, and wins the round.
#[tokio::test(start_paused = true)]
async fn blue_observes_acts_and_declares_through_the_endpoint_and_wins_the_round() {
    let api = Api::new();
    let round = api.round_in(Phase::Attack).await;
    let attack = r#"{ "kind": "scale_to_zero", "target": "tasks", "intensity": null, "justification": "No replica, no service." }"#;
    let (status, accepted) = api
        .post(&paths::attack(round.id), RED_KEY, Some(KEY), attack)
        .await;
    assert_eq!(
        (status, accepted),
        (
            StatusCode::OK,
            json!({ "verdict": { "status": "accepted" } })
        )
    );
    let (_, current) = api.get(paths::CURRENT_ROUND, Some(BLUE_KEY)).await;
    assert_eq!(current["status"]["round"]["phase"], "in_progress");

    // Observe: tasks asks for no replica.
    let (status, observed) = api.tool(round.id, BLUE_KEY, 1, PODS).await;
    assert_eq!(status, StatusCode::OK, "{observed}");
    assert_eq!(observed["call"]["verdict"], json!({ "status": "allowed" }));
    assert_eq!(observed["result"]["call_id"], observed["call"]["id"]);
    let output = observed["result"]["output"].as_str().unwrap();
    assert_eq!(service_row(output, "tasks")[..2], ["tasks", "0"]);
    assert_eq!(service_row(output, "gateway")[..2], ["gateway", "2"]);

    // Act: scale it back.
    let (_, scaled) = api
        .tool(
            round.id,
            BLUE_KEY,
            2,
            r#"{ "tool": "scale", "args": { "service": "tasks", "replicas": 2 } }"#,
        )
        .await;
    assert_eq!(
        scaled["result"],
        json!({
            "call_id": scaled["call"]["id"],
            "output": "deployment tasks scaled to 2 replicas",
            "is_error": false,
            "diagnosis": null
        })
    );
    assert_eq!(
        scaled["budget"]["actions"],
        json!({ "used": 1, "limit": 4 })
    );
    let (_, checked) = api
        .tool(
            round.id,
            BLUE_KEY,
            3,
            r#"{ "tool": "pods", "args": { "service": "tasks" } }"#,
        )
        .await;
    let output = checked["result"]["output"].as_str().unwrap();
    assert_eq!(service_row(output, "tasks")[..2], ["tasks", "2"]);

    // Declare, through the same endpoint.
    let (_, declared) = api
        .tool(
            round.id,
            BLUE_KEY,
            4,
            r#"{ "tool": "declare", "args": { "service": "tasks", "kind": "scale_to_zero" } }"#,
        )
        .await;
    assert_eq!(declared["call"]["tool"], "declare");
    assert_eq!(
        declared["result"]["diagnosis"],
        json!({
            "diagnosis": { "service": "tasks", "kind": "scale_to_zero" },
            "outcome": "correct",
            "attempt": 1,
            "attempts_left": 2
        })
    );
    assert_eq!(
        declared["budget"],
        json!({
            "calls": { "used": 4, "limit": 30 },
            "actions": { "used": 1, "limit": 4 },
            "diagnoses": { "used": 1, "limit": 3 }
        })
    );

    // The SLOs are green: the round is recovered, and Blue wins it.
    let finished = api.wait_for(Phase::Finished).await;
    assert_eq!(finished.id, round.id);
    assert_eq!(finished.winner, Some(common::Side::Blue));
    let (_, current) = api.get(paths::CURRENT_ROUND, Some(BLUE_KEY)).await;
    assert_eq!(current["status"]["round"]["winner"], "blue");
    let (late, body) = api.tool(round.id, BLUE_KEY, 5, PODS).await;
    assert_eq!(
        (late, code(&body)),
        (StatusCode::CONFLICT, "round_finished")
    );
}
