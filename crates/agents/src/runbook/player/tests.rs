//! The runbook against the fake referee: one test per rule, with the tool
//! outputs in the formats of the referee, and the calls and declarations
//! expected.

use std::time::Duration;

use common::agent_api::{PodsArgs, PromqlArgs, RollbackArgs, ScaleArgs, SetMemoryLimitArgs};
use common::{Attack, FaultKind, Phase, Service, Side, ToolName};

use super::*;
use crate::referee_client::fake::ToolOutput;
use crate::referee_client::fake::{FakeReferee, Request};
use crate::referee_client::Referee;

const HEALTHY: &str = "\
SERVICE   DESIRED  PODS  READY
gateway   1        1     1
tasks     1        1     1
notifier  1        1     1
POD         SERVICE   READY  STATUS   RESTARTS  LAST_EXIT  EXITED  AGE
gateway-1   gateway   1/1    Running  0         -          -       3h
tasks-1     tasks     1/1    Running  0         -          -       3h
notifier-1  notifier  1/1    Running  0         -          -       3h
k6-7d9f8    -         1/1    Running  0         -          -       3h";

const NOTIFIER_AT_ZERO: &str = "\
SERVICE   DESIRED  PODS  READY
gateway   1        1     1
tasks     1        1     1
notifier  0        0     0
POD        SERVICE  READY  STATUS   RESTARTS  LAST_EXIT  EXITED  AGE
gateway-1  gateway  1/1    Running  0         -          -       3h
tasks-1    tasks    1/1    Running  0         -          -       3h
k6-7d9f8   -        1/1    Running  0         -          -       3h";

const TASKS_OOM_KILLED: &str = "\
SERVICE   DESIRED  PODS  READY
gateway   1        1     1
tasks     1        1     0
notifier  1        1     1
POD         SERVICE   READY  STATUS            RESTARTS  LAST_EXIT       EXITED  AGE
gateway-1   gateway   1/1    Running           0         -               -       3h
tasks-1     tasks     0/1    CrashLoopBackOff  4         OOMKilled(137)  40s     3h
notifier-1  notifier  1/1    Running           0         -               -       3h";

const GATEWAY_CRASH_LOOP: &str = "\
SERVICE   DESIRED  PODS  READY
gateway   1        1     0
tasks     1        1     1
notifier  1        1     1
POD          SERVICE   READY  STATUS            RESTARTS  LAST_EXIT  EXITED  AGE
gateway-7c9  gateway   0/1    CrashLoopBackOff  3         Error(1)   12s     2m
tasks-1      tasks     1/1    Running           0         -          -       3h
notifier-1   notifier  1/1    Running           0         -          -       3h";

const TASKS_ERRORS: &str = "\
vector: 3 series
{service=\"gateway\"} 0.04123
{service=\"notifier\"} 0
{service=\"tasks\"} 0.4568";

const NO_ERRORS: &str = "\
vector: 3 series
{service=\"gateway\"} 0
{service=\"notifier\"} 0
{service=\"tasks\"} 0";

fn fault(kind: FaultKind, target: Service) -> Attack {
    Attack {
        kind,
        target,
        intensity: None,
        justification: "Scripted.".to_owned(),
        second: None,
    }
}

fn config() -> RunbookConfig {
    RunbookConfig {
        look_interval: Duration::ZERO,
        resend_pause: Duration::from_millis(1),
        ..RunbookConfig::default()
    }
}

/// Blue's turn in the current round of `fake`, played by the runbook as the
/// Blue agent hands it over: with the status the referee served.
async fn play(fake: &FakeReferee) -> Turn {
    let blue = fake.client(Side::Blue);
    let current = blue.current_round(None, Duration::ZERO).await.unwrap();
    let status = current.status.unwrap();
    play_round(&blue, &config(), &status, current.now)
        .await
        .unwrap()
}

/// The tool calls the referee ruled on, as typed arguments.
fn calls(fake: &FakeReferee) -> Vec<ToolArgs> {
    fake.tool_calls()
        .iter()
        .map(|call| ToolArgs::parse(&call.tool, &call.args).unwrap())
        .collect()
}

fn pods() -> ToolArgs {
    ToolArgs::Pods(PodsArgs { service: None })
}

fn errors() -> ToolArgs {
    ToolArgs::Promql(PromqlArgs {
        query: DEFAULT_ERRORS_QUERY.to_owned(),
    })
}

fn declare(service: Service, kind: FaultKind) -> ToolArgs {
    ToolArgs::Declare(Diagnosis { service, kind })
}

/// Nothing the runbook sends is a model call or breaks a rule.
fn assert_clean(fake: &FakeReferee) {
    fake.assert_no_violations();
    assert!(fake.usages().is_empty());
    assert!(!fake
        .requests()
        .iter()
        .any(|recorded| matches!(recorded.request, Request::Usage { .. })));
}

#[tokio::test]
async fn zero_replicas_scales_the_service_and_declares_scale_to_zero() {
    let fake = FakeReferee::new();
    fake.start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    fake.set_tool_output(ToolName::Pods, NOTIFIER_AT_ZERO);

    let turn = play(&fake).await;

    let scale = ToolArgs::Scale(ScaleArgs {
        service: Service::Notifier,
        replicas: 1,
    });
    assert_eq!(
        calls(&fake),
        [
            pods(),
            scale.clone(),
            declare(Service::Notifier, FaultKind::ScaleToZero)
        ]
    );
    assert_eq!(turn.finding, Some(Finding::ZeroReplicas(Service::Notifier)));
    assert_eq!(turn.action, Some((scale, true)));
    assert_eq!(turn.end, TurnEnd::Solved);
    assert_eq!(turn.calls, 3);
    assert_eq!(fake.phase(), Some(Phase::Recovering));
    let text = fake.text(Side::Blue);
    assert!(
        text.contains("Finding: notifier asks for zero replicas."),
        "{text}"
    );
    assert!(
        text.contains("Action: scale notifier to 1 replicas."),
        "{text}"
    );
    assert!(text.ends_with("Graded correct."), "{text}");
    assert_clean(&fake);
}

#[tokio::test]
async fn an_oom_kill_raises_the_memory_limit_and_declares_memory_stress() {
    let fake = FakeReferee::new();
    fake.start_round_with_fault(fault(FaultKind::MemoryStress, Service::Tasks));
    // The first reading is too early; the kill shows on the second one.
    fake.push_tool_output(ToolName::Pods, HEALTHY);
    fake.set_tool_output(ToolName::Pods, TASKS_OOM_KILLED);

    let turn = play(&fake).await;

    assert_eq!(
        calls(&fake),
        [
            pods(),
            pods(),
            ToolArgs::SetMemoryLimit(SetMemoryLimitArgs {
                service: Service::Tasks,
                limit_mib: 256
            }),
            declare(Service::Tasks, FaultKind::MemoryStress)
        ]
    );
    assert_eq!(turn.finding, Some(Finding::OomKilled(Service::Tasks)));
    assert_eq!(turn.end, TurnEnd::Solved);
    assert_clean(&fake);
}

#[tokio::test]
async fn a_crash_loop_rolls_back_and_tries_the_next_kind_after_a_partial_grade() {
    let fake = FakeReferee::new();
    fake.start_round_with_fault(fault(FaultKind::CpuStress, Service::Gateway));
    fake.set_tool_output(ToolName::Pods, GATEWAY_CRASH_LOOP);

    let turn = play(&fake).await;

    assert_eq!(
        calls(&fake),
        [
            pods(),
            ToolArgs::Rollback(RollbackArgs {
                service: Service::Gateway
            }),
            declare(Service::Gateway, FaultKind::BadConfig),
            declare(Service::Gateway, FaultKind::CpuStress),
        ]
    );
    assert_eq!(
        turn.declarations
            .iter()
            .map(|graded| graded.outcome)
            .collect::<Vec<_>>(),
        [DiagnosisOutcome::Partial, DiagnosisOutcome::Correct]
    );
    assert_eq!(turn.end, TurnEnd::Solved);
    assert_clean(&fake);
}

#[tokio::test]
async fn without_a_pod_signal_the_service_with_the_most_errors_is_declared() {
    let fake = FakeReferee::new();
    fake.start_round_with_fault(fault(FaultKind::BadConfig, Service::Tasks));
    fake.set_tool_output(ToolName::Pods, HEALTHY);
    fake.set_tool_output(ToolName::Promql, TASKS_ERRORS);

    let turn = play(&fake).await;

    assert_eq!(
        calls(&fake),
        [
            pods(),
            pods(),
            pods(),
            errors(),
            declare(Service::Tasks, FaultKind::BadConfig)
        ]
    );
    assert_eq!(turn.finding, Some(Finding::MostErrors(Service::Tasks)));
    assert_eq!(turn.action, None);
    assert_eq!(turn.end, TurnEnd::Solved);
    assert_clean(&fake);
}

#[tokio::test]
async fn a_wrong_grade_stops_the_declarations() {
    let fake = FakeReferee::new();
    // The errors of a fault of the notifier show on its callers.
    fake.start_round_with_fault(fault(FaultKind::HttpError, Service::Notifier));
    fake.set_tool_output(ToolName::Pods, HEALTHY);
    fake.set_tool_output(ToolName::Promql, TASKS_ERRORS);

    let turn = play(&fake).await;

    assert_eq!(
        calls(&fake).last(),
        Some(&declare(Service::Tasks, FaultKind::BadConfig))
    );
    let graded: Vec<_> = turn
        .declarations
        .iter()
        .map(|graded| (graded.diagnosis, graded.outcome))
        .collect();
    assert_eq!(
        graded,
        [(
            Diagnosis {
                service: Service::Tasks,
                kind: FaultKind::BadConfig
            },
            DiagnosisOutcome::Wrong
        )]
    );
    assert_eq!(turn.end, TurnEnd::Unsolved);
    assert_eq!(fake.phase(), Some(Phase::InProgress));
    assert_clean(&fake);
}

#[tokio::test]
async fn without_errors_the_gateway_is_declared_for_a_latency_fault() {
    let fake = FakeReferee::new();
    fake.start_round_with_fault(fault(FaultKind::NetworkLatency, Service::Gateway));
    fake.set_tool_output(ToolName::Pods, HEALTHY);
    fake.set_tool_output(ToolName::Promql, NO_ERRORS);

    let turn = play(&fake).await;

    assert_eq!(
        calls(&fake).last(),
        Some(&declare(Service::Gateway, FaultKind::NetworkLatency))
    );
    assert_eq!(turn.finding, Some(Finding::Quiet));
    assert_eq!(turn.end, TurnEnd::Solved);
    assert_clean(&fake);
}

#[tokio::test]
async fn a_failed_query_counts_as_no_errors() {
    let fake = FakeReferee::new();
    fake.start_round_with_fault(fault(FaultKind::CpuStress, Service::Gateway));
    fake.set_tool_output(ToolName::Pods, HEALTHY);
    fake.set_tool_output(
        ToolName::Promql,
        ToolOutput::failed("Prometheus could not be reached"),
    );

    let turn = play(&fake).await;

    assert_eq!(turn.finding, Some(Finding::Quiet));
    // network_latency and http_error are partial, cpu_stress correct.
    assert_eq!(turn.declarations.len(), 3);
    assert_eq!(turn.end, TurnEnd::Solved);
    assert_clean(&fake);
}

#[tokio::test]
async fn the_pods_are_read_once_when_the_deadline_is_near() {
    let fake = FakeReferee::new();
    fake.start_round_with_fault(fault(FaultKind::BadConfig, Service::Tasks));
    let opened = fake.round().unwrap().opened_at;
    fake.set_phase_deadline(Some(opened + Duration::from_secs(30)));
    fake.set_tool_output(ToolName::Pods, HEALTHY);
    fake.set_tool_output(ToolName::Promql, TASKS_ERRORS);

    let turn = play(&fake).await;

    assert_eq!(calls(&fake)[..2], [pods(), errors()]);
    assert_eq!(turn.end, TurnEnd::Solved);
    assert_clean(&fake);
}

#[tokio::test]
async fn a_player_that_takes_over_does_not_repeat_the_action() {
    let fake = FakeReferee::new();
    let round = fake.start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    fake.set_tool_output(ToolName::Pods, NOTIFIER_AT_ZERO);
    // The player before scaled, then stopped.
    let scale = ToolArgs::Scale(ScaleArgs {
        service: Service::Notifier,
        replicas: 1,
    });
    fake.client(Side::Blue)
        .call_tool(round, new_idempotency_key(), &(&scale).into())
        .await
        .unwrap();

    let turn = play(&fake).await;

    assert_eq!(turn.action, None);
    assert_eq!(
        calls(&fake),
        [
            scale,
            pods(),
            declare(Service::Notifier, FaultKind::ScaleToZero)
        ]
    );
    assert_clean(&fake);
}

#[tokio::test]
async fn a_round_that_ended_meanwhile_ends_the_turn_without_more_calls() {
    let fake = FakeReferee::new();
    fake.start_round_with_fault(fault(FaultKind::ScaleToZero, Service::Notifier));
    let blue = fake.client(Side::Blue);
    let current = blue.current_round(None, Duration::ZERO).await.unwrap();
    // The operator stops the tournament between the status and the turn.
    fake.finish_round();

    let turn = play_round(&blue, &config(), &current.status.unwrap(), current.now)
        .await
        .unwrap();

    assert_eq!(turn.end, TurnEnd::OutOfTurn);
    assert_eq!(turn.finding, None);
    assert!(fake.tool_calls().is_empty());
    fake.assert_no_violations();
}

#[test]
fn actions_read_as_sentences() {
    assert_eq!(
        describe(&ToolArgs::SetMemoryLimit(SetMemoryLimitArgs {
            service: Service::Tasks,
            limit_mib: 256
        })),
        "set the memory limit of tasks to 256 MiB"
    );
    assert_eq!(
        describe(&ToolArgs::Rollback(RollbackArgs {
            service: Service::Gateway
        })),
        "roll back gateway"
    );
}
