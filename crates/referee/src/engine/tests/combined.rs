//! Combined attacks through the engine: both faults applied together, each
//! lifted by its own correct diagnosis in either order, a fault never
//! found, a pair the rules refuse, a second fault the cluster refuses, and
//! a restart of the referee with one fault lifted, on fakes and the paused
//! clock.

use common::agent_api::AttackRefusalReason;
use common::{Attack, DiagnosisOutcome, Fault, FaultKind, Phase, Round, Service, Side};

use super::{diagnosis, key, latency, secs, Game};
use crate::cluster::{ClusterError, Operation};
use crate::engine::store::GameStore;
use crate::faults::chaos;

/// `network_latency` on `notifier` combined with `http_error` on `tasks`.
fn latency_and_errors() -> Attack {
    Attack {
        second: Some(Fault {
            kind: FaultKind::HttpError,
            target: Service::Tasks,
            intensity: None,
        }),
        ..latency(Service::Notifier)
    }
}

impl Game {
    /// Plays Red's turn with [`latency_and_errors`] and waits for Blue's.
    async fn blue_to_play_combined(&self) -> Round {
        let round = self.red_to_play(1).await;
        let answer = self
            .engine
            .attack(round.id, key(1), latency_and_errors())
            .await
            .unwrap();
        assert!(answer.is_accepted(), "{answer:?}");
        self.wait_for(Phase::InProgress).await
    }

    /// The names of the Chaos Mesh objects in the cluster, sorted.
    fn object_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .cluster
            .objects()
            .into_iter()
            .map(|object| object.name)
            .collect();
        names.sort();
        names
    }
}

#[tokio::test(start_paused = true)]
async fn both_faults_are_applied_and_each_correct_diagnosis_lifts_its_own_in_either_order() {
    let latency_first = [
        (Service::Notifier, FaultKind::NetworkLatency),
        (Service::Tasks, FaultKind::HttpError),
    ];
    let errors_first = [latency_first[1], latency_first[0]];

    for order in [latency_first, errors_first] {
        let game = Game::new().await;
        let round = game.blue_to_play_combined().await;

        // Both faults are in place, each object under its own name.
        assert_eq!(
            game.object_names(),
            [
                chaos::object_name(round.id),
                chaos::second_object_name(round.id)
            ]
        );
        assert_eq!(game.store.attack_of(round.id), Some(latency_and_errors()));

        let [(service, kind), (other_service, other_kind)] = order;
        let first = game
            .engine
            .diagnosis(round.id, key(2), diagnosis(service, kind))
            .await
            .unwrap();
        let graded = first.diagnosis().unwrap();
        assert_eq!(graded.outcome, DiagnosisOutcome::Correct, "{order:?}");
        assert_eq!(
            first.result.unwrap().output,
            "correct: 2 attempt(s) left; another fault is still active"
        );
        // One fault lifted, the other still active: Blue plays on.
        assert_eq!(game.cluster.objects().len(), 1, "{order:?}");
        assert_eq!(
            game.engine.snapshot().round.unwrap().phase,
            Phase::InProgress
        );
        // Naming the lifted fault again names nothing.
        let again = game
            .engine
            .diagnosis(round.id, key(3), diagnosis(service, kind))
            .await
            .unwrap();
        assert_ne!(
            again.diagnosis().unwrap().outcome,
            DiagnosisOutcome::Correct
        );

        let last = game
            .engine
            .diagnosis(round.id, key(4), diagnosis(other_service, other_kind))
            .await
            .unwrap();
        assert_eq!(last.diagnosis().unwrap().outcome, DiagnosisOutcome::Correct);
        assert_eq!(last.result.unwrap().output, "correct: 0 attempt(s) left");
        assert!(game.cluster.objects().is_empty());

        let finished = game.wait_for(Phase::Finished).await;
        assert_eq!(finished.winner, Some(Side::Blue));
        assert!(game
            .store
            .injections()
            .iter()
            .all(|(_, removed)| removed.is_some()));
    }
}

#[tokio::test(start_paused = true)]
async fn a_fault_never_found_keeps_the_round_in_progress_until_red_wins_and_both_are_removed() {
    let game = Game::new().await;
    let round = game.blue_to_play_combined().await;

    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::HttpError),
        )
        .await
        .unwrap();
    assert_eq!(game.cluster.objects().len(), 1);

    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Red));
    game.wait_for_end().await;
    assert!(game.cluster.objects().is_empty());
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
}

#[tokio::test(start_paused = true)]
async fn a_round_with_one_fault_lifted_survives_a_restart_of_the_referee() {
    let game = Game::new().await;
    let round = game.blue_to_play_combined().await;
    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();

    let game = game.restart().await;

    // The second fault is still there and still the one to find.
    let shown = game.engine.snapshot();
    assert_eq!(
        shown.round.as_ref().map(|round| round.phase),
        Some(Phase::InProgress)
    );
    assert_eq!(shown.blue.diagnoses.used, 1);
    assert_eq!(game.object_names(), [chaos::second_object_name(round.id)]);
    let pending: Vec<bool> = game
        .store
        .injections()
        .iter()
        .filter(|(_, removed)| removed.is_none())
        .map(|(injection, _)| injection.is_second())
        .collect();
    assert_eq!(pending, [true]);

    let named_again = game
        .engine
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    assert_eq!(
        named_again.diagnosis().unwrap().outcome,
        DiagnosisOutcome::Wrong
    );
    let last = game
        .engine
        .diagnosis(
            round.id,
            key(4),
            diagnosis(Service::Tasks, FaultKind::HttpError),
        )
        .await
        .unwrap();
    assert_eq!(last.diagnosis().unwrap().outcome, DiagnosisOutcome::Correct);
    assert!(game.cluster.objects().is_empty());
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Blue));
}

#[tokio::test(start_paused = true)]
async fn a_restart_with_both_faults_pending_removes_both_at_startup() {
    let game = Game::new().await;
    game.blue_to_play_combined().await;
    let tournament = game.store.tournaments()[0].id;
    game.engine.shutdown().await;
    game.store
        .end_tournament(tournament, game.now(), Some("by hand"))
        .await
        .unwrap();
    assert_eq!(game.cluster.objects().len(), 2);

    let game = game.restart().await;
    tokio::time::sleep(secs(1)).await;

    assert!(game.cluster.objects().is_empty());
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
}

#[tokio::test(start_paused = true)]
async fn a_pair_the_rules_refuse_applies_nothing() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;
    let stopped_twice = Attack {
        second: Some(Fault {
            kind: FaultKind::PodKill,
            target: Service::Tasks,
            intensity: None,
        }),
        kind: FaultKind::ScaleToZero,
        target: Service::Tasks,
        intensity: None,
        justification: "Nothing left to serve.".to_owned(),
    };

    let answer = game
        .engine
        .attack(round.id, key(1), stopped_twice)
        .await
        .unwrap();

    let common::agent_api::AttackVerdict::Refused { reason, message } = answer.verdict else {
        panic!("{answer:?}");
    };
    assert_eq!(reason, AttackRefusalReason::PairNotAllowed);
    assert!(message.contains("two services"), "{message}");
    assert!(game.cluster.objects().is_empty());
    assert_eq!(game.store.attack_of(round.id), None);
    assert!(game.store.injections().is_empty());
    assert_eq!(game.engine.snapshot().round.unwrap().phase, Phase::Attack);
}

#[tokio::test(start_paused = true)]
async fn a_second_fault_the_cluster_refuses_takes_the_first_one_away() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;
    let replicas = game.cluster.deployment(Service::Notifier).unwrap().replicas;
    let stopped_and_errors = Attack {
        second: Some(Fault {
            kind: FaultKind::HttpError,
            target: Service::Tasks,
            intensity: None,
        }),
        kind: FaultKind::ScaleToZero,
        target: Service::Notifier,
        intensity: None,
        justification: "Stop the notifier, break tasks.".to_owned(),
    };
    game.cluster.fail_next(
        Operation::CreateObject,
        ClusterError::Unreachable("connection reset".to_owned()),
    );

    let failed = game
        .engine
        .attack(round.id, key(1), stopped_and_errors.clone())
        .await;

    assert!(failed.is_err(), "{failed:?}");
    // The first fault was applied, then taken away with the second.
    assert_eq!(
        game.cluster.deployment(Service::Notifier).unwrap().replicas,
        replicas
    );
    assert!(game.cluster.objects().is_empty());
    assert_eq!(game.store.injections().len(), 2);
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
    assert_eq!(game.store.attack_of(round.id), None);
    assert_eq!(game.engine.snapshot().round.unwrap().phase, Phase::Attack);

    // Sent again, it is applied whole.
    let retried = game
        .engine
        .attack(round.id, key(1), stopped_and_errors)
        .await
        .unwrap();
    assert!(retried.is_accepted());
    assert_eq!(
        game.cluster
            .deployment(Service::Notifier)
            .unwrap()
            .replicas
            .desired,
        0
    );
    assert_eq!(game.cluster.objects().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_briefing_shows_the_pair_rules_and_bars_both_kinds_of_a_combined_round() {
    let game = Game::new().await;
    game.create(super::config(2)).await;
    let round = game.wait_for(Phase::Attack).await;
    let briefing = game.engine.briefing(round.id).await.unwrap();
    assert_eq!(
        briefing.pair_rules,
        crate::faults::pair_rules(&common::read_api::Rules::default())
    );
    assert!(briefing.catalogue.iter().all(|entry| entry.combinable));

    game.engine
        .attack(round.id, key(1), latency_and_errors())
        .await
        .unwrap();
    game.wait_for(Phase::InProgress).await;
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.number, 1);

    let next = game.wait_for(Phase::Attack).await;
    assert_eq!(next.number, 2);
    let briefing = game.engine.briefing(next.id).await.unwrap();
    for entry in &briefing.catalogue {
        let barred = matches!(entry.kind, FaultKind::NetworkLatency | FaultKind::HttpError);
        assert_eq!(entry.available, !barred, "{}", entry.kind);
        assert_eq!(entry.combinable, !barred, "{}", entry.kind);
    }
}
