//! A tournament with preventive defences: the referee sets them up before
//! each round, and an attack they absorb ends the round as parried.

use common::read_api::{Defences, TournamentConfig};
use common::{EventPayload, Phase, Service, Side};

use super::{config, key, latency, Game};
use crate::cluster::Call;
use crate::engine::actor::PARRY_PERIOD;

fn defended(rounds: u32) -> TournamentConfig {
    TournamentConfig {
        defences: Defences::ALL,
        ..config(rounds)
    }
}

#[tokio::test(start_paused = true)]
async fn the_defences_are_set_up_before_the_round_and_an_absorbed_attack_is_parried() {
    let game = Game::new().await;
    game.create(defended(1)).await;
    let round = game.wait_for(Phase::Attack).await;

    // Set up before the round opened, and given time to roll out.
    let calls = game.cluster.calls();
    assert!(calls.contains(&Call::ScaleSpare {
        service: Service::Tasks,
        replicas: 1
    }));
    assert!(calls.contains(&Call::SetEnvVar {
        service: Service::Tasks,
        name: "NOTIFY_QUEUE".to_owned(),
        value: Some("on".to_owned()),
    }));

    let answer = game
        .engine
        .attack(round.id, key(1), latency(Service::Notifier))
        .await
        .unwrap();
    assert!(answer.is_accepted(), "{answer:?}");
    let in_progress = game.wait_for(Phase::InProgress).await;
    assert_eq!(in_progress.id, round.id);

    // The SLOs stay green: the defences absorbed the fault.
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Blue));
    let attacked_at = game
        .events
        .events()
        .into_iter()
        .find(|event| {
            matches!(&event.payload, EventPayload::RoundPhase(change) if change.phase == Phase::InProgress)
        })
        .map(|event| event.at)
        .unwrap();
    let lasted = (finished.finished_at.unwrap() - attacked_at)
        .to_std()
        .unwrap();
    assert!(lasted >= PARRY_PERIOD, "{lasted:?}");
    assert!(lasted < PARRY_PERIOD * 2, "{lasted:?}");
    game.wait_for_end().await;
    assert!(game.cluster.objects().is_empty());
}
