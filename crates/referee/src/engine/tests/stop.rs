//! The operator's stop, through the engine: in each phase of a round,
//! between two rounds, during a cleanup, after the last round, twice, and
//! across a restart of the referee, on fakes and the paused clock.

use std::sync::Arc;
use std::time::Duration;

use common::read_api::{Tournament, TournamentStatus};
use common::{EventPayload, FaultKind, Phase, Round, RoundId, Service, Side, TournamentId};

use super::{config, diagnosis, key, latency, secs, Game};
use crate::cluster::{ClusterError, Operation};
use crate::engine::{CreateError, RequestError, StopError};
use crate::round::Outcome;
use crate::scoring::{score_round, ScoringRules};

const REASON: &str = Tournament::OPERATOR_STOP_REASON;

impl Game {
    /// The tournament created last.
    fn tournament_id(&self) -> TournamentId {
        self.store.tournaments().last().unwrap().id
    }

    /// The tournament as recorded.
    fn recorded(&self, id: TournamentId) -> Tournament {
        self.store
            .tournaments()
            .into_iter()
            .find(|tournament| tournament.id == id)
            .unwrap()
    }

    /// The round as recorded.
    fn stored(&self, id: RoundId) -> Round {
        self.store
            .rounds()
            .into_iter()
            .find(|stored| stored.round.id == id)
            .unwrap()
            .round
    }

    /// Stops the tournament created last.
    async fn stop(&self) -> Result<Tournament, StopError> {
        self.engine.stop_tournament(self.tournament_id()).await
    }
}

/// What a stop answers and records: the tournament `stopped` by the
/// operator at `at`.
fn assert_stopped(tournament: &Tournament, at: common::Timestamp) {
    assert_eq!(tournament.status, TournamentStatus::Stopped);
    assert_eq!(tournament.stop_reason.as_deref(), Some(REASON));
    assert_eq!(tournament.ended_at, Some(at));
}

/// Checks what follows the stop of `round` at `at` in any phase: the round
/// finished at the stop without a winner and marked stopped, its end
/// published as any end, the tournament recorded stopped, the agents told
/// the round is over, and no other round, ever.
async fn assert_round_stopped(
    game: &Game,
    round: &Round,
    answer: &Tournament,
    at: common::Timestamp,
) {
    assert_stopped(answer, at);
    assert_eq!(game.recorded(answer.id), *answer);

    let stored = game.stored(round.id);
    assert_eq!(stored.phase, Phase::Finished);
    assert_eq!(stored.winner, None);
    assert_eq!(stored.finished_at, Some(at));
    assert!(game.store.is_stopped(round.id));

    // The end is published like any end, in the same order.
    let names = game.names();
    assert_eq!(
        names[names.len() - 3..],
        ["round.phase", "score.updated", "round.finished"]
    );
    assert_eq!(game.phases().last(), Some(&Phase::Finished));
    let finished = game
        .moments()
        .into_iter()
        .rev()
        .find_map(|payload| match payload {
            EventPayload::RoundFinished(finished) => Some(finished),
            _ => None,
        });
    assert_eq!(finished.as_ref(), Some(&stored));

    // The agents see the round over, and every request gets `round_finished`.
    for side in Side::ALL {
        let current = game.engine.current_round(side, None, Duration::ZERO).await;
        let shown = current.status.unwrap();
        assert_eq!(shown.round.id, round.id);
        assert_eq!(shown.round.phase, Phase::Finished);
        assert_eq!(shown.phase_deadline, None);
    }
    let attack = game
        .engine
        .attack(round.id, key(90), latency(Service::Tasks))
        .await;
    assert!(
        matches!(attack, Err(RequestError::RoundFinished(_))),
        "{attack:?}"
    );
    let declared = game
        .engine
        .diagnosis(
            round.id,
            key(91),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await;
    assert!(
        matches!(declared, Err(RequestError::RoundFinished(_))),
        "{declared:?}"
    );

    // Long after: the fault is gone and no other round was opened.
    tokio::time::sleep(secs(3_600)).await;
    assert!(game.cluster.objects().is_empty());
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
    assert_eq!(game.store.rounds().len(), 1);
    assert_eq!(game.engine.snapshot().round.unwrap().id, round.id);
    // The referee is free for the next tournament.
    game.create(config(1)).await;
}

// --- In each phase of a round ------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_stop_before_the_calm_ends_the_round_in_open() {
    let game = Game::new().await;
    game.slo.set_red();
    game.create(config(3)).await;
    let round = game.wait_for(Phase::Open).await;
    tokio::time::sleep(secs(20)).await;
    let at = game.now();

    let answer = game.stop().await.unwrap();

    assert_round_stopped(&game, &round, &answer, at).await;
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_red_attacks_ends_the_round_without_a_forfeit() {
    let game = Game::new().await;
    let round = game.red_to_play(3).await;
    let at = game.now();

    let answer = game.stop().await.unwrap();

    assert_eq!(game.store.attack_of(round.id), None);
    assert_round_stopped(&game, &round, &answer, at).await;
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_blue_investigates_removes_the_fault() {
    let game = Game::new().await;
    let round = game.blue_to_play(3).await;
    tokio::time::sleep(secs(30)).await;
    assert_eq!(game.cluster.objects().len(), 1);
    let at = game.now();

    let answer = game.stop().await.unwrap();

    // The cleanup runs at once, as after any end, sync included.
    tokio::time::sleep(secs(1)).await;
    assert!(game.cluster.objects().is_empty());
    assert_eq!(*game.sync.rounds.lock().unwrap(), [round.id]);
    // The answer sheet is kept, and revealed like any finished round's.
    assert_eq!(
        game.store.attack_of(round.id),
        Some(latency(Service::Notifier))
    );
    assert_round_stopped(&game, &round, &answer, at).await;
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_slos_recover_takes_the_win_from_nobody() {
    let game = Game::new().await;
    let round = game.blue_to_play(3).await;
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
    tokio::time::sleep(secs(10)).await;
    let at = game.now();

    let answer = game.stop().await.unwrap();

    // Blue does not win a round it was not allowed to finish.
    assert_eq!(game.stored(round.id).winner, None);
    assert_round_stopped(&game, &round, &answer, at).await;
}

#[tokio::test(start_paused = true)]
async fn a_stopped_round_is_scored_without_end_of_round_points_live_and_in_replay() {
    let rules = ScoringRules::standard();
    let game = Game::scored(Arc::new(rules.clone())).await;
    let round = game.blue_to_play(1).await;
    game.slo.set_red();
    // A useless restart, then the stop: Blue keeps its penalty, Red its
    // breach, and neither the timeout of Blue nor Red's win is counted.
    game.act(round.id, 77, common::ToolName::Restart, Service::Tasks)
        .await;
    tokio::time::sleep(secs(60)).await;

    game.stop().await.unwrap();

    let stopped = game.stored(round.id);
    let events = game.events.events();
    let replayed = score_round(&events, None, &rules);
    assert_eq!(replayed.outcome, Some(Outcome::Stopped));
    assert_eq!(replayed.score, stopped.score);
    assert!(
        stopped.score.blue < 0 && stopped.score.red > 0,
        "{:?}",
        stopped.score
    );
    let facts = game.store.facts_of(round.id).unwrap();
    assert_eq!(facts.attack_effective, None);
    assert_eq!(facts.useless_calls.len(), 1);
    // The final score is published with the end, as for any round.
    let last = game.score_updates().last().copied().unwrap();
    assert_eq!(last.round, stopped.score);
}

// --- Between two rounds, and after the last ---------------------------------------

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_next_round_waits_for_green_opens_no_round() {
    let game = Game::new().await;
    let first = game.blue_to_play(3).await;
    game.engine
        .diagnosis(
            first.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    let finished = game.wait_for(Phase::Finished).await;
    // Red SLOs: round 2 waits for a minute of green.
    game.slo.set_red();
    tokio::time::sleep(secs(30)).await;
    let at = game.now();
    let before = game.names();

    let answer = game.stop().await.unwrap();

    assert_stopped(&answer, at);
    assert_eq!(game.recorded(answer.id), answer);
    // The round played is left as it ended, and nothing is published.
    assert_eq!(game.stored(first.id), finished);
    assert!(!game.store.is_stopped(first.id));
    assert_eq!(game.names(), before);
    game.slo.set_green();
    tokio::time::sleep(secs(3_600)).await;
    assert_eq!(game.store.rounds().len(), 1);
    game.create(config(1)).await;
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_a_fault_is_removed_lets_the_cleanup_finish_first() {
    let game = Game::new().await;
    let round = game.blue_to_play(3).await;
    // The round times out with its fault, which the cluster refuses to
    // delete for a while.
    for _ in 0..10 {
        game.cluster.fail_next(
            Operation::DeleteObject,
            ClusterError::Unreachable("api server down".to_owned()),
        );
    }
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Red));
    assert_eq!(game.cluster.objects().len(), 1);
    let at = game.now();

    let answer = game.stop().await.unwrap();

    assert_stopped(&answer, at);
    // Asked again while the cleanup goes on: the same answer, and the
    // referee is not free yet.
    assert_eq!(game.stop().await.unwrap(), answer);
    let busy = game.engine.create_tournament(config(1)).await;
    assert!(matches!(busy, Err(CreateError::Stopping(_))), "{busy:?}");

    tokio::time::sleep(secs(60)).await;
    assert!(game.cluster.objects().is_empty());
    assert_eq!(game.store.rounds().len(), 1);
    assert!(!game.store.is_stopped(round.id));
    assert_eq!(game.recorded(answer.id), answer);
    game.create(config(1)).await;
}

#[tokio::test(start_paused = true)]
async fn a_tournament_that_played_its_last_round_has_nothing_left_to_stop() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    for _ in 0..10 {
        game.cluster.fail_next(
            Operation::DeleteObject,
            ClusterError::Unreachable("api server down".to_owned()),
        );
    }
    game.wait_for(Phase::Finished).await;

    // Its last round is being cleaned up.
    let ending = game.stop().await;
    assert!(matches!(ending, Err(StopError::Ending(_))), "{ending:?}");

    // Then it is finished.
    let finished = game.wait_for_end().await;
    assert_eq!(finished.status, TournamentStatus::Finished);
    let after = game.stop().await;
    assert!(matches!(after, Err(StopError::Finished(_))), "{after:?}");
    assert!(!game.store.is_stopped(round.id));
    assert_eq!(game.recorded(finished.id), finished);
}

// --- Twice, an unknown id, a failure ------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_second_stop_answers_the_same_and_changes_nothing() {
    let game = Game::new().await;
    game.red_to_play(3).await;
    let first = game.stop().await.unwrap();
    let names = game.names();
    tokio::time::sleep(secs(1)).await;

    let second = game.stop().await.unwrap();

    assert_eq!(second, first);
    assert_eq!(game.names(), names);
    tokio::time::sleep(secs(600)).await;
    assert_eq!(game.stop().await.unwrap(), first);
}

#[tokio::test(start_paused = true)]
async fn a_tournament_stopped_by_the_referee_is_answered_as_it_is() {
    let game = Game::new().await;
    game.cluster.remove_pod("k6-6d8f9c7b5-x2x7q");
    game.create(config(3)).await;
    let gave_up = game.wait_for_end().await;
    assert_eq!(gave_up.status, TournamentStatus::Stopped);

    assert_eq!(game.stop().await.unwrap(), gave_up);
}

#[tokio::test(start_paused = true)]
async fn an_unknown_tournament_is_not_found() {
    let game = Game::new().await;
    let unknown = TournamentId(sqlx::types::Uuid::from_u128(404));

    let answer = game.engine.stop_tournament(unknown).await;

    assert!(
        matches!(answer, Err(StopError::NotFound(id)) if id == unknown),
        "{answer:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_stop_the_database_cannot_record_changes_nothing() {
    let game = Game::new().await;
    let round = game.blue_to_play(3).await;
    game.store.set_available(false);

    let failed = game.stop().await;

    assert!(matches!(failed, Err(StopError::Internal(_))), "{failed:?}");
    game.store.set_available(true);
    assert_eq!(game.stored(round.id).phase, Phase::InProgress);
    assert_eq!(
        game.recorded(game.tournament_id()).status,
        TournamentStatus::Running
    );
    assert_eq!(game.cluster.objects().len(), 1);
    let at = game.now();
    let answer = game.stop().await.unwrap();
    assert_round_stopped(&game, &round, &answer, at).await;
}

// --- The agents ------------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_held_status_answers_as_soon_as_the_round_is_stopped() {
    let game = Game::new().await;
    let round = game.blue_to_play(3).await;
    let seen = game
        .engine
        .current_round(Side::Blue, None, Duration::ZERO)
        .await;
    let engine = game.engine.clone();
    let held = tokio::spawn(async move {
        engine
            .current_round(Side::Blue, Some(&seen.cursor), secs(20))
            .await
    });
    tokio::time::sleep(secs(2)).await;
    assert!(!held.is_finished());
    let at = game.now();

    game.stop().await.unwrap();

    let moved = held.await.unwrap();
    assert_eq!(moved.now, at);
    let shown = moved.status.unwrap();
    assert_eq!(
        (shown.round.id, shown.round.phase),
        (round.id, Phase::Finished)
    );
    assert_eq!(moved.cursor.as_str(), format!("{}:finished", round.id));
}

// --- Restarts ---------------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_stopped_tournament_is_not_resumed_and_its_fault_is_swept_after_a_restart() {
    let game = Game::new().await;
    let round = game.blue_to_play(3).await;
    // The cluster refuses deletions: the cleanup cannot finish before the
    // referee goes down.
    for _ in 0..5 {
        game.cluster.fail_next(
            Operation::DeleteObject,
            ClusterError::Unreachable("api server down".to_owned()),
        );
    }
    let answer = game.stop().await.unwrap();
    assert_eq!(game.cluster.objects().len(), 1);

    let game = game.restart().await;

    // Nothing is resumed: the round stays stopped, no round opens, and the
    // sweep removes the fault once the cluster answers.
    assert_eq!(game.recorded(answer.id), answer);
    assert_eq!(
        game.engine
            .snapshot()
            .round
            .map(|shown| (shown.id, shown.phase)),
        Some((round.id, Phase::Finished))
    );
    tokio::time::sleep(secs(3_600)).await;
    assert!(game.cluster.objects().is_empty());
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
    assert_eq!(game.store.rounds().len(), 1);
    assert!(game.store.is_stopped(round.id));
    assert_eq!(game.stop().await.unwrap(), answer);
    game.create(config(1)).await;
}
