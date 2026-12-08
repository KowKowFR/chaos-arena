//! The `eval` binary end to end, against a fake referee served by wiremock:
//! arguments, exit codes, files written, and a second run that resumes.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::Path;
use std::process::{Command, Output, Stdio};

use common::read_api::{TournamentConfig, UsagePeriod};
use serde_json::Value;
use support::{
    ai_vs_ai, at, budget, catalogue, finished, matchup_over, matchup_running, results, running,
    stopped, toml_of, tournament_id, usage_report, TempDir,
};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const EXIT_REFUSED: i32 = 3;
const EXIT_STOPPED: i32 = 4;

fn two_rounds() -> TournamentConfig {
    TournamentConfig {
        rounds: 2,
        ..ai_vs_ai()
    }
}

/// Runs the binary with `args` and no terminal on its standard input.
async fn eval(args: Vec<String>) -> Output {
    tokio::task::spawn_blocking(move || {
        Command::new(env!("CARGO_BIN_EXE_eval"))
            .args(&args)
            .env_remove("ARENA_REFEREE_URL")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    })
    .await
    .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// A referee that knows no tournament, offers the models of the roadmap and
/// has used 30 dollars of credits this month.
async fn referee() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(catalogue()))
        .mount(&server)
        .await;
    for period in [UsagePeriod::Month, UsagePeriod::Tournament] {
        Mock::given(method("GET"))
            .and(path("/api/usage"))
            .and(query_param("period", period.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(usage_report(
                period,
                None,
                at("15:00:00"),
                budget(30_000_000),
            )))
            .mount(&server)
            .await;
    }
    server
}

/// The tournament is created once, runs for one poll, then ends as `end`
/// says.
async fn plays(server: &MockServer, end: common::read_api::Tournament, creations: u64) {
    let id = end.id;
    Mock::given(method("POST"))
        .and(path("/api/tournaments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(running(id, two_rounds())))
        .expect(creations)
        .mount(server)
        .await;
    let results_path = format!("/api/tournaments/{id}/results");
    Mock::given(method("GET"))
        .and(path(results_path.as_str()))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(results(id, vec![matchup_running(id, two_rounds())])),
        )
        .up_to_n_times(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(results_path.as_str()))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(results(id, vec![matchup_over(end)])),
        )
        .mount(server)
        .await;
}

fn write_config(dir: &Path, name: &str, config: &TournamentConfig) -> String {
    let path = dir.join(name);
    std::fs::write(&path, toml_of(config)).unwrap();
    path.display().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn help_lists_the_commands_and_the_exit_codes() {
    let output = eval(args(&["--help"])).await;

    assert!(output.status.success());
    let help = text(&output);
    for expected in ["run", "series", "status", "Exit codes: 0 finished"] {
        assert!(help.contains(expected), "{expected}\n{help}");
    }
    let run = text(&eval(args(&["run", "--help"])).await);
    for expected in [
        "--out <DIR>",
        "--dry-run",
        "--rounds <N>",
        "--adopt <LABEL=ID>",
    ] {
        assert!(run.contains(expected), "{expected}\n{run}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_typo_in_the_file_is_refused_with_its_fix() {
    let temp = TempDir::new("cli-typo");
    let config = temp.path().join("1-ai.toml");
    std::fs::write(
        &config,
        toml_of(&two_rounds()).replace("rounds = 2", "round = 2"),
    )
    .unwrap();
    let out = temp.path().join("run");

    let output = eval(args(&[
        "run",
        config.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--referee",
        "http://127.0.0.1:9",
    ]))
    .await;

    assert_eq!(
        output.status.code(),
        Some(EXIT_REFUSED),
        "{}",
        text(&output)
    );
    assert!(text(&output).contains("unknown field `round` (did you mean `rounds`?)"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dry_run_creates_nothing() {
    let server = referee().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let temp = TempDir::new("cli-dry-run");
    let config = write_config(temp.path(), "1-ai.toml", &two_rounds());
    let out = temp.path().join("run");

    let output = eval(args(&[
        "run",
        &config,
        "--out",
        out.to_str().unwrap(),
        "--referee",
        &server.uri(),
        "--dry-run",
    ]))
    .await;

    assert!(output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("Dry run: the configuration is valid and nothing was created."));
    assert!(!out.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_terminal_nothing_starts_without_yes() {
    let server = referee().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let temp = TempDir::new("cli-no-yes");
    let config = write_config(temp.path(), "1-ai.toml", &two_rounds());
    let out = temp.path().join("run");

    let output = eval(args(&[
        "run",
        &config,
        "--out",
        out.to_str().unwrap(),
        "--referee",
        &server.uri(),
    ]))
    .await;

    assert_eq!(
        output.status.code(),
        Some(EXIT_REFUSED),
        "{}",
        text(&output)
    );
    assert!(text(&output).contains("pass --yes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_matchup_is_played_exported_and_not_played_twice() {
    let server = referee().await;
    let id = tournament_id(1);
    plays(&server, finished(id, two_rounds()), 1).await;
    let temp = TempDir::new("cli-run");
    let config = write_config(temp.path(), "1-ai.toml", &two_rounds());
    let out = temp.path().join("run");
    let command = args(&[
        "run",
        &config,
        "--out",
        out.to_str().unwrap(),
        "--referee",
        &server.uri(),
        "--yes",
        "--poll-interval",
        "20ms",
    ]);

    let first = eval(command.clone()).await;

    assert!(first.status.success(), "{}", text(&first));
    let output = text(&first);
    assert!(
        output.contains("Done: every matchup finished and is exported."),
        "{output}"
    );
    let folder = out.join("1-ai");
    for file in ["results.json", "rounds.csv", "faults.csv", "matchups.csv"] {
        assert!(folder.join(file).exists(), "{file}");
    }
    let envelope: Value =
        serde_json::from_slice(&std::fs::read(folder.join("results.json")).unwrap()).unwrap();
    assert_eq!(envelope["tournament_id"], id.to_string());
    assert_eq!(envelope["results"]["tournament_id"], id.to_string());
    let state: Value =
        serde_json::from_slice(&std::fs::read(out.join("state.json")).unwrap()).unwrap();
    assert_eq!(state["matchups"][0]["step"]["state"], "exported");

    // The same command again: everything is done, nothing is created.
    let second = eval(command).await;

    assert!(second.status.success(), "{}", text(&second));
    assert!(
        text(&second).contains("1-ai: already done"),
        "{}",
        text(&second)
    );

    let status = eval(args(&["status", "--out", out.to_str().unwrap()])).await;
    assert!(status.status.success());
    assert!(
        text(&status).contains("finished, exported to"),
        "{}",
        text(&status)
    );
    // `expect(1)` on the creation is checked when the server is dropped.
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tournament_stopped_by_the_referee_has_its_own_exit_code() {
    let server = referee().await;
    let id = tournament_id(2);
    plays(
        &server,
        stopped(id, two_rounds(), "the target did not recover"),
        1,
    )
    .await;
    let temp = TempDir::new("cli-stopped");
    let config = write_config(temp.path(), "1-ai.toml", &two_rounds());
    let out = temp.path().join("run");

    let output = eval(args(&[
        "run",
        &config,
        "--out",
        out.to_str().unwrap(),
        "--referee",
        &server.uri(),
        "--yes",
        "--poll-interval",
        "20ms",
    ]))
    .await;

    assert_eq!(
        output.status.code(),
        Some(EXIT_STOPPED),
        "{}",
        text(&output)
    );
    let output = text(&output);
    assert!(
        output.contains("1-ai: STOPPED by the referee (the target did not recover)"),
        "{output}"
    );
    assert!(
        output.contains(
            "Stopped by the referee before the last round: 1-ai (the target did not recover)"
        ),
        "{output}"
    );
    assert!(out.join("1-ai").join("rounds.csv").exists());
}
