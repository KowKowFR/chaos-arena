//! The `agents` binary run the way the cluster runs it: configuration from
//! the environment only, JSON lines on standard output, SIGTERM to stop.
//!
//! A local HTTP server stands in for the referee. No round is ever open, so
//! no model is called and no key of the Claude API is used.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};
use tokio::time::timeout;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const RED_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
const BLUE_KEY: &str = "fedcba9876543210fedcba9876543210fedcba9876543210";
const API_KEY: &str = "sk-ant-test-never-sent";
const PATIENCE: Duration = Duration::from_secs(20);

/// The binary, with an empty environment: what is not set here is not set.
fn agents() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agents"));
    command
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}

/// A process of `side` that plays against `referee`.
fn pod(side: &str, referee: &MockServer) -> Command {
    let mut command = agents();
    command
        .env("AGENT_SIDE", side)
        .env("REFEREE_URL", referee.uri())
        .env("RED_AGENT_KEY", RED_KEY)
        .env("BLUE_AGENT_KEY", BLUE_KEY)
        .env("ANTHROPIC_API_KEY", API_KEY);
    command
}

/// The log of a running process, read line by line.
struct Log {
    lines: Lines<BufReader<ChildStdout>>,
    read: Vec<String>,
}

impl Log {
    fn of(child: &mut Child) -> Self {
        Self {
            lines: BufReader::new(child.stdout.take().unwrap()).lines(),
            read: Vec::new(),
        }
    }

    /// Reads until a line with `message`, and returns it.
    async fn until(&mut self, message: &str) -> Value {
        let found = timeout(PATIENCE, async {
            while let Some(line) = self.lines.next_line().await.unwrap() {
                self.read.push(line.clone());
                let value: Value = serde_json::from_str(&line)
                    .unwrap_or_else(|error| panic!("not a JSON line ({error}): {line}"));
                if value["message"] == message {
                    return Some(value);
                }
            }
            None
        })
        .await;
        match found {
            Ok(Some(value)) => value,
            _ => panic!("no line `{message}` in:\n{}", self.read.join("\n")),
        }
    }

    /// Reads what is left, once the process has exited.
    async fn rest(&mut self) -> Vec<String> {
        while let Some(line) = self.lines.next_line().await.unwrap() {
            self.read.push(line);
        }
        self.read.clone()
    }
}

fn terminate(child: &Child) {
    let pid = child.id().unwrap().to_string();
    let status = std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .unwrap();
    assert!(status.success());
}

/// Every line is a JSON object of the log format, and none shows a key.
fn assert_clean(lines: &[String]) {
    for line in lines {
        let value: Value = serde_json::from_str(line).unwrap();
        assert_eq!(value["service"], "agents", "{line}");
        assert!(value["timestamp"].is_string(), "{line}");
        assert!(value["level"].is_string(), "{line}");
        for secret in [RED_KEY, BLUE_KEY, API_KEY] {
            assert!(!line.contains(secret), "a key is shown: {line}");
        }
    }
}

#[tokio::test]
async fn without_a_side_the_process_exits_with_status_1_and_says_why() {
    let output = agents().output().await.unwrap();

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<String> = stdout.lines().map(str::to_owned).collect();
    assert_clean(&lines);
    let last: Value = serde_json::from_str(lines.last().unwrap()).unwrap();
    assert_eq!(last["level"], "ERROR");
    assert_eq!(last["message"], "agents failed");
    assert_eq!(
        last["error"],
        "invalid configuration: AGENT_SIDE is required"
    );
}

#[tokio::test]
async fn a_red_process_waits_for_its_turn_and_stops_cleanly_on_sigterm() {
    let referee = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/agents/rounds/current"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "cursor": "idle",
            "side": "red",
            "now": "2026-12-08T12:00:00Z",
            "status": null,
        })))
        .mount(&referee)
        .await;
    let mut child = pod("red", &referee).spawn().unwrap();
    let mut log = Log::of(&mut child);

    let started = log.until("agents started").await;
    assert_eq!(started["side"], "red");
    assert_eq!(started["model"], "claude-sonnet-5-5");
    assert_eq!(started["connection"], "api_credits");
    assert_eq!(started["prompt"], "red-v1");
    assert_eq!(started["referee_url"], format!("{}/", referee.uri()));
    log.until("Red agent started; record the prompt and the fallback seed with the results")
        .await;

    // It asks whose turn it is, with Red's key, about once a second.
    let asked = timeout(PATIENCE, async {
        loop {
            let requests = referee.received_requests().await.unwrap();
            if requests.len() >= 2 {
                return requests;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    for request in &asked {
        assert_eq!(request.url.path(), "/agents/rounds/current");
        assert_eq!(
            request.headers.get("authorization").unwrap(),
            &format!("Bearer {RED_KEY}")
        );
    }
    assert!(child.try_wait().unwrap().is_none());

    terminate(&child);
    let status = timeout(PATIENCE, child.wait()).await.unwrap().unwrap();
    assert_eq!(status.code(), Some(0));
    log.until("stop signal received").await;
    let stopped = log.until("agents stopped").await;
    assert_eq!(stopped["side"], "red");
    assert_eq!(stopped["recorded"], 0);
    assert_clean(&log.rest().await);
}

#[tokio::test]
async fn a_key_the_referee_refuses_does_not_stop_the_process() {
    let referee = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/agents/rounds/current"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": { "code": "unauthorized", "message": "unknown key" },
        })))
        .mount(&referee)
        .await;
    let mut child = pod("blue", &referee).spawn().unwrap();
    let mut log = Log::of(&mut child);

    let started = log.until("agents started").await;
    assert_eq!(started["side"], "blue");
    assert_eq!(started["model"], "claude-opus-5-5");
    assert_eq!(started["prompt"], "blue-v1");
    assert_eq!(started["round_time_limit_ms"], 300_000);
    assert_eq!(started["error_rate_threshold"], 0.01);
    assert_eq!(started["latency_p95_threshold_ms"], 150.0);
    assert_eq!(
        started["service_latency_series"],
        "slo:service_latency_p95:30s"
    );
    assert!(started["scoring_table"]
        .as_str()
        .unwrap()
        .starts_with("Your points:\n"));

    let stopped = log
        .until("the agent stopped; a new one starts after a pause")
        .await;
    assert_eq!(stopped["level"], "ERROR");
    assert_eq!(stopped["side"], "blue");
    assert_eq!(stopped["restart_in_ms"], 10_000);
    assert_eq!(
        stopped["error"],
        "the Blue agent cannot talk to the referee: the referee does not recognise the side key: \
         unknown key"
    );
    assert!(stopped["hint"].as_str().unwrap().contains("agent-keys"));
    // Still running, in its pause: no crash, no restart of the container.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(child.try_wait().unwrap().is_none());

    terminate(&child);
    let status = timeout(Duration::from_secs(5), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status.code(), Some(0));
    log.until("agents stopped").await;
    assert_clean(&log.rest().await);
}
