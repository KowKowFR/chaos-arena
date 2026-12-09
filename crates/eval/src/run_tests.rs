//! The run against a referee in memory, from every state a run can be left
//! in, with the time of Tokio paused.

use std::fs;
use std::time::Duration;

use common::read_api::{ErrorCode, TournamentConfig, TournamentStatus};

use super::{
    end_line, progress_line, Blocked, Cancel, Engine, GaveUp, Outcome, Settings, StoppedMatchup,
};
use crate::api::ApiError;
use crate::config::MatchupFile;
use crate::export::{RESULTS_FILE, SERIES_FOLDER};
use crate::fake::{bad_gateway, lost, status, unreachable, Call, Create, FakeReferee, TestClock};
use crate::state::{Origin, RunState, Step};
use crate::testing::{
    ai_vs_ai, ai_vs_runbook, at, finished, matchup_running, random_vs_ai, tournament_id, TempDir,
};

/// A configuration of `rounds` rounds.
fn short(config: TournamentConfig, rounds: u32) -> TournamentConfig {
    TournamentConfig { rounds, ..config }
}

fn file(label: &str, config: TournamentConfig) -> MatchupFile {
    MatchupFile {
        label: label.to_owned(),
        path: format!("configs/{label}.toml").into(),
        file_rounds: config.rounds,
        config,
    }
}

struct Harness {
    fake: FakeReferee,
    dir: TempDir,
    clock: TestClock,
    settings: Settings,
    cancel: Cancel,
    out: Vec<u8>,
}

impl Harness {
    fn new(name: &str) -> Self {
        Self {
            fake: FakeReferee::new(),
            dir: TempDir::new(name),
            clock: TestClock::new(),
            settings: Settings::default(),
            cancel: Cancel::never(),
            out: Vec::new(),
        }
    }

    async fn run(&mut self, plan: &[MatchupFile], state: &mut RunState, series: bool) -> Outcome {
        let mut engine = Engine::new(
            &self.fake,
            &self.clock,
            &mut self.out,
            self.dir.path(),
            "http://referee/",
            self.settings,
            self.cancel.clone(),
        );
        engine.run(plan, state, series).await.unwrap()
    }

    fn output(&self) -> String {
        String::from_utf8(self.out.clone()).unwrap()
    }

    /// The state as the file on the disk says.
    fn saved(&self) -> RunState {
        RunState::load(self.dir.path()).unwrap().unwrap()
    }
}

fn new_state(plan: &[MatchupFile]) -> RunState {
    RunState::new(plan, "http://referee/", at("21:00:00"))
}

fn exported_status(state: &RunState, index: usize) -> Option<TournamentStatus> {
    match state.step(index) {
        Some(Step::Exported { tournament, .. }) => Some(tournament.status),
        _ => None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_matchup_is_created_followed_and_exported() {
    let mut harness = Harness::new("run-fresh");
    let plan = [file("1-ai", short(ai_vs_ai(), 3))];
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(harness.fake.creates(), 1);
    assert_eq!(exported_status(&state, 0), Some(TournamentStatus::Finished));
    assert_eq!(harness.saved(), state);
    let folder = harness.dir.path().join("1-ai");
    assert!(folder.join(RESULTS_FILE).exists());
    // The marker is read before the creation, then the results are polled
    // every 15 seconds until the third round is over.
    assert_eq!(
        harness.fake.calls()[..2],
        [
            Call::Usage(common::read_api::UsagePeriod::Tournament),
            Call::Create(short(ai_vs_ai(), 3)),
        ]
    );
    assert_eq!(
        harness
            .fake
            .call_times(|call| matches!(call, Call::Results(_))),
        [0, 15, 30]
    );
    let output = harness.output();
    assert!(output.contains("1-ai: creating the tournament"), "{output}");
    assert!(
        output.contains("round 2/3 in progress | 1/3 finished"),
        "{output}"
    );
    assert!(
        output.contains("1-ai: finished in 18m 00s | 3/3 rounds finished"),
        "{output}"
    );
    assert!(output.contains("1-ai: results exported to"), "{output}");
}

#[tokio::test(start_paused = true)]
async fn a_running_tournament_is_followed_without_being_created_again() {
    let mut harness = Harness::new("run-resume-running");
    let plan = [file("1-ai", short(ai_vs_ai(), 3))];
    let id = harness.fake.insert(short(ai_vs_ai(), 3), 1);
    let mut state = new_state(&plan);
    state.set(
        0,
        Step::Running {
            tournament_id: id,
            origin: Origin::Created,
            since: at("21:00:00"),
        },
    );

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(harness.fake.creates(), 0);
    assert_eq!(harness.fake.calls(), [Call::Results(id), Call::Results(id)]);
    assert_eq!(exported_status(&state, 0), Some(TournamentStatus::Finished));
}

#[tokio::test(start_paused = true)]
async fn an_ended_tournament_is_exported_with_one_request() {
    let mut harness = Harness::new("run-resume-ended");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    let id = harness.fake.insert(short(ai_vs_ai(), 2), 2);
    let mut state = new_state(&plan);
    state.set(
        0,
        Step::Ended {
            tournament: harness.fake.tournament(id),
        },
    );

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(harness.fake.calls(), [Call::Results(id)]);
    assert_eq!(exported_status(&state, 0), Some(TournamentStatus::Finished));
}

#[tokio::test(start_paused = true)]
async fn an_exported_matchup_needs_nothing_from_the_referee() {
    let mut harness = Harness::new("run-resume-exported");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    let mut state = new_state(&plan);
    harness.run(&plan, &mut state, false).await;
    let calls = harness.fake.calls().len();
    let results = fs::read(harness.dir.path().join("1-ai").join(RESULTS_FILE)).unwrap();

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(harness.fake.calls().len(), calls);
    assert_eq!(
        fs::read(harness.dir.path().join("1-ai").join(RESULTS_FILE)).unwrap(),
        results
    );
    assert!(harness.output().contains("1-ai: already done: tournament"));
}

#[tokio::test(start_paused = true)]
async fn a_creation_that_landed_without_an_answer_is_found_not_sent_again() {
    let mut harness = Harness::new("run-creating-landed");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    let old = harness.fake.insert(ai_vs_runbook(), 20);
    let ours = harness.fake.insert(short(ai_vs_ai(), 2), 0);
    let mut state = new_state(&plan);
    state.set(
        0,
        Step::Creating {
            requested_at: at("21:00:00"),
            latest_before: Some(old),
        },
    );

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(harness.fake.creates(), 0);
    assert_eq!(state.step(0).and_then(Step::tournament_id), Some(ours));
    assert!(harness
        .output()
        .contains("the answer to its creation had been lost"));
}

#[tokio::test(start_paused = true)]
async fn a_creation_that_did_not_land_is_sent_again_once() {
    let mut harness = Harness::new("run-creating-nothing");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    let old = harness.fake.insert(ai_vs_runbook(), 20);
    let mut state = new_state(&plan);
    state.set(
        0,
        Step::Creating {
            requested_at: at("21:00:00"),
            latest_before: Some(old),
        },
    );

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(harness.fake.creates(), 1);
    assert_eq!(harness.fake.tournament_count(), 2);
    assert!(harness.output().contains(
        "1-ai: the creation sent at 2026-12-07 21:00Z created nothing; sending it again"
    ));
}

#[tokio::test(start_paused = true)]
async fn a_creation_in_doubt_is_left_to_a_person() {
    let mut harness = Harness::new("run-creating-doubt");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    let old = harness.fake.insert(ai_vs_runbook(), 20);
    let other = harness.fake.insert(random_vs_ai(), 20);
    let mut state = new_state(&plan);
    let creating = Step::Creating {
        requested_at: at("21:00:00"),
        latest_before: Some(old),
    };
    state.set(0, creating.clone());

    let outcome = harness.run(&plan, &mut state, false).await;

    let Outcome::Blocked(Blocked::CreationInDoubt { label, latest, .. }) = &outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(label, "1-ai");
    assert_eq!(latest.id, other);
    assert_eq!(outcome.exit_code(), 5);
    assert!(outcome.to_string().contains("--adopt 1-ai=<its id>"));
    assert!(outcome.to_string().contains("--forget 1-ai"));
    assert_eq!(harness.fake.creates(), 0);
    assert_eq!(state.step(0), Some(&creating));
}

#[tokio::test(start_paused = true)]
async fn an_answer_lost_during_the_run_is_recovered_without_a_second_tournament() {
    let mut harness = Harness::new("run-lost-answer");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    harness
        .fake
        .with(|inner| inner.creates.push_back(Create::Lose(lost())));
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(harness.fake.creates(), 1);
    assert_eq!(harness.fake.tournament_count(), 1);
    let output = harness.output();
    assert!(
        output.contains("no clear answer to the creation (cannot reach the referee: timed out)"),
        "{output}"
    );
    assert!(
        output.contains("the answer to its creation had been lost"),
        "{output}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_late_copy_of_the_creation_is_found_after_a_conflict() {
    let mut harness = Harness::new("run-race");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    harness
        .fake
        .with(|inner| inner.creates.push_back(Create::Race));
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(harness.fake.creates(), 1);
    assert_eq!(harness.fake.tournament_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn another_running_tournament_blocks_the_creation_before_it_is_sent() {
    let mut harness = Harness::new("run-other-running");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    let other = harness.fake.insert(random_vs_ai(), 3);
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    let Outcome::Blocked(Blocked::OtherTournament { running, .. }) = &outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(running.id, other);
    assert!(outcome
        .to_string()
        .contains("it plays one tournament at a time"));
    assert_eq!(harness.fake.creates(), 0);
    assert_eq!(state.step(0), Some(&Step::Pending));
}

#[tokio::test(start_paused = true)]
async fn a_conflict_with_another_tournament_is_left_to_a_person() {
    let mut harness = Harness::new("run-conflict");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    // Someone starts another tournament between the marker and the creation.
    harness
        .fake
        .with(|inner| inner.creates.push_back(Create::Conflict(random_vs_ai())));
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    let Outcome::Blocked(Blocked::OtherTournament { running, .. }) = &outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(running.config, random_vs_ai());
    assert_eq!(harness.fake.creates(), 1);
    assert_eq!(harness.fake.tournament_count(), 1);
    assert_eq!(state.step(0), Some(&Step::Pending));
    assert_eq!(harness.saved().step(0), Some(&Step::Pending));
}

#[tokio::test(start_paused = true)]
async fn a_refusal_of_the_referee_ends_the_run_with_nothing_created() {
    let mut harness = Harness::new("run-refused");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    harness.fake.with(|inner| {
        inner
            .creates
            .push_back(Create::Fail(status(422, ErrorCode::InvalidConfig)));
    });
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(
        outcome,
        Outcome::Refused(
            "1-ai: the referee refused the tournament: the referee answered HTTP 422 \
             `invalid_config`: invalid_config"
                .to_owned()
        )
    );
    assert_eq!(outcome.exit_code(), 3);
    assert_eq!(harness.fake.creates(), 1);
    assert_eq!(state.step(0), Some(&Step::Pending));
    assert_eq!(harness.saved().step(0), Some(&Step::Pending));
}

#[tokio::test(start_paused = true)]
async fn a_creation_that_did_not_reach_the_referee_is_sent_again_later() {
    let mut harness = Harness::new("run-not-sent");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    harness.fake.with(|inner| {
        inner.creates.push_back(Create::Fail(unreachable()));
        inner.creates.push_back(Create::Fail(unreachable()));
    });
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(harness.fake.creates(), 3);
    assert_eq!(harness.fake.tournament_count(), 1);
    // A pause of one poll interval after each failure: the check between
    // two creations is an answer of the referee, which ends the outage.
    assert_eq!(
        harness
            .fake
            .call_times(|call| matches!(call, Call::Create(_))),
        [0, 15, 30]
    );
}

#[tokio::test(start_paused = true)]
async fn creations_without_a_clear_answer_give_up_and_stay_to_be_checked() {
    let mut harness = Harness::new("run-creation-gives-up");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    harness.fake.with(|inner| {
        for _ in 0..3 {
            inner.creates.push_back(Create::Fail(bad_gateway()));
        }
    });
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(
        outcome,
        Outcome::GaveUp(GaveUp::Creation {
            label: "1-ai".to_owned(),
            attempts: 3,
            error: bad_gateway(),
        })
    );
    assert_eq!(outcome.exit_code(), 6);
    assert_eq!(harness.fake.tournament_count(), 0);
    assert!(matches!(state.step(0), Some(Step::Creating { .. })));
}

#[tokio::test(start_paused = true)]
async fn a_tournament_the_referee_does_not_know_is_left_to_a_person() {
    let mut harness = Harness::new("run-unknown");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    let mut state = new_state(&plan);
    let lost_id = tournament_id(42);
    state.set(
        0,
        Step::Running {
            tournament_id: lost_id,
            origin: Origin::Created,
            since: at("21:00:00"),
        },
    );

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(
        outcome,
        Outcome::Blocked(Blocked::UnknownTournament {
            label: "1-ai".to_owned(),
            id: lost_id,
        })
    );
    assert!(outcome.to_string().contains("--forget 1-ai"));
    assert_eq!(harness.fake.creates(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_stopped_tournament_halts_the_series_and_is_exported() {
    let mut harness = Harness::new("run-stopped-halts");
    let plan = [
        file("1-ai", short(ai_vs_ai(), 3)),
        file("2-runbook", short(ai_vs_runbook(), 3)),
    ];
    harness
        .fake
        .with(|inner| inner.stop_next = Some((1, "the target did not recover".to_owned())));
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, true).await;

    assert_eq!(
        outcome,
        Outcome::Stopped {
            matchups: vec![StoppedMatchup {
                label: "1-ai".to_owned(),
                reason: Some("the target did not recover".to_owned()),
            }],
            halted: true,
        }
    );
    assert_eq!(outcome.exit_code(), 4);
    assert_eq!(exported_status(&state, 0), Some(TournamentStatus::Stopped));
    assert_eq!(state.step(1), Some(&Step::Pending));
    assert_eq!(harness.fake.creates(), 1);
    assert!(harness
        .output()
        .contains("1-ai: STOPPED by the referee (the target did not recover)"));

    // Run again: the stopped matchup is done, the next one is played.
    let outcome = harness.run(&plan, &mut state, true).await;

    assert_eq!(
        outcome,
        Outcome::Stopped {
            matchups: vec![StoppedMatchup {
                label: "1-ai".to_owned(),
                reason: Some("the target did not recover".to_owned()),
            }],
            halted: false,
        }
    );
    assert_eq!(exported_status(&state, 1), Some(TournamentStatus::Finished));
    assert!(harness.dir.path().join(SERIES_FOLDER).exists());
}

#[tokio::test(start_paused = true)]
async fn keep_going_plays_on_after_a_stop() {
    let mut harness = Harness::new("run-keep-going");
    harness.settings.keep_going = true;
    let plan = [
        file("1-ai", short(ai_vs_ai(), 3)),
        file("2-runbook", short(ai_vs_runbook(), 3)),
    ];
    harness
        .fake
        .with(|inner| inner.stop_next = Some((2, "the target did not recover".to_owned())));
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, true).await;

    assert!(
        matches!(outcome, Outcome::Stopped { halted: false, .. }),
        "{outcome:?}"
    );
    assert_eq!(harness.fake.creates(), 2);
    assert_eq!(exported_status(&state, 1), Some(TournamentStatus::Finished));
}

#[tokio::test(start_paused = true)]
async fn a_series_is_played_one_tournament_at_a_time_and_exported_whole() {
    let mut harness = Harness::new("run-series");
    let plan = [
        file("1-ai", short(ai_vs_ai(), 2)),
        file("2-runbook", short(ai_vs_runbook(), 2)),
        file("3-random", short(random_vs_ai(), 2)),
    ];
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, true).await;

    assert_eq!(outcome, Outcome::Finished);
    let created: Vec<TournamentConfig> = harness
        .fake
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Create(config) => Some(config),
            _ => None,
        })
        .collect();
    assert_eq!(
        created,
        [
            short(ai_vs_ai(), 2),
            short(ai_vs_runbook(), 2),
            short(random_vs_ai(), 2)
        ]
    );
    let series = harness.dir.path().join(SERIES_FOLDER);
    let rounds = fs::read_to_string(series.join("rounds.csv")).unwrap();
    assert_eq!(
        rounds
            .lines()
            .filter(|line| line.starts_with("1-ai,"))
            .count(),
        2
    );
    assert_eq!(
        rounds
            .lines()
            .filter(|line| line.starts_with("3-random,"))
            .count(),
        2
    );
    assert!(harness.output().contains("series: exported to"));
}

#[tokio::test(start_paused = true)]
async fn the_poller_backs_off_while_the_referee_fails_and_says_so_twice() {
    let mut harness = Harness::new("run-backoff");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    let id = harness.fake.insert(short(ai_vs_ai(), 2), 0);
    harness.fake.with(|inner| {
        for _ in 0..4 {
            inner
                .results_failures
                .push_back(status(503, ErrorCode::Internal));
        }
    });
    let mut state = new_state(&plan);
    state.set(
        0,
        Step::Running {
            tournament_id: id,
            origin: Origin::Created,
            since: at("21:00:00"),
        },
    );

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(
        harness
            .fake
            .call_times(|call| matches!(call, Call::Results(_))),
        [0, 15, 45, 105, 225, 240]
    );
    let output = harness.output();
    assert_eq!(
        output
            .matches("no answer from the referee (results)")
            .count(),
        1,
        "{output}"
    );
    assert_eq!(
        output.matches("the referee answers again").count(),
        1,
        "{output}"
    );
    assert!(
        output.contains(
            "the referee answers again, after 3m 45s without an answer (4 failed attempts)"
        ),
        "{output}"
    );
}

#[tokio::test(start_paused = true)]
async fn the_runner_gives_up_after_the_tolerance_and_keeps_the_state() {
    let mut harness = Harness::new("run-give-up");
    harness.settings.give_up_after = Duration::from_secs(600);
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    let id = harness.fake.insert(short(ai_vs_ai(), 2), 0);
    harness.fake.with(|inner| {
        for _ in 0..100 {
            inner.results_failures.push_back(unreachable());
        }
    });
    let mut state = new_state(&plan);
    let running = Step::Running {
        tournament_id: id,
        origin: Origin::Created,
        since: at("21:00:00"),
    };
    state.set(0, running.clone());

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(
        outcome,
        Outcome::GaveUp(GaveUp::Unreachable {
            error: unreachable(),
            down_for: Duration::from_secs(600),
        })
    );
    assert_eq!(
        harness
            .fake
            .call_times(|call| matches!(call, Call::Results(_))),
        [0, 15, 45, 105, 225, 465, 600]
    );
    assert_eq!(state.step(0), Some(&running));
    assert!(harness
        .output()
        .contains("still no answer from the referee since 21:00:00Z"));
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_stops_the_runner_and_not_the_tournament() {
    let mut harness = Harness::new("run-ctrl-c");
    let (sender, cancel) = Cancel::pair();
    harness.cancel = cancel;
    let plan = [file("1-ai", short(ai_vs_ai(), 5))];
    harness
        .fake
        .with(|inner| inner.cancel_on_results = Some((2, sender)));
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    assert_eq!(outcome, Outcome::Interrupted);
    assert_eq!(outcome.exit_code(), 130);
    let id = state.step(0).and_then(Step::tournament_id).unwrap();
    assert!(matches!(state.step(0), Some(Step::Running { .. })));
    assert_eq!(harness.saved().step(0), state.step(0));
    assert_eq!(
        harness.fake.tournament(id).status,
        TournamentStatus::Running
    );
    assert_eq!(
        harness
            .fake
            .call_times(|call| matches!(call, Call::Results(_))),
        [0, 15]
    );
}

#[tokio::test(start_paused = true)]
async fn exports_in_the_way_stop_the_run_before_anything_is_created() {
    let mut harness = Harness::new("run-in-the-way");
    let plan = [file("1-ai", short(ai_vs_ai(), 2))];
    fs::create_dir_all(harness.dir.path().join("1-ai")).unwrap();
    let mut state = new_state(&plan);

    let outcome = harness.run(&plan, &mut state, false).await;

    assert!(matches!(
        outcome,
        Outcome::Blocked(Blocked::ExportsInTheWay { .. })
    ));
    assert!(harness.fake.calls().is_empty());
}

#[test]
fn the_pause_doubles_from_the_poll_interval_up_to_its_cap() {
    let settings = Settings::default();

    let pauses: Vec<u64> = (1..=8).map(|n| settings.backoff(n).as_secs()).collect();

    assert_eq!(pauses, [15, 30, 60, 120, 240, 300, 300, 300]);
    assert_eq!(settings.backoff(0).as_secs(), 15);
    assert_eq!(settings.backoff(u32::MAX).as_secs(), 300);
}

#[test]
fn progress_and_end_lines_read_at_a_glance() {
    let id = tournament_id(1);
    let running = matchup_running(id, ai_vs_ai());
    let over = crate::testing::matchup_over(finished(id, ai_vs_ai()));

    assert_eq!(
        progress_line("1-ai", &running),
        "1-ai: round 3/20 in progress | 2/20 finished, won Red 1 Blue 1 | score Red 170 Blue \
         170 | 51,840 tokens, $0.34"
    );
    assert_eq!(
        end_line("1-ai", &over),
        "1-ai: finished in 2h 00m | 3/20 rounds finished, won Red 1 Blue 1, no winner 1 | score \
         Red 160 Blue 170 | Blue resolved 1/2 | 44,040 tokens, $0.29"
    );
}

#[test]
fn the_end_line_of_a_head_to_head_names_each_model_and_the_winner() {
    let id = tournament_id(1);
    let config = TournamentConfig {
        alternate_roles: true,
        ..ai_vs_ai()
    };
    let over = crate::testing::matchup_over(finished(id, config));
    let line = end_line("h2h", &over);

    let (_, phrase) = line.split_once(" | head to head: ").unwrap();
    assert!(phrase.starts_with("claude-sonnet-5-5 won "), "{phrase}");
    assert!(phrase.contains("; claude-opus-5-5 won "), "{phrase}");
    assert!(phrase.contains(" | winner: "), "{phrase}");
    assert_eq!(
        super::head_to_head_phrase(&crate::testing::matchup_over(finished(id, ai_vs_ai()))),
        ""
    );
}

#[test]
fn every_outcome_has_its_exit_code() {
    let error = ApiError::Config("x".to_owned());
    let outcomes = [
        (Outcome::Finished, 0),
        (Outcome::Checked, 0),
        (Outcome::Refused("no".to_owned()), 3),
        (
            Outcome::Stopped {
                matchups: Vec::new(),
                halted: false,
            },
            4,
        ),
        (
            Outcome::Blocked(Blocked::Locked {
                path: "runs".into(),
            }),
            5,
        ),
        (
            Outcome::GaveUp(GaveUp::Unexpected {
                label: "m".to_owned(),
                error,
            }),
            6,
        ),
        (Outcome::Interrupted, 130),
    ];

    for (outcome, code) in outcomes {
        assert_eq!(outcome.exit_code(), code, "{outcome}");
    }
}
