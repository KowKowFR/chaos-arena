//! Runs the real `referee` binary: startup, migrations, `/healthz`, the live
//! stream, shutdown on a signal and startup failures.
//!
//! The referee does not start without its database, so the tests that need a
//! running referee need PostgreSQL: each gets a schema of its own (see
//! `support`) and is skipped with a message when `DATABASE_URL` is not set,
//! except in CI where that is a failure. The tests of the failures that
//! happen before the database is used run everywhere.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::future::Future;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use support::TestDb;

const DEADLINE: Duration = Duration::from_secs(20);
/// A well-formed connection string for the tests that fail before the
/// database is used.
const DATABASE_URL: &str = "postgres://arena:s3cret@127.0.0.1:5432/arena";

/// Runs a future to completion: these tests are synchronous, the database
/// helpers are not.
fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// Creates the schema of the test, or returns `None` when the test must be
/// skipped.
fn test_db() -> Option<TestDb> {
    block_on(TestDb::create())
}

/// The names of the tables of the test schema.
fn tables(test_db: &TestDb) -> Vec<String> {
    block_on(async {
        let pool = test_db.pool().await;
        let tables = sqlx::query_scalar(
            "SELECT table_name::text FROM information_schema.tables \
             WHERE table_schema = current_schema() ORDER BY table_name",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        pool.close().await;
        tables
    })
}

/// A `referee` command that sees only the given environment variables.
fn referee(vars: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_referee"));
    command.env_clear().envs(vars.iter().copied());
    command
}

/// The side keys the tests give the referee.
const RED_KEY: &str = "red-0123456789abcdef0123456789abcdef0123456789";
const BLUE_KEY: &str = "blue-0123456789abcdef0123456789abcdef012345678";

/// A running referee whose JSON log lines are collected. Killed on drop so a
/// failed assertion never leaves a process behind.
struct Running {
    child: Child,
    logs: Receiver<Value>,
    /// Where the agent API listens.
    agents: SocketAddr,
}

impl Running {
    /// Starts the referee on free local ports, against the schema of the
    /// test, and waits until it listens.
    fn start(test_db: &TestDb) -> (Self, SocketAddr) {
        let mut child = referee(&[
            ("DATABASE_URL", test_db.url()),
            ("LISTEN_ADDR", "127.0.0.1:0"),
            ("AGENTS_LISTEN_ADDR", "127.0.0.1:0"),
            ("RED_AGENT_KEY", RED_KEY),
            ("BLUE_AGENT_KEY", BLUE_KEY),
            // Nothing listens there: no reading of the SLOs, quickly.
            ("PROMETHEUS_URL", "http://127.0.0.1:9"),
            ("LOG_FORMAT", "json"),
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (sender, logs) = mpsc::channel();
        thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                let entry = serde_json::from_str(&line).expect("every log line is JSON");
                if sender.send(entry).is_err() {
                    break;
                }
            }
        });

        let mut running = Self {
            child,
            logs,
            agents: "127.0.0.1:0".parse().unwrap(),
        };
        running.wait_for_log("database migrations applied");
        let listening = running.wait_for_log("listening");
        let addr = listening["fields"]["addr"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let agents = running.wait_for_log("agent API listening");
        running.agents = agents["fields"]["addr"].as_str().unwrap().parse().unwrap();
        (running, addr)
    }

    /// Returns the next log entry with this message.
    fn wait_for_log(&self, message: &str) -> Value {
        let deadline = Instant::now() + DEADLINE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let entry = self
                .logs
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("no {message:?} log entry"));
            if entry["fields"]["message"] == message {
                return entry;
            }
        }
    }

    fn send_signal(&self, signal: &str) {
        let status = Command::new("kill")
            .args([signal, &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn wait_for_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + DEADLINE;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "the referee did not exit");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Sends one `GET` over a fresh connection and returns the raw response.
fn http_get(addr: SocketAddr, path: &str) -> String {
    http_get_with(addr, path, "")
}

/// Sends one `GET` with extra header lines (each ending with `\r\n`) and
/// returns the raw response.
fn http_get_with(addr: SocketAddr, path: &str, headers: &str) -> String {
    let mut stream = TcpStream::connect_timeout(&addr, DEADLINE).unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\n{headers}Connection: close\r\n\r\n"
    )
    .unwrap();

    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn assert_serves_then_stops_on(signal: &str, logged_signal: &str) {
    let Some(test_db) = test_db() else {
        return;
    };
    let (mut running, addr) = Running::start(&test_db);

    let response = http_get(addr, "/healthz");
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    assert!(
        response.contains("content-type: application/json\r\n"),
        "{response}"
    );
    assert!(response.ends_with(r#"{"status":"ok"}"#), "{response}");

    running.send_signal(signal);

    let received = running.wait_for_log("shutdown signal received");
    assert_eq!(received["fields"]["signal"], logged_signal);
    running.wait_for_log("stopped");
    let status = running.wait_for_exit();
    assert!(status.success(), "{status}");

    block_on(test_db.drop());
}

#[test]
fn serves_healthz_then_stops_cleanly_on_sigterm() {
    assert_serves_then_stops_on("-TERM", "SIGTERM");
}

#[test]
fn serves_healthz_then_stops_cleanly_on_sigint() {
    assert_serves_then_stops_on("-INT", "SIGINT");
}

/// Creates the schema, then stores a tournament, its first round and `count`
/// events of it: what a referee that ran before would have left.
fn seed_events(test_db: &TestDb, count: u32) {
    use common::{EventPayload, Phase, PhaseChange, Round, RoundId, Score, TournamentId};
    use referee::db::{events, rounds, tournaments};
    use sqlx::types::Uuid;

    block_on(async {
        let pool = test_db.pool().await;
        referee::db::migrate(&pool).await.unwrap();
        let tournament = TournamentId(Uuid::from_u128(1));
        let round = Round {
            id: RoundId(Uuid::from_u128(2)),
            tournament_id: tournament,
            number: 1,
            phase: Phase::Open,
            score: Score::default(),
            winner: None,
            opened_at: "2026-12-07T14:45:00Z".parse().unwrap(),
            finished_at: None,
        };
        tournaments::insert(&pool, tournament, &serde_json::json!({}))
            .await
            .unwrap();
        rounds::insert(&pool, &round).await.unwrap();
        let instant = "2026-12-07T14:45:08Z".parse().unwrap();
        events::append(
            &pool,
            round.id,
            instant,
            EventPayload::RoundOpened(round.clone()),
        )
        .await
        .unwrap();
        for _ in 1..count {
            let phase = EventPayload::RoundPhase(PhaseChange {
                phase: Phase::Attack,
            });
            events::append(&pool, round.id, instant, phase)
                .await
                .unwrap();
        }
        pool.close().await;
    });
}

/// The spectators of a referee that is asked to stop must not keep it up:
/// the stream they hold open is a request that never finishes by itself.
#[test]
fn replays_the_stored_events_then_ends_the_open_streams_on_sigterm() {
    let Some(test_db) = test_db() else {
        return;
    };
    seed_events(&test_db, 3);
    let (mut running, addr) = Running::start(&test_db);

    let mut stream = TcpStream::connect_timeout(&addr, DEADLINE).unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    write!(stream, "GET /api/live HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
    let mut response = String::new();
    let mut buffer = [0; 4096];
    while !response.contains("id: 3\n") {
        let read = stream.read(&mut buffer).unwrap();
        assert_ne!(read, 0, "the stream ended early: {response}");
        response.push_str(std::str::from_utf8(&buffer[..read]).unwrap());
    }
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    assert!(
        response.contains("content-type: text/event-stream\r\n"),
        "{response}"
    );
    for (seq, name) in [(1, "round.opened"), (2, "round.phase"), (3, "round.phase")] {
        let message = format!("id: {seq}\ndata: {{\"seq\":{seq},");
        assert!(response.contains(&message), "{response}");
        assert!(
            response.contains(&format!(r#""type":"{name}""#)),
            "{response}"
        );
    }

    running.send_signal("-TERM");

    // The response is ended, not cut, and the process stops by itself.
    stream.read_to_string(&mut response).unwrap();
    assert!(response.ends_with("\r\n0\r\n\r\n"), "{response:?}");
    running.wait_for_log("stopped");
    let status = running.wait_for_exit();
    assert!(status.success(), "{status}");

    block_on(test_db.drop());
}

/// The agent API has a port of its own, with the side keys, and neither port
/// serves the other's paths: a network policy can then keep the agents away
/// from the live stream.
#[test]
fn serves_the_agent_api_on_its_own_port_and_nothing_else_there() {
    let Some(test_db) = test_db() else {
        return;
    };
    let (running, addr) = Running::start(&test_db);
    let agents = running.agents;
    assert_ne!(agents, addr);

    let red = http_get_with(
        agents,
        "/agents/rounds/current",
        &format!("Authorization: Bearer {RED_KEY}\r\n"),
    );
    assert!(red.starts_with("HTTP/1.1 200 OK\r\n"), "{red}");
    assert!(red.contains(r#""cursor":"idle","side":"red""#), "{red}");
    assert!(red.ends_with(r#""status":null}"#), "{red}");

    let anonymous = http_get(agents, "/agents/rounds/current");
    assert!(anonymous.starts_with("HTTP/1.1 401 "), "{anonymous}");
    assert!(
        anonymous.contains(r#""code":"unauthorized""#),
        "{anonymous}"
    );
    assert!(!anonymous.contains(RED_KEY));

    for (port, path) in [
        (agents, "/api/live"),
        (agents, "/healthz"),
        (addr, "/agents/rounds/current"),
    ] {
        let response = http_get(port, path);
        assert!(
            response.starts_with("HTTP/1.1 404 Not Found\r\n"),
            "{path}: {response}"
        );
    }

    drop(running);
    block_on(test_db.drop());
}

#[test]
fn unknown_route_returns_a_json_404() {
    let Some(test_db) = test_db() else {
        return;
    };
    let (running, addr) = Running::start(&test_db);

    let response = http_get(addr, "/nope");

    assert!(
        response.starts_with("HTTP/1.1 404 Not Found\r\n"),
        "{response}"
    );
    assert!(
        response.ends_with(r#"{"error":{"code":"not_found","message":"resource not found"}}"#),
        "{response}"
    );

    drop(running);
    block_on(test_db.drop());
}

#[test]
fn applies_the_migrations_at_startup_and_starts_again_on_a_migrated_database() {
    let Some(test_db) = test_db() else {
        return;
    };
    assert!(tables(&test_db).is_empty());

    let (first, _) = Running::start(&test_db);
    let created = tables(&test_db);
    for table in [
        "tournaments",
        "rounds",
        "attacks",
        "tool_calls",
        "diagnoses",
        "llm_calls",
        "events",
    ] {
        assert!(created.iter().any(|name| name == table), "{table}");
    }
    drop(first);

    // A restart finds every migration applied and changes nothing.
    let (second, addr) = Running::start(&test_db);
    let response = http_get(addr, "/healthz");
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
    assert_eq!(tables(&test_db), created);

    drop(second);
    block_on(test_db.drop());
}

#[test]
fn refuses_to_start_when_a_migration_fails() {
    let Some(test_db) = test_db() else {
        return;
    };
    // A table the first migration wants to create is already there.
    block_on(async {
        let pool = test_db.pool().await;
        sqlx::query("CREATE TABLE rounds (id integer)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    });

    let (output, stderr) = run_to_failure(&[
        ("DATABASE_URL", test_db.url()),
        ("LISTEN_ADDR", "127.0.0.1:0"),
        ("AGENTS_LISTEN_ADDR", "127.0.0.1:0"),
    ]);

    assert!(!output.status.success());
    assert!(
        stderr.contains("cannot apply the database migrations"),
        "{stderr}"
    );
    assert!(stderr.contains("rounds"), "{stderr}");
    // A migration is applied entirely or not at all.
    let left = tables(&test_db);
    assert!(!left.iter().any(|name| name == "tournaments"), "{left:?}");

    block_on(test_db.drop());
}

/// Runs the referee to completion; it is expected to fail at startup.
fn run_to_failure(vars: &[(&str, &str)]) -> (Output, String) {
    let output = referee(vars).output().unwrap();
    let stderr = String::from_utf8(output.stderr.clone()).unwrap();
    (output, stderr)
}

#[test]
fn refuses_to_start_without_a_database_url() {
    let (output, stderr) = run_to_failure(&[]);

    assert!(!output.status.success());
    assert!(stderr.contains("invalid configuration"), "{stderr}");
    assert!(
        stderr.contains("DATABASE_URL is required but not set"),
        "{stderr}"
    );
}

#[test]
fn refuses_to_start_with_an_invalid_setting() {
    let (output, stderr) = run_to_failure(&[
        ("DATABASE_URL", DATABASE_URL),
        ("LISTEN_ADDR", "localhost:8080"),
    ]);

    assert!(!output.status.success());
    assert!(
        stderr.contains(
            r#"LISTEN_ADDR is invalid: "localhost:8080" is not an IP address and port such as 0.0.0.0:8080"#
        ),
        "{stderr}"
    );
    assert!(!stderr.contains("s3cret"), "{stderr}");
}

#[test]
fn refuses_to_start_when_the_database_is_unreachable() {
    // A port that was free a moment ago: the connection is refused.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let database_url = format!("postgres://arena:s3cret@127.0.0.1:{port}/arena");

    let started = Instant::now();
    let (output, stderr) = run_to_failure(&[
        ("DATABASE_URL", &database_url),
        ("LISTEN_ADDR", "127.0.0.1:0"),
        ("AGENTS_LISTEN_ADDR", "127.0.0.1:0"),
    ]);

    assert!(!output.status.success());
    assert!(stderr.contains("cannot connect to PostgreSQL"), "{stderr}");
    assert!(!stderr.contains("s3cret"), "{stderr}");
    assert!(started.elapsed() < DEADLINE, "{:?}", started.elapsed());
}

#[test]
fn refuses_to_start_when_the_address_is_taken() {
    // The address is checked before the database, so none is needed here.
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap();

    let (output, stderr) = run_to_failure(&[
        ("DATABASE_URL", DATABASE_URL),
        ("LISTEN_ADDR", &addr.to_string()),
        ("AGENTS_LISTEN_ADDR", "127.0.0.1:0"),
    ]);

    assert!(!output.status.success());
    assert!(
        stderr.contains(&format!("failed to listen on {addr}")),
        "{stderr}"
    );
}

#[test]
fn refuses_to_start_when_the_address_of_the_agent_api_is_taken() {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap();

    let (output, stderr) = run_to_failure(&[
        ("DATABASE_URL", DATABASE_URL),
        ("LISTEN_ADDR", "127.0.0.1:0"),
        ("AGENTS_LISTEN_ADDR", &addr.to_string()),
    ]);

    assert!(!output.status.success());
    assert!(
        stderr.contains(&format!("failed to listen on {addr}")),
        "{stderr}"
    );
}

#[test]
fn refuses_to_start_with_only_one_side_key() {
    let (output, stderr) =
        run_to_failure(&[("DATABASE_URL", DATABASE_URL), ("RED_AGENT_KEY", RED_KEY)]);

    assert!(!output.status.success());
    assert!(
        stderr.contains("BLUE_AGENT_KEY is required but not set"),
        "{stderr}"
    );
    assert!(!stderr.contains(RED_KEY), "{stderr}");
}
