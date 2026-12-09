//! The sync of `arena` on the fake application, on Tokio's paused clock.

use std::sync::Arc;
use std::time::Duration;

use common::RoundId;
use serde_json::json;
use sqlx::types::Uuid;
use tokio::time::Instant;

use super::{
    sync_operation, Application, ArgoCdSync, FakeApplications, FakeController, OperationPhase,
    OperationState, POLL_INTERVAL, SYNC_TIMEOUT,
};
use crate::cluster::ClusterError;
use crate::engine::ArenaSync;

fn round() -> RoundId {
    RoundId(Uuid::from_u128(42))
}

fn sync_on(fake: &Arc<FakeApplications>) -> ArgoCdSync {
    ArgoCdSync::new(Arc::clone(fake) as _)
}

fn running(round: Option<&str>) -> Application {
    Application {
        operation_requested: true,
        last_operation: Some(OperationState {
            phase: OperationPhase::Running,
            message: String::new(),
            round: round.map(str::to_owned),
        }),
        sync_status: Some("OutOfSync".to_owned()),
        health: Some("Healthy".to_owned()),
    }
}

#[test]
fn the_operation_is_a_sync_without_prune_marked_with_the_round() {
    assert_eq!(
        sync_operation(round()),
        json!({
            "operation": {
                "initiatedBy": { "username": "chaos-arena-referee" },
                "info": [{ "name": "chaos-arena-round", "value": "00000000-0000-0000-0000-00000000002a" }],
                "sync": { "prune": false, "syncStrategy": { "hook": {} } }
            }
        })
    );
}

#[test]
fn an_application_is_read_from_its_status_and_operation() {
    let object = json!({
        "operation": { "sync": {} },
        "status": {
            "sync": { "status": "OutOfSync" },
            "health": { "status": "Progressing" },
            "operationState": {
                "phase": "Failed",
                "message": "one or more objects failed to apply",
                "operation": { "info": [
                    { "name": "other", "value": "x" },
                    { "name": "chaos-arena-round", "value": round().to_string() }
                ] }
            }
        }
    });

    let application = Application::from_json(&object);

    assert_eq!(
        application,
        Application {
            operation_requested: true,
            last_operation: Some(OperationState {
                phase: OperationPhase::Failed,
                message: "one or more objects failed to apply".to_owned(),
                round: Some(round().to_string()),
            }),
            sync_status: Some("OutOfSync".to_owned()),
            health: Some("Progressing".to_owned()),
        }
    );
    assert!(application.is_busy());
    assert!(!application.is_synced_and_healthy());
    assert!(application.ended_operation_of(round()).is_some());
    assert!(application
        .ended_operation_of(RoundId(Uuid::from_u128(1)))
        .is_none());
}

#[test]
fn an_application_without_status_is_neither_busy_nor_healthy() {
    let application = Application::from_json(&json!({}));

    assert_eq!(application, Application::default());
    assert!(!application.is_busy());
    assert!(!application.is_synced_and_healthy());
}

#[test]
fn phases_are_read_as_argo_cd_writes_them() {
    for (text, phase, done) in [
        ("Running", OperationPhase::Running, false),
        ("Terminating", OperationPhase::Terminating, false),
        ("Succeeded", OperationPhase::Succeeded, true),
        ("Failed", OperationPhase::Failed, true),
        ("Error", OperationPhase::Error, true),
        ("Paused", OperationPhase::Other("Paused".to_owned()), false),
    ] {
        assert_eq!(OperationPhase::parse(text), phase);
        assert_eq!(phase.is_final(), done, "{text}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_sync_is_asked_for_and_waited_for_until_synced_and_healthy() {
    let fake = Arc::new(FakeApplications::healthy());
    let started = Instant::now();

    sync_on(&fake).sync_after(round()).await.unwrap();

    assert_eq!(fake.requests(), [round()]);
    // Free; running twice, then ended; progressing, then healthy. Each wait
    // starts with a read, so only three polls are slept through.
    assert_eq!(fake.reads(), 6);
    assert_eq!(started.elapsed(), POLL_INTERVAL * 3);
}

#[tokio::test(start_paused = true)]
async fn a_running_operation_is_waited_for_before_the_sync_is_asked_for() {
    let fake = Arc::new(FakeApplications::healthy());
    let mut ended = running(None);
    ended.operation_requested = false;
    if let Some(operation) = &mut ended.last_operation {
        operation.phase = OperationPhase::Succeeded;
    }
    fake.answer_next_reads(vec![Ok(running(None)), Ok(running(None)), Ok(ended)]);

    sync_on(&fake).sync_after(round()).await.unwrap();

    assert_eq!(fake.requests(), [round()]);
}

#[tokio::test(start_paused = true)]
async fn the_end_of_an_earlier_operation_is_not_taken_for_the_end_of_this_one() {
    let fake = Arc::new(FakeApplications::healthy());
    let mut earlier = running(Some("00000000-0000-0000-0000-000000000001"));
    earlier.operation_requested = false;
    if let Some(operation) = &mut earlier.last_operation {
        operation.phase = OperationPhase::Failed;
    }
    // Free before the request, then the earlier failed operation is still
    // what the status says once: it is not this round's.
    fake.answer_next_reads(vec![Ok(earlier.clone())]);
    let sync = sync_on(&fake);

    sync.sync_after(round()).await.unwrap();

    assert_eq!(fake.requests(), [round()]);
}

#[tokio::test(start_paused = true)]
async fn a_failed_operation_fails_the_sync_with_the_message_of_argo_cd() {
    let fake = Arc::new(FakeApplications::healthy());
    fake.set_controller(FakeController {
        outcome: OperationPhase::Failed,
        message: "one or more objects failed to apply".to_owned(),
        ..FakeController::default()
    });

    let error = sync_on(&fake).sync_after(round()).await.unwrap_err();

    assert_eq!(
        error.to_string(),
        "the Argo CD sync of `argocd/arena` ended Failed: one or more objects failed to apply"
    );
}

#[tokio::test(start_paused = true)]
async fn an_application_that_never_gets_healthy_times_out_with_where_it_stands() {
    let fake = Arc::new(FakeApplications::healthy());
    fake.set_controller(FakeController {
        progressing_reads: usize::MAX,
        ..FakeController::default()
    });
    let started = Instant::now();

    let error = sync_on(&fake).sync_after(round()).await.unwrap_err();

    assert!(started.elapsed() <= SYNC_TIMEOUT);
    assert_eq!(
        error.to_string(),
        "the Argo CD application `argocd/arena` was not Synced and Healthy after the sync \
         within 120 s (sync: Synced, health: Progressing, last operation: Succeeded)"
    );
}

#[tokio::test(start_paused = true)]
async fn a_refusal_of_the_api_server_fails_at_once() {
    let fake = Arc::new(FakeApplications::healthy());
    fake.answer_next_reads(vec![Err(ClusterError::Forbidden(
        "applications.argoproj.io \"arena\" is forbidden".to_owned(),
    ))]);
    let started = Instant::now();

    let error = sync_on(&fake).sync_after(round()).await.unwrap_err();

    assert_eq!(started.elapsed(), Duration::ZERO);
    assert_eq!(
        error.to_string(),
        "the Argo CD application `argocd/arena` could not be read: forbidden by the API \
         server: applications.argoproj.io \"arena\" is forbidden"
    );
    assert!(fake.requests().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_write_refused_for_good_fails_at_once() {
    let fake = Arc::new(FakeApplications::healthy());
    fake.fail_next_request(ClusterError::Forbidden("no patch".to_owned()));

    let error = sync_on(&fake).sync_after(round()).await.unwrap_err();

    assert_eq!(
        error.to_string(),
        "the sync of the Argo CD application `argocd/arena` could not be asked for: \
         forbidden by the API server: no patch"
    );
}

#[tokio::test(start_paused = true)]
async fn an_api_server_that_does_not_answer_is_tried_again() {
    let fake = Arc::new(FakeApplications::healthy());
    let down = || ClusterError::Unreachable("connection refused".to_owned());
    fake.answer_next_reads(vec![Err(down()), Err(down())]);
    fake.fail_next_request(down());

    sync_on(&fake).sync_after(round()).await.unwrap();

    assert_eq!(fake.requests(), [round()]);
}

#[tokio::test(start_paused = true)]
async fn an_api_server_down_for_the_whole_timeout_fails_the_sync() {
    let fake = Arc::new(FakeApplications::healthy());
    let down = || Err(ClusterError::Unreachable("connection refused".to_owned()));
    fake.answer_next_reads((0..100).map(|_| down()).collect());

    let error = sync_on(&fake)
        .with_timeout(Duration::from_secs(10))
        .sync_after(round())
        .await
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "the Argo CD application `argocd/arena` was not free of a running operation within \
         10 s (cannot reach the API server: connection refused)"
    );
}
