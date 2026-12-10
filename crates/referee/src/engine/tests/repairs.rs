//! A tournament whose referee leaves the faults in place
//! (`rules.referee_repairs` is `false`): a correct diagnosis lifts nothing,
//! Blue repairs in `recovering`, and the cleanup of the round removes the
//! faults.

use common::agent_api::ToolRequest;
use common::read_api::{Rules, RulesPreset, TournamentConfig};
use common::{DiagnosisOutcome, FaultKind, Phase, Round, Service, Side, REPAIR_REQUIRED};
use serde_json::json;

use super::{config, diagnosis, key, latency, Game};
use crate::engine::RequestError;

fn max_rules(rounds: u32) -> TournamentConfig {
    TournamentConfig {
        rules: Rules::of(RulesPreset::Max),
        ..config(rounds)
    }
}

impl Game {
    /// Opens a tournament with the `max` rules, plays Red's turn with a
    /// latency fault on `notifier`, and waits for Blue's.
    async fn blue_to_repair(&self) -> Round {
        self.create(max_rules(1)).await;
        let round = self.wait_for(Phase::Attack).await;
        let answer = self
            .engine
            .attack(round.id, key(1), latency(Service::Notifier))
            .await
            .unwrap();
        assert!(answer.is_accepted(), "{answer:?}");
        self.wait_for(Phase::InProgress).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_correct_diagnosis_leaves_the_fault_and_blue_repairs_until_the_slos_are_green() {
    let game = Game::new().await;
    let round = game.blue_to_repair().await;
    assert_eq!(game.cluster.objects().len(), 1);

    let graded = game
        .engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    assert_eq!(
        graded.diagnosis().unwrap().outcome,
        DiagnosisOutcome::Correct
    );
    let output = graded.result.unwrap().output;
    assert!(output.ends_with(REPAIR_REQUIRED), "{output}");

    // Every fault is named: the round recovers, but the fault stays, and so
    // does its injection in the record.
    let recovering = game.wait_for(Phase::Recovering).await;
    assert_eq!(recovering.id, round.id);
    assert_eq!(game.cluster.objects().len(), 1);
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_none()));

    // Blue may still act and observe, but not declare again.
    let restart = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(3),
            ToolRequest::new(
                "restart",
                json!({"service": "notifier"}).as_object().cloned().unwrap(),
            ),
        )
        .await
        .unwrap();
    assert!(restart.call.verdict.is_allowed(), "{restart:?}");
    let again = game
        .engine
        .diagnosis(
            round.id,
            key(4),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await;
    assert!(
        matches!(again, Err(RequestError::WrongPhase(_))),
        "{again:?}"
    );

    // The SLOs are green: Blue wins, and the cleanup removes the fault.
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Blue));
    game.wait_for_end().await;
    assert!(game.cluster.objects().is_empty());
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
}

#[tokio::test(start_paused = true)]
async fn a_fault_named_but_not_repaired_before_the_deadline_gives_the_round_to_red() {
    let game = Game::new().await;
    let round = game.blue_to_repair().await;
    game.slo.set_red();

    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    game.wait_for(Phase::Recovering).await;

    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Red));
    game.slo.set_green();
    game.wait_for_end().await;
    assert!(game.cluster.objects().is_empty());
}

#[tokio::test(start_paused = true)]
async fn under_the_standard_rules_blue_cannot_act_in_recovering() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    game.slo.set_red();
    game.wait_for(Phase::Recovering).await;
    assert!(game.cluster.objects().is_empty());

    let restart = game
        .engine
        .tool(
            Side::Blue,
            round.id,
            key(3),
            ToolRequest::new(
                "restart",
                json!({"service": "notifier"}).as_object().cloned().unwrap(),
            ),
        )
        .await;
    assert!(
        matches!(restart, Err(RequestError::WrongPhase(_))),
        "{restart:?}"
    );
}
