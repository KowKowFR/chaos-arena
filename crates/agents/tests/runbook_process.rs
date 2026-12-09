//! One round of the runbook Blue baseline, end to end: the `agents` binary
//! run as the Blue pod is, against a local HTTP server that answers the way
//! the referee's agent API does. The status of the round names the runbook
//! as Blue's player, so the Blue process plays it without its model: the
//! key of the Claude API it is given is never used. The round is a
//! `scale_to_zero` on notifier.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BLUE_KEY: &str = "fedcba9876543210fedcba9876543210fedcba9876543210";
const API_KEY: &str = "sk-ant-test-never-sent";
const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
const TOURNAMENT: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";
const PATIENCE: Duration = Duration::from_secs(30);

const PODS: &str = "\
SERVICE   DESIRED  PODS  READY
gateway   1        1     1
tasks     1        1     1
notifier  0        0     0
POD        SERVICE  READY  STATUS   RESTARTS  LAST_EXIT  EXITED  AGE
gateway-1  gateway  1/1    Running  0         -          -       3h
tasks-1    tasks    1/1    Running  0         -          -       3h";

fn budget(calls: u32, actions: u32, diagnoses: u32) -> Value {
    json!({
        "calls": { "used": calls, "limit": 30 },
        "actions": { "used": actions, "limit": 4 },
        "diagnoses": { "used": diagnoses, "limit": 3 },
    })
}

/// The answer to an allowed tool call.
fn allowed(
    id: &str,
    tool: &str,
    args: Value,
    output: &str,
    diagnosis: Value,
    budget: Value,
) -> Value {
    json!({
        "call": {
            "id": id,
            "side": "blue",
            "tool": tool,
            "args": args,
            "verdict": { "status": "allowed" },
        },
        "result": { "call_id": id, "output": output, "is_error": false, "diagnosis": diagnosis },
        "budget": budget,
    })
}

async fn mount_tool(referee: &MockServer, tool: &str, answer: Value) {
    Mock::given(method("POST"))
        .and(path(format!("/agents/rounds/{ROUND}/tools")))
        .and(body_partial_json(json!({ "tool": tool })))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(referee)
        .await;
}

#[tokio::test]
async fn a_runbook_blue_pod_plays_a_round_through_the_agent_api() {
    let referee = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/agents/rounds/current"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "cursor": "round-1-in_progress",
            "side": "blue",
            "now": "2026-12-09T12:00:30Z",
            "status": {
                "round": {
                    "id": ROUND,
                    "tournament_id": TOURNAMENT,
                    "number": 1,
                    "phase": "in_progress",
                    "score": { "red": 0, "blue": 0 },
                    "winner": null,
                    "opened_at": "2026-12-09T12:00:00Z",
                    "finished_at": null,
                },
                "phase_deadline": "2026-12-09T12:05:30Z",
                "budget": budget(0, 0, 0),
                "player": { "kind": "runbook" },
            },
        })))
        .mount(&referee)
        .await;
    mount_tool(
        &referee,
        "pods",
        allowed(
            "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d11",
            "pods",
            json!({}),
            PODS,
            Value::Null,
            budget(1, 0, 0),
        ),
    )
    .await;
    mount_tool(
        &referee,
        "scale",
        allowed(
            "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d12",
            "scale",
            json!({ "service": "notifier", "replicas": 1 }),
            "deployment notifier scaled to 1 replica",
            Value::Null,
            budget(2, 1, 0),
        ),
    )
    .await;
    let diagnosis = json!({ "service": "notifier", "kind": "scale_to_zero" });
    mount_tool(
        &referee,
        "declare",
        allowed(
            "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d13",
            "declare",
            diagnosis.clone(),
            "correct",
            json!({ "diagnosis": diagnosis, "outcome": "correct", "attempt": 1, "attempts_left": 2 }),
            budget(3, 1, 1),
        ),
    )
    .await;
    Mock::given(method("POST"))
        .and(path(format!("/agents/rounds/{ROUND}/text")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "last_seq": 1 })))
        .mount(&referee)
        .await;

    let mut child = Command::new(env!("CARGO_BIN_EXE_agents"))
        .env_clear()
        .env("AGENT_SIDE", "blue")
        .env("REFEREE_URL", referee.uri())
        .env("BLUE_AGENT_KEY", BLUE_KEY)
        .env("ANTHROPIC_API_KEY", API_KEY)
        // Nothing may reach a model provider: this origin refuses anything.
        .env("ANTHROPIC_BASE_URL", "http://127.0.0.1:9")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut read = Vec::new();
    let over = timeout(PATIENCE, async {
        while let Some(line) = lines.next_line().await.unwrap() {
            read.push(line.clone());
            let value: Value = serde_json::from_str(&line).unwrap();
            if value["message"] == "runbook Blue's round is over" {
                return Some(value);
            }
        }
        None
    })
    .await;
    let Ok(Some(over)) = over else {
        panic!("the round did not end:\n{}", read.join("\n"));
    };
    child.kill().await.unwrap();

    assert_eq!(over["side"], "blue");
    assert_eq!(over["rule"], "zero_replicas");
    assert_eq!(over["calls"], 3);
    assert_eq!(over["end"], "solved");
    assert!(
        read.iter()
            .any(|line| line.contains("Blue plays the round with the runbook")),
        "{}",
        read.join("\n")
    );
    for line in &read {
        assert!(!line.contains(API_KEY), "a key is shown: {line}");
    }

    let requests = referee.received_requests().await.unwrap();
    for request in &requests {
        assert_eq!(
            request.headers.get("authorization").unwrap(),
            &format!("Bearer {BLUE_KEY}")
        );
        assert_ne!(request.url.path(), "/agents/usage", "no model, no usage");
    }
    let tools: Vec<Value> = requests
        .iter()
        .filter(|request| request.url.path().ends_with("/tools"))
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect();
    assert_eq!(
        tools,
        [
            json!({ "tool": "pods", "args": { "service": null } }),
            json!({ "tool": "scale", "args": { "service": "notifier", "replicas": 1 } }),
            json!({ "tool": "declare", "args": { "service": "notifier", "kind": "scale_to_zero" } }),
        ]
    );
    let text: Vec<String> = requests
        .iter()
        .filter(|request| request.url.path().ends_with("/text"))
        .map(|request| {
            let chunk: Value = serde_json::from_slice(&request.body).unwrap();
            chunk["text"].as_str().unwrap().to_owned()
        })
        .collect();
    let text = text.concat();
    assert!(
        text.contains("Finding: notifier asks for zero replicas."),
        "{text}"
    );
    assert!(
        text.contains("Declaring scale_to_zero on notifier."),
        "{text}"
    );
}
