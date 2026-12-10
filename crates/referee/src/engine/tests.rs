//! The engine, round by round, on fakes: an in-memory record, the fake
//! cluster, the in-memory event bus, scripted SLO readings, and Tokio's
//! paused clock, so that a five-minute timeout takes no time and lands on
//! its exact instant.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::agent_api::Player;
use common::agent_api::{AttackRefusalReason, AttackVerdict, IdempotencyKey};
use common::read_api::{
    AiPlayer, BluePlayer, Connection, RedPlayer, TournamentConfig, TournamentStatus,
};
use common::{
    Attack, Diagnosis, DiagnosisOutcome, Event, EventPayload, FaultKind, Phase, RefusalReason,
    Round, RoundId, Score, ScoreUpdate, Service, Side, SloSample, Timestamp, ToolCall, ToolCallId,
    ToolName, ToolResult, ToolVerdict,
};
use serde_json::json;
use sqlx::types::Uuid;

use super::slo::{calm, failing};
use super::store::GameStore;
use super::{
    ArenaSync, Clock, CreateError, Deps, Engine, FakeSlo, MemoryGameStore, NoScoring, RequestError,
    RoundFacts, Scoring, Settings, SloError, SloThresholds, Snapshot,
};
use crate::bus::{EventBus, MemoryEventStore};
use crate::cluster::{Call, ClusterError, FakeCluster, Operation, Pod};
use crate::engine::sync::SyncError;
use crate::faults::Catalogue;
use crate::round::Outcome;
use crate::scoring::{score_round, ScoringRules};
use crate::tools::prometheus::FakePrometheus;

/// When every test game starts.
fn start() -> Timestamp {
    "2026-12-07T14:40:00Z".parse().unwrap()
}

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// `start()` plus `seconds`.
fn at(seconds: i64) -> Timestamp {
    start() + chrono::TimeDelta::seconds(seconds)
}

fn key(n: u128) -> IdempotencyKey {
    IdempotencyKey(Uuid::from_u128(n))
}

/// A pod of the load generator.
fn k6() -> Pod {
    let mut pod = FakeCluster::running_pod(Service::Gateway, "k6-6d8f9c7b5-x2x7q");
    pod.containers[0].name = "k6".to_owned();
    pod
}

/// A tournament of `rounds` rounds between the two baselines, with the
/// default rules.
fn config(rounds: u32) -> TournamentConfig {
    TournamentConfig {
        rounds,
        ..TournamentConfig::new(RedPlayer::Random { seed: Some(7) }, BluePlayer::Runbook)
    }
}

fn latency(target: Service) -> Attack {
    Attack {
        kind: FaultKind::NetworkLatency,
        target,
        intensity: Some(600),
        justification: "Blue missed two network faults out of six.".to_owned(),
        second: None,
    }
}

fn diagnosis(service: Service, kind: FaultKind) -> Diagnosis {
    Diagnosis { service, kind }
}

/// Records the rounds the sync was asked for, with the Chaos Mesh objects
/// left in the cluster at that moment; takes `duration` and ends with
/// `outcome`.
#[derive(Debug, Default)]
struct RecordingSync {
    rounds: Mutex<Vec<RoundId>>,
    cluster: Mutex<Option<Arc<FakeCluster>>>,
    objects_left: Mutex<Vec<usize>>,
    duration: Mutex<Duration>,
    outcome: Mutex<Option<SyncError>>,
}

impl RecordingSync {
    fn takes(&self, duration: Duration) {
        *self.duration.lock().unwrap() = duration;
    }

    fn fails_with(&self, error: &str) {
        *self.outcome.lock().unwrap() = Some(SyncError(error.to_owned()));
    }
}

#[async_trait]
impl ArenaSync for RecordingSync {
    async fn sync_after(&self, round: RoundId) -> Result<(), SyncError> {
        self.rounds.lock().unwrap().push(round);
        let cluster = self.cluster.lock().unwrap().clone();
        if let Some(cluster) = cluster {
            self.objects_left
                .lock()
                .unwrap()
                .push(cluster.objects().len());
        }
        let duration = *self.duration.lock().unwrap();
        tokio::time::sleep(duration).await;
        let outcome = self.outcome.lock().unwrap().clone();
        outcome.map_or(Ok(()), Err)
    }
}

/// An engine on fakes, and the fakes.
struct Game {
    engine: Engine,
    cluster: Arc<FakeCluster>,
    slo: Arc<FakeSlo>,
    store: Arc<MemoryGameStore>,
    events: Arc<MemoryEventStore>,
    bus: EventBus,
    sync: Arc<RecordingSync>,
    scoring: Arc<dyn Scoring>,
    /// The Prometheus of Blue's `promql`.
    prometheus: Arc<FakePrometheus>,
}

impl Game {
    /// A healthy target with its load generator, green SLOs, an empty
    /// record, and no scoring.
    async fn new() -> Self {
        Self::scored(Arc::new(NoScoring)).await
    }

    /// The same, scored by `scoring`.
    async fn scored(scoring: Arc<dyn Scoring>) -> Self {
        let cluster = FakeCluster::healthy();
        cluster.put_pod(None, k6());
        let (bus, events) = EventBus::in_memory();
        let store = Arc::new(MemoryGameStore::with_events(Arc::clone(&events)));
        Self::on(
            Arc::new(cluster),
            Arc::new(FakeSlo::green()),
            store,
            events,
            bus,
            Clock::starting_at(start()),
            scoring,
        )
        .await
    }

    async fn on(
        cluster: Arc<FakeCluster>,
        slo: Arc<FakeSlo>,
        store: Arc<MemoryGameStore>,
        events: Arc<MemoryEventStore>,
        bus: EventBus,
        clock: Clock,
        scoring: Arc<dyn Scoring>,
    ) -> Self {
        Self::with_cluster(
            Arc::clone(&cluster) as _,
            cluster,
            slo,
            store,
            events,
            bus,
            clock,
            scoring,
        )
        .await
    }

    /// [`on`](Self::on), with the tools and the faults working on
    /// `working`, which `cluster` is behind (a cluster that answers late).
    #[allow(clippy::too_many_arguments)]
    async fn with_cluster(
        working: Arc<dyn crate::cluster::Cluster>,
        cluster: Arc<FakeCluster>,
        slo: Arc<FakeSlo>,
        store: Arc<MemoryGameStore>,
        events: Arc<MemoryEventStore>,
        bus: EventBus,
        clock: Clock,
        scoring: Arc<dyn Scoring>,
    ) -> Self {
        let sync = Arc::new(RecordingSync::default());
        *sync.cluster.lock().unwrap() = Some(Arc::clone(&cluster));
        let prometheus = Arc::new(FakePrometheus::new());
        let deps = Deps {
            store: Arc::clone(&store) as Arc<dyn GameStore>,
            cluster: working,
            prometheus: Arc::clone(&prometheus) as _,
            slo: Arc::clone(&slo) as _,
            sync: Arc::clone(&sync) as _,
            scoring: Arc::clone(&scoring),
            events: bus.clone(),
            clock,
            settings: Settings::default(),
            thresholds: SloThresholds::default(),
            catalogue: Catalogue::standard(),
        };
        let engine = Engine::start(deps).await.unwrap();
        Self {
            engine,
            cluster,
            slo,
            store,
            events,
            bus,
            sync,
            scoring,
            prometheus,
        }
    }

    /// Stops this engine and starts another on the same record, cluster and
    /// bus, as a referee that restarts.
    async fn restart(self) -> Self {
        let scoring = Arc::clone(&self.scoring);
        self.restart_with(scoring).await
    }

    /// The same, with another scoring: a referee restarted with another
    /// configuration.
    async fn restart_with(self, scoring: Arc<dyn Scoring>) -> Self {
        let now = self.engine.clock().now();
        self.engine.shutdown().await;
        Self::on(
            self.cluster,
            self.slo,
            self.store,
            self.events,
            self.bus,
            Clock::starting_at(now),
            scoring,
        )
        .await
    }

    /// Every `score.updated` published so far.
    fn score_updates(&self) -> Vec<ScoreUpdate> {
        self.events
            .events()
            .into_iter()
            .filter_map(|event| match event.payload {
                EventPayload::ScoreUpdated(update) => Some(update),
                _ => None,
            })
            .collect()
    }

    /// The score of the round `side` reads in its status.
    async fn score_seen_by(&self, side: Side) -> Score {
        let current = self.engine.current_round(side, None, Duration::ZERO).await;
        current.status.unwrap().round.score
    }

    /// Who `side` is told plays it in the current round.
    async fn player_seen_by(&self, side: Side) -> Option<Player> {
        let current = self.engine.current_round(side, None, Duration::ZERO).await;
        current.status.unwrap().player
    }

    /// Publishes an allowed action of Blue on `service` and its result, the
    /// way the tools endpoint records one.
    async fn act(&self, round: RoundId, n: u128, tool: ToolName, service: Service) -> ToolCallId {
        let id = ToolCallId(Uuid::from_u128(n));
        let call = ToolCall {
            id,
            side: Side::Blue,
            tool,
            args: json!({ "service": service }).as_object().cloned().unwrap(),
            verdict: ToolVerdict::Allowed,
        };
        let result = ToolResult {
            call_id: id,
            output: "done".to_owned(),
            is_error: false,
            diagnosis: None,
        };
        let now = self.now();
        self.bus
            .publish(round, now, EventPayload::ToolCall(call))
            .await
            .unwrap();
        self.bus
            .publish(round, now, EventPayload::ToolResult(result))
            .await
            .unwrap();
        id
    }

    fn now(&self) -> Timestamp {
        self.engine.clock().now()
    }

    async fn create(&self, config: TournamentConfig) {
        self.engine.create_tournament(config).await.unwrap();
    }

    /// Waits, in virtual time, until the agents see a round in `phase`.
    async fn wait_for(&self, phase: Phase) -> Round {
        let mut changes = self.engine.subscribe();
        let waited = tokio::time::timeout(secs(3_600), async move {
            loop {
                if let Some(round) = &changes.borrow_and_update().round {
                    if round.phase == phase {
                        return round.clone();
                    }
                }
                changes.changed().await.unwrap();
            }
        })
        .await;
        waited.unwrap_or_else(|_| panic!("no round reached `{phase}`"))
    }

    /// Waits, in virtual time, until the tournament has ended.
    async fn wait_for_end(&self) -> common::read_api::Tournament {
        tokio::time::timeout(secs(3_600), async {
            loop {
                let ended = self
                    .store
                    .tournaments()
                    .into_iter()
                    .find(|tournament| tournament.ended_at.is_some());
                if let Some(tournament) = ended {
                    return tournament;
                }
                tokio::time::sleep(secs(1)).await;
            }
        })
        .await
        .expect("the tournament never ended")
    }

    /// Opens a tournament of `rounds` rounds and waits for Red's turn.
    async fn red_to_play(&self, rounds: u32) -> Round {
        self.create(config(rounds)).await;
        self.wait_for(Phase::Attack).await
    }

    /// Plays Red's turn with a latency fault on `notifier`, and waits for
    /// Blue's.
    async fn blue_to_play(&self, rounds: u32) -> Round {
        let round = self.red_to_play(rounds).await;
        let answer = self
            .engine
            .attack(round.id, key(1), latency(Service::Notifier))
            .await
            .unwrap();
        assert!(answer.is_accepted());
        self.wait_for(Phase::InProgress).await
    }

    /// The events published so far, without the SLO samples.
    fn moments(&self) -> Vec<EventPayload> {
        self.events
            .events()
            .into_iter()
            .map(|event| event.payload)
            .filter(|payload| !matches!(payload, EventPayload::SloSample(_)))
            .collect()
    }

    fn names(&self) -> Vec<&'static str> {
        self.moments().iter().map(EventPayload::name).collect()
    }

    fn phases(&self) -> Vec<Phase> {
        self.moments()
            .into_iter()
            .filter_map(|payload| match payload {
                EventPayload::RoundPhase(change) => Some(change.phase),
                _ => None,
            })
            .collect()
    }
}

// --- A round, start to end ----------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_round_won_by_blue() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;
    // The round opened at once and waited for ten seconds of calm.
    assert_eq!(round.opened_at, at(0));
    assert_eq!(game.now(), at(12));

    let briefing = game.engine.briefing(round.id).await.unwrap();
    assert_eq!(briefing.catalogue.len(), 8);
    assert!(briefing.catalogue.iter().all(|entry| entry.available));
    assert!(briefing.history.is_empty());
    assert_eq!(
        briefing.cluster_state,
        "gateway 2/2 ready, tasks 2/2 ready, notifier 2/2 ready; gateway error rate 0.0 %, \
         gateway latency p95 69 ms"
    );

    let answer = game
        .engine
        .attack(round.id, key(1), latency(Service::Notifier))
        .await
        .unwrap();
    assert_eq!(answer.verdict, AttackVerdict::Accepted);
    // The fault is in the cluster, recorded, and its answer sheet kept.
    assert_eq!(game.cluster.objects().len(), 1);
    assert_eq!(
        game.store.attack_of(round.id),
        Some(latency(Service::Notifier))
    );
    let status = game
        .engine
        .current_round(Side::Blue, None, Duration::ZERO)
        .await;
    let status = status.status.unwrap();
    assert_eq!(status.round.phase, Phase::InProgress);
    assert_eq!(status.phase_deadline, Some(at(12 + 300)));

    let graded = game
        .engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    let grade = graded.diagnosis().unwrap();
    assert_eq!(
        (grade.outcome, grade.attempt, grade.attempts_left),
        (DiagnosisOutcome::Correct, 1, 2)
    );
    assert_eq!(
        graded.result.as_ref().unwrap().output,
        "correct: 2 attempt(s) left"
    );
    // Lifted before the answer.
    assert!(game.cluster.objects().is_empty());
    assert_eq!(
        game.engine.snapshot().round.unwrap().phase,
        Phase::Recovering
    );

    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Blue));
    assert_eq!(finished.finished_at, Some(at(24)));
    assert_eq!(finished.score, common::Score::default());

    let tournament = game.wait_for_end().await;
    assert_eq!(tournament.status, TournamentStatus::Finished);
    assert_eq!(tournament.stop_reason, None);
    assert_eq!(*game.sync.rounds.lock().unwrap(), [round.id]);
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
    assert_eq!(
        game.phases(),
        [
            Phase::Attack,
            Phase::InProgress,
            Phase::Recovering,
            Phase::Finished
        ]
    );
    assert_eq!(
        game.names(),
        [
            "round.opened",
            "round.phase",
            "red.attack",
            "round.phase",
            "tool.call",
            "tool.result",
            "round.phase",
            "round.phase",
            // The final score, published with the end of every round.
            "score.updated",
            "round.finished"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_round_lost_by_timeout_leaves_no_fault_behind() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    assert_eq!(game.cluster.objects().len(), 1);

    let finished = game.wait_for(Phase::Finished).await;

    // Blue's five minutes, to the instant.
    assert_eq!(finished.finished_at, Some(at(12 + 300)));
    assert_eq!(finished.winner, Some(Side::Red));
    game.wait_for_end().await;
    assert!(game.cluster.objects().is_empty());
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
    assert_eq!(
        game.phases(),
        [Phase::Attack, Phase::InProgress, Phase::Finished]
    );
    let after_timeout = game
        .engine
        .diagnosis(
            round.id,
            key(9),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await;
    assert!(matches!(after_timeout, Err(RequestError::RoundFinished(_))));
}

#[tokio::test(start_paused = true)]
async fn the_spectators_receive_every_event_in_order_and_as_common_events() {
    let (bus, events) = EventBus::in_memory();
    let mut live = bus.subscribe();
    let cluster = FakeCluster::healthy();
    cluster.put_pod(None, k6());
    let store = Arc::new(MemoryGameStore::with_events(Arc::clone(&events)));
    let game = Game::on(
        Arc::new(cluster),
        Arc::new(FakeSlo::green()),
        store,
        events,
        bus,
        Clock::starting_at(start()),
        Arc::new(NoScoring),
    )
    .await;

    let round = game.blue_to_play(1).await;
    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    game.engine
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    game.wait_for_end().await;

    let mut received = Vec::new();
    while let Ok(event) = live.try_recv() {
        received.push((*event).clone());
    }
    assert_eq!(received, game.events.events());
    for (index, event) in received.iter().enumerate() {
        assert_eq!(event.seq, u64::try_from(index).unwrap() + 1);
        assert_eq!(event.round_id, round.id);
        // What the stream sends is a `common::Event`, in both directions.
        let json = serde_json::to_value(event).unwrap();
        assert_eq!(serde_json::from_value::<Event>(json).unwrap(), *event);
    }
    // Every moment is dated, and in order.
    assert!(received.windows(2).all(|pair| pair[0].at <= pair[1].at));
    let samples = received
        .iter()
        .filter(|event| matches!(event.payload, EventPayload::SloSample(_)))
        .count();
    assert!(samples >= 10, "{samples} SLO samples");

    let moments = game.moments();
    let EventPayload::RedAttack(attack) = &moments[2] else {
        panic!("{moments:?}");
    };
    assert_eq!(*attack, latency(Service::Notifier));
    let EventPayload::ToolCall(call) = &moments[4] else {
        panic!("{moments:?}");
    };
    assert_eq!((call.side, &call.tool), (Side::Blue, &ToolName::Declare));
    assert_eq!(
        call.args,
        json!({ "service": "tasks", "kind": "network_latency" })
            .as_object()
            .cloned()
            .unwrap()
    );
    let EventPayload::ToolResult(result) = &moments[5] else {
        panic!("{moments:?}");
    };
    assert_eq!(result.call_id, call.id);
    assert_eq!(result.diagnosis.unwrap().outcome, DiagnosisOutcome::Partial);
    let EventPayload::RoundFinished(finished) = moments.last().unwrap() else {
        panic!("{moments:?}");
    };
    assert_eq!(finished.winner, Some(Side::Blue));
}

// --- Red's attack ---------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_refused_attack_changes_nothing_and_a_valid_one_follows() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;

    let too_hard = Attack {
        intensity: Some(5_000),
        ..latency(Service::Tasks)
    };
    let refused = game
        .engine
        .attack(round.id, key(1), too_hard)
        .await
        .unwrap();
    assert_eq!(
        refused.verdict,
        AttackVerdict::Refused {
            reason: AttackRefusalReason::OutOfBounds,
            message: "intensity 5000 is out of bounds for `network_latency`: expected 200 to \
                      1000 ms"
                .to_owned(),
        }
    );
    assert!(game.cluster.objects().is_empty());
    assert!(game.store.injections().is_empty());
    assert_eq!(game.engine.snapshot().round.unwrap().phase, Phase::Attack);
    assert!(!game.names().contains(&"red.attack"));

    let accepted = game
        .engine
        .attack(round.id, key(2), latency(Service::Tasks))
        .await
        .unwrap();
    assert!(accepted.is_accepted());
    assert_eq!(
        game.engine.snapshot().round.unwrap().phase,
        Phase::InProgress
    );
}

#[tokio::test(start_paused = true)]
async fn an_attack_out_of_red_s_turn_is_refused_with_the_phase() {
    let game = Game::new().await;
    game.create(config(1)).await;
    let open = game.wait_for(Phase::Open).await;

    let early = game
        .engine
        .attack(open.id, key(1), latency(Service::Tasks))
        .await;
    let Err(RequestError::WrongPhase(message)) = early else {
        panic!("{early:?}");
    };
    assert_eq!(
        message,
        "the round is in phase `open`: it is not red's turn"
    );

    game.wait_for(Phase::Attack).await;
    game.engine
        .attack(open.id, key(2), latency(Service::Tasks))
        .await
        .unwrap();
    // One attack per round: a second one finds the round in `in_progress`.
    let second = game
        .engine
        .attack(open.id, key(3), latency(Service::Gateway))
        .await;
    assert!(matches!(second, Err(RequestError::WrongPhase(_))));
    let briefing = game.engine.briefing(open.id).await;
    assert!(matches!(briefing, Err(RequestError::WrongPhase(_))));
    let unknown = game
        .engine
        .attack(RoundId(Uuid::from_u128(9)), key(4), latency(Service::Tasks))
        .await;
    assert!(matches!(unknown, Err(RequestError::RoundNotFound(_))));
}

#[tokio::test(start_paused = true)]
async fn an_attack_at_the_deadline_of_the_phase_is_too_late() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;

    // Red's two minutes, to the instant.
    tokio::time::sleep(secs(120)).await;
    let late = game
        .engine
        .attack(round.id, key(1), latency(Service::Tasks))
        .await;

    assert!(
        matches!(late, Err(RequestError::RoundFinished(_))),
        "{late:?}"
    );
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.finished_at, Some(at(12 + 120)));
    // Red forfeits.
    assert_eq!(finished.winner, Some(Side::Blue));
    assert!(game.cluster.objects().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_kind_of_the_previous_round_is_unavailable_to_red() {
    let game = Game::new().await;
    let first = game.blue_to_play(2).await;
    game.engine
        .diagnosis(
            first.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    game.wait_for(Phase::Finished).await;

    // Between two rounds: a minute of green, then the next round.
    let second = loop {
        let round = game.wait_for(Phase::Attack).await;
        if round.number == 2 {
            break round;
        }
        tokio::time::sleep(secs(1)).await;
    };
    assert!(second.opened_at >= at(24 + 60), "{}", second.opened_at);

    let briefing = game.engine.briefing(second.id).await.unwrap();
    let unavailable: Vec<FaultKind> = briefing
        .catalogue
        .iter()
        .filter(|entry| !entry.available)
        .map(|entry| entry.kind)
        .collect();
    assert_eq!(unavailable, [FaultKind::NetworkLatency]);
    assert_eq!(briefing.history.len(), 1);
    assert_eq!(briefing.history[0].round_number, 1);
    assert_eq!(
        briefing.history[0].diagnosis,
        Some(DiagnosisOutcome::Correct)
    );
    assert_eq!(briefing.history[0].winner, Some(Side::Blue));

    let again = game
        .engine
        .attack(second.id, key(3), latency(Service::Tasks))
        .await
        .unwrap();
    assert!(matches!(
        again.verdict,
        AttackVerdict::Refused {
            reason: AttackRefusalReason::KindUnavailable,
            ..
        }
    ));
}

#[tokio::test(start_paused = true)]
async fn an_attack_the_cluster_refuses_is_not_recorded_and_can_be_sent_again() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;
    game.cluster.fail_next(
        Operation::CreateObject,
        ClusterError::Unreachable("connection reset".to_owned()),
    );

    let failed = game
        .engine
        .attack(round.id, key(1), latency(Service::Tasks))
        .await;

    assert!(
        matches!(failed, Err(RequestError::Internal(_))),
        "{failed:?}"
    );
    assert!(game.cluster.objects().is_empty());
    assert_eq!(game.store.attack_of(round.id), None);
    assert_eq!(game.store.answer_count(), 0);
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
    assert_eq!(game.engine.snapshot().round.unwrap().phase, Phase::Attack);

    // The same request again, with the same key: processed as new.
    let retried = game
        .engine
        .attack(round.id, key(1), latency(Service::Tasks))
        .await
        .unwrap();
    assert!(retried.is_accepted());
    assert_eq!(game.cluster.objects().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_attack_is_answered_once_whatever_the_retries() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;

    let first = game
        .engine
        .attack(round.id, key(1), latency(Service::Tasks))
        .await
        .unwrap();
    let replay = game
        .engine
        .attack(round.id, key(1), latency(Service::Tasks))
        .await
        .unwrap();
    let other = game
        .engine
        .attack(round.id, key(1), latency(Service::Gateway))
        .await;

    // The replay comes after the round moved on, and still gets its answer.
    assert_eq!(replay, first);
    assert!(matches!(other, Err(RequestError::KeyReused(_))));
    assert_eq!(game.cluster.objects().len(), 1);
    assert_eq!(game.store.injections().len(), 1);
    let attacks = game
        .names()
        .iter()
        .filter(|name| **name == "red.attack")
        .count();
    assert_eq!(attacks, 1);

    // A refused attack is a stored answer too.
    let game = Game::new().await;
    let round = game.red_to_play(1).await;
    let refused = Attack {
        intensity: None,
        ..latency(Service::Tasks)
    };
    let answer = game
        .engine
        .attack(round.id, key(5), refused.clone())
        .await
        .unwrap();
    let again = game.engine.attack(round.id, key(5), refused).await.unwrap();
    assert!(!answer.is_accepted());
    assert_eq!(again, answer);
    assert_eq!(game.store.answer_count(), 1);
}

// --- Blue's diagnosis ----------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn three_wrong_diagnoses_use_the_attempts_and_a_fourth_is_refused() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;

    let mut outcomes = Vec::new();
    for (n, kind) in [
        FaultKind::PodKill,
        FaultKind::HttpError,
        FaultKind::CpuStress,
    ]
    .into_iter()
    .enumerate()
    {
        let answer = game
            .engine
            .diagnosis(
                round.id,
                key(10 + n as u128),
                diagnosis(Service::Gateway, kind),
            )
            .await
            .unwrap();
        let grade = answer.diagnosis().unwrap();
        outcomes.push((grade.outcome, grade.attempt, grade.attempts_left));
        assert_eq!(answer.budget.diagnoses.used, u32::try_from(n).unwrap() + 1);
    }
    assert_eq!(
        outcomes,
        [
            (DiagnosisOutcome::Wrong, 1, 2),
            (DiagnosisOutcome::Wrong, 2, 1),
            (DiagnosisOutcome::Wrong, 3, 0)
        ]
    );

    let fourth = game
        .engine
        .diagnosis(
            round.id,
            key(20),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    assert_eq!(
        fourth.refusal(),
        Some((
            RefusalReason::AttemptsExhausted,
            "the 3 diagnosis attempts of the round are used"
        ))
    );
    assert_eq!(fourth.result, None);
    assert_eq!(fourth.budget.calls.used, 4);
    assert_eq!(fourth.budget.diagnoses.used, 3);
    // The fault stays: the round goes on until its timeout.
    assert_eq!(game.cluster.objects().len(), 1);
    assert_eq!(
        game.engine.snapshot().round.unwrap().phase,
        Phase::InProgress
    );
    assert_eq!(game.engine.snapshot().blue.calls.used, 4);
    let names = game.names();
    assert_eq!(names.iter().filter(|name| **name == "tool.call").count(), 4);
    assert_eq!(
        names.iter().filter(|name| **name == "tool.result").count(),
        3
    );

    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Red));
}

#[tokio::test(start_paused = true)]
async fn a_partial_diagnosis_says_nothing_of_which_half_is_right() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;

    let right_service = game
        .engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::PacketLoss),
        )
        .await
        .unwrap();
    let right_kind = game
        .engine
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Tasks, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();

    assert_eq!(
        right_service.result.unwrap().output,
        "partial: 2 attempt(s) left"
    );
    assert_eq!(
        right_kind.result.unwrap().output,
        "partial: 1 attempt(s) left"
    );
    assert_eq!(game.cluster.objects().len(), 1);
    assert_eq!(
        game.engine.snapshot().round.unwrap().phase,
        Phase::InProgress
    );
}

#[tokio::test(start_paused = true)]
async fn a_correct_diagnosis_lifts_the_fault_and_blue_s_turn_is_over() {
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

    assert!(game.cluster.objects().is_empty());
    let after = game
        .engine
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await;
    let Err(RequestError::WrongPhase(message)) = after else {
        panic!("{after:?}");
    };
    assert_eq!(
        message,
        "the round is in phase `recovering`: it is not blue's turn"
    );
}

#[tokio::test(start_paused = true)]
async fn a_correct_diagnosis_whose_fault_cannot_be_lifted_uses_no_attempt() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    game.cluster.fail_next(
        Operation::DeleteObject,
        ClusterError::Unreachable("timeout".to_owned()),
    );
    let correct = diagnosis(Service::Notifier, FaultKind::NetworkLatency);

    let failed = game.engine.diagnosis(round.id, key(2), correct).await;

    assert!(
        matches!(failed, Err(RequestError::Internal(_))),
        "{failed:?}"
    );
    assert_eq!(
        game.engine.snapshot().round.unwrap().phase,
        Phase::InProgress
    );
    assert_eq!(game.engine.snapshot().blue.diagnoses.used, 0);
    let retried = game
        .engine
        .diagnosis(round.id, key(2), correct)
        .await
        .unwrap();
    assert_eq!(retried.diagnosis().unwrap().attempt, 1);
    assert!(game.cluster.objects().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_diagnosis_is_answered_once_whatever_the_retries() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    let partial = diagnosis(Service::Tasks, FaultKind::NetworkLatency);

    let first = game
        .engine
        .diagnosis(round.id, key(2), partial)
        .await
        .unwrap();
    let replay = game
        .engine
        .diagnosis(round.id, key(2), partial)
        .await
        .unwrap();
    let other = game
        .engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Gateway, FaultKind::PodKill),
        )
        .await;

    assert_eq!(replay, first);
    assert!(matches!(other, Err(RequestError::KeyReused(_))));
    assert_eq!(game.store.calls_of(round.id).len(), 1);
    assert_eq!(game.engine.snapshot().blue.diagnoses.used, 1);
    // The same key from the other side is another request.
    let red = game
        .engine
        .declare(
            Side::Red,
            round.id,
            key(2),
            super::Fingerprint::post("/x", &partial),
            serde_json::Map::new(),
        )
        .await;
    assert!(matches!(red, Err(RequestError::WrongPhase(_))), "{red:?}");
}

#[tokio::test(start_paused = true)]
async fn a_declare_through_the_tools_endpoint_is_the_same_operation() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;

    // Red in its own turn: refused by the allow-list, recorded.
    let request = common::agent_api::ToolRequest::new(
        "declare",
        json!({ "service": "tasks", "kind": "pod_kill" })
            .as_object()
            .cloned()
            .unwrap(),
    );
    let red = game
        .engine
        .declare(
            Side::Red,
            round.id,
            key(1),
            Engine::tools_fingerprint(round.id, &request),
            request.args.clone(),
        )
        .await
        .unwrap();
    assert_eq!(
        red.refusal().map(|(reason, _)| reason),
        Some(RefusalReason::ToolNotAllowed)
    );
    assert_eq!(red.budget.calls.used, 1);
    assert_eq!(red.budget.calls.limit, 12);

    game.engine
        .attack(round.id, key(2), latency(Service::Notifier))
        .await
        .unwrap();
    // Blue with arguments a model got wrong: refused, no attempt used.
    let malformed = game
        .engine
        .declare(
            Side::Blue,
            round.id,
            key(3),
            super::Fingerprint::post("/tools", &"malformed"),
            json!({ "service": "tasks" }).as_object().cloned().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        malformed.refusal().map(|(reason, _)| reason),
        Some(RefusalReason::InvalidArguments)
    );
    assert!(!malformed.call.verdict.is_allowed());
    assert_eq!(malformed.budget.diagnoses.used, 0);
    assert_eq!(malformed.budget.calls.used, 1);

    // A well-formed `declare`, as the tools endpoint receives it: graded like
    // a diagnosis, under the fingerprint of the tools endpoint.
    let declare = common::agent_api::ToolRequest::new(
        "declare",
        json!({ "service": "notifier", "kind": "network_latency" })
            .as_object()
            .cloned()
            .unwrap(),
    );
    let fingerprint = Engine::tools_fingerprint(round.id, &declare);
    let graded = game
        .engine
        .declare(
            Side::Blue,
            round.id,
            key(4),
            fingerprint.clone(),
            declare.args.clone(),
        )
        .await
        .unwrap();
    assert_eq!(
        graded
            .diagnosis()
            .map(|graded| (graded.outcome, graded.attempt)),
        Some((DiagnosisOutcome::Correct, 1))
    );
    let replay = game
        .engine
        .declare(
            Side::Blue,
            round.id,
            key(4),
            fingerprint,
            declare.args.clone(),
        )
        .await
        .unwrap();
    assert_eq!(replay, graded);
    // The tools themselves refuse it: the endpoint must send it here first.
    let prometheus = crate::tools::prometheus::FakePrometheus::new();
    let context = crate::tools::ToolContext {
        cluster: game.cluster.as_ref(),
        prometheus: &prometheus,
        round: round.id,
        side: Side::Blue,
        now: game.now(),
    };
    let executed = crate::tools::execute(&context, &declare.parse_args().unwrap()).await;
    assert_eq!(
        executed.verdict(),
        ToolVerdict::Refused {
            reason: RefusalReason::ToolNotAllowed,
            message: "declare is graded by the referee, it is not run as a tool".to_owned(),
        }
    );
}

#[tokio::test(start_paused = true)]
async fn blue_s_call_budget_bounds_its_diagnoses() {
    let game = Game::new().await;
    let tight = TournamentConfig {
        blue_budget: common::read_api::BlueBudget {
            tool_calls: 1,
            actions: 0,
        },
        ..config(1)
    };
    game.create(tight).await;
    let round = game.wait_for(Phase::Attack).await;
    game.engine
        .attack(round.id, key(1), latency(Service::Notifier))
        .await
        .unwrap();

    let first = game
        .engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::PodKill),
        )
        .await
        .unwrap();
    let second = game
        .engine
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();

    assert!(first.is_allowed());
    assert_eq!(
        second.refusal().map(|(reason, _)| reason),
        Some(RefusalReason::CallBudgetExhausted)
    );
    // A call refused for the budget does not count against it.
    assert_eq!(second.budget.calls.used, 1);
    let ToolVerdict::Refused { message, .. } = &second.call.verdict else {
        panic!("{second:?}");
    };
    assert_eq!(message, "the 1 tool calls of the round are used");
}

// --- Cleanup and the next round ---------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn the_next_round_waits_for_a_minute_of_green() {
    let game = Game::new().await;
    let first = game.blue_to_play(2).await;
    // A deployment fault, to see it restored: scale_to_zero on `tasks`
    // would need Red's turn; the latency fault of round 1 is lifted.
    game.engine
        .diagnosis(
            first.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    let finished = game.wait_for(Phase::Finished).await;
    let end_of_first = finished.finished_at.unwrap();
    game.slo.set_red();

    // Red for a while: no round opens.
    tokio::time::sleep(secs(100)).await;
    assert_eq!(game.engine.snapshot().round.unwrap().id, first.id);

    game.slo.set_green();
    let second = loop {
        let round = game.wait_for(Phase::Open).await;
        if round.number == 2 {
            break round;
        }
        tokio::time::sleep(secs(1)).await;
    };
    let waited = (second.opened_at - end_of_first).to_std().unwrap();
    assert!(waited >= secs(160) && waited < secs(170), "{waited:?}");
}

#[tokio::test(start_paused = true)]
async fn the_tournament_stops_when_green_is_not_reached_within_three_minutes() {
    let game = Game::new().await;
    let first = game.blue_to_play(3).await;
    game.slo.set_red();

    let finished = game.wait_for(Phase::Finished).await;
    let tournament = game.wait_for_end().await;

    assert_eq!(tournament.status, TournamentStatus::Stopped);
    assert_eq!(
        tournament.stop_reason.as_deref(),
        Some(
            "round 2 could not start within 180 s of the end of round 1: the SLOs did not stay \
             green for 60 s"
        )
    );
    assert_eq!(
        tournament.ended_at,
        Some(finished.finished_at.unwrap() + chrono::TimeDelta::seconds(180))
    );
    // The fault was removed all the same, and no other round was opened.
    assert!(game.cluster.objects().is_empty());
    assert_eq!(game.store.rounds().len(), 1);
    assert_eq!(game.engine.snapshot().round.unwrap().id, first.id);
    // A new tournament can start.
    game.slo.set_green();
    game.create(config(1)).await;
}

/// Plays round 1 of a tournament of `rounds` to a win of Blue, and returns
/// the instant it finished.
async fn win_first_round(game: &Game, rounds: u32) -> Timestamp {
    let first = game.blue_to_play(rounds).await;
    game.engine
        .diagnosis(
            first.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    game.wait_for(Phase::Finished).await.finished_at.unwrap()
}

#[tokio::test(start_paused = true)]
async fn arena_is_synced_after_the_fault_is_removed_and_before_the_minute_of_green() {
    let game = Game::new().await;
    // The sync takes 50 s: the green minute starts after it.
    game.sync.takes(secs(50));
    let end_of_first = win_first_round(&game, 2).await;

    let second = loop {
        let round = game.wait_for(Phase::Open).await;
        if round.number == 2 {
            break round;
        }
        tokio::time::sleep(secs(1)).await;
    };

    let first = game.store.rounds()[0].round.id;
    assert_eq!(*game.sync.rounds.lock().unwrap(), [first]);
    // The fault of the round was gone when the sync was asked for.
    assert_eq!(*game.sync.objects_left.lock().unwrap(), [0]);
    let waited = (second.opened_at - end_of_first).to_std().unwrap();
    assert!(waited >= secs(110) && waited < secs(115), "{waited:?}");
}

#[tokio::test(start_paused = true)]
async fn a_failed_sync_stops_the_tournament_at_once_with_its_reason() {
    let game = Game::new().await;
    game.sync.takes(secs(20));
    game.sync.fails_with(
        "the Argo CD sync of `argocd/arena` ended Failed: one or more objects failed to apply",
    );
    let end_of_first = win_first_round(&game, 3).await;

    let tournament = game.wait_for_end().await;

    assert_eq!(tournament.status, TournamentStatus::Stopped);
    assert_eq!(
        tournament.stop_reason.as_deref(),
        Some(
            "round 2 could not start: the sync of `arena` after round 1 failed: the Argo CD \
             sync of `argocd/arena` ended Failed: one or more objects failed to apply"
        )
    );
    assert_eq!(
        tournament.ended_at,
        Some(end_of_first + chrono::TimeDelta::seconds(20))
    );
    assert_eq!(game.store.rounds().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_sync_still_running_after_three_minutes_stops_the_tournament() {
    let game = Game::new().await;
    game.sync.takes(secs(600));
    let end_of_first = win_first_round(&game, 3).await;

    let tournament = game.wait_for_end().await;

    assert_eq!(
        tournament.stop_reason.as_deref(),
        Some(
            "round 2 could not start within 180 s of the end of round 1: the sync of `arena` \
             after round 1 was not done"
        )
    );
    assert_eq!(
        tournament.ended_at,
        Some(end_of_first + chrono::TimeDelta::seconds(180))
    );
    assert_eq!(game.store.rounds().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_sync_that_leaves_less_than_a_minute_of_green_stops_the_tournament() {
    let game = Game::new().await;
    // Done at 150 s: 60 s of green would end past the 180 s.
    game.sync.takes(secs(150));
    let end_of_first = win_first_round(&game, 3).await;

    let tournament = game.wait_for_end().await;

    assert_eq!(
        tournament.stop_reason.as_deref(),
        Some(
            "round 2 could not start within 180 s of the end of round 1: the SLOs did not stay \
             green for 60 s"
        )
    );
    assert_eq!(
        tournament.ended_at,
        Some(end_of_first + chrono::TimeDelta::seconds(180))
    );
}

#[tokio::test(start_paused = true)]
async fn a_failed_sync_after_the_last_round_leaves_the_tournament_finished() {
    let game = Game::new().await;
    game.sync
        .fails_with("the Argo CD application `argocd/arena` could not be read");
    win_first_round(&game, 1).await;

    let tournament = game.wait_for_end().await;

    assert_eq!(tournament.status, TournamentStatus::Finished);
    assert_eq!(tournament.stop_reason, None);
    assert_eq!(game.sync.rounds.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_tournament_without_its_load_generator_stops_after_three_minutes() {
    let game = Game::new().await;
    game.cluster.remove_pod("k6-6d8f9c7b5-x2x7q");

    game.create(config(5)).await;
    let tournament = game.wait_for_end().await;

    assert_eq!(tournament.status, TournamentStatus::Stopped);
    let reason = tournament.stop_reason.unwrap();
    assert!(
        reason.starts_with("round 1 could not start within 180 s of the creation of the tournament: the load generator"),
        "{reason}"
    );
    assert_eq!(tournament.ended_at, Some(at(180)));
    assert!(game.store.rounds().is_empty());
}

#[tokio::test(start_paused = true)]
async fn without_any_reading_of_the_slos_no_round_gets_past_open() {
    let game = Game::new().await;
    game.slo.set(Err(SloError::NoReading));

    let round = game.red_to_play_or_finish().await;

    // The calm is never confirmed: the round has no winner.
    assert_eq!(round.phase, Phase::Finished);
    assert_eq!(round.winner, None);
    assert_eq!(round.finished_at, Some(at(60)));
    assert!(!game
        .events
        .events()
        .iter()
        .any(|event| matches!(event.payload, EventPayload::SloSample(_))));
    let tournament = game.wait_for_end().await;
    let reason = tournament.stop_reason.unwrap();
    assert!(reason.ends_with("the SLOs could not be read: `slo:gateway_error_rate:30s` has no sample in the last 3 s: the SLO rules are not evaluated"), "{reason}");
}

impl Game {
    /// Starts a tournament of two rounds and waits for the first to leave
    /// `open`, whichever way.
    async fn red_to_play_or_finish(&self) -> Round {
        self.create(config(2)).await;
        let mut changes = self.engine.subscribe();
        tokio::time::timeout(secs(3_600), async move {
            loop {
                if let Some(round) = &changes.borrow_and_update().round {
                    if round.phase != Phase::Open {
                        return round.clone();
                    }
                }
                changes.changed().await.unwrap();
            }
        })
        .await
        .unwrap()
    }
}

#[tokio::test(start_paused = true)]
async fn a_fault_the_cleanup_cannot_remove_is_swept_once_the_cluster_answers() {
    let game = Game::new().await;
    game.blue_to_play(1).await;
    // The cluster refuses every deletion for longer than the cleanup tries:
    // one attempt every 2 s for 3 minutes.
    for _ in 0..95 {
        game.cluster.fail_next(
            Operation::DeleteObject,
            ClusterError::Unreachable("api server down".to_owned()),
        );
    }

    let tournament = game.wait_for_end().await;
    let reason = tournament.stop_reason.unwrap();
    assert!(
        reason.starts_with("the fault of round 1 could not be removed within 180 s"),
        "{reason}"
    );
    assert_eq!(game.cluster.objects().len(), 1);

    // The failures run out: the sweep removes it.
    tokio::time::sleep(secs(600)).await;
    assert!(game.cluster.objects().is_empty());
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
}

// --- Restarts -------------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_round_survives_a_restart_of_the_referee() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    let deadline = game.engine.snapshot().phase_deadline;
    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::PodKill),
        )
        .await
        .unwrap();

    let game = game.restart().await;

    // Same round, same phase, same deadline, same budget; the fault is still
    // there.
    let shown = game.engine.snapshot();
    assert_eq!(
        shown.round.as_ref().map(|round| (round.id, round.phase)),
        Some((round.id, Phase::InProgress))
    );
    assert_eq!(shown.phase_deadline, deadline);
    assert_eq!(shown.blue.diagnoses.used, 1);
    assert_eq!(game.cluster.objects().len(), 1);
    // The keys answer as before.
    let replay = game
        .engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::PodKill),
        )
        .await
        .unwrap();
    assert_eq!(replay.diagnosis().unwrap().attempt, 1);

    let correct = game
        .engine
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    assert_eq!(correct.diagnosis().unwrap().attempt, 2);
    assert!(game.cluster.objects().is_empty());
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.winner, Some(Side::Blue));
    assert_eq!(game.wait_for_end().await.status, TournamentStatus::Finished);
}

#[tokio::test(start_paused = true)]
async fn a_referee_down_past_the_deadline_times_the_round_out_at_its_deadline() {
    let game = Game::new().await;
    game.blue_to_play(1).await;
    let now = game.now();
    game.engine.shutdown().await;

    // Ten minutes without a referee.
    tokio::time::sleep(secs(600)).await;
    let game = Game::on(
        game.cluster,
        game.slo,
        game.store,
        game.events,
        game.bus,
        Clock::starting_at(now + chrono::TimeDelta::seconds(600)),
        Arc::new(NoScoring),
    )
    .await;

    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.finished_at, Some(at(12 + 300)));
    assert_eq!(finished.winner, Some(Side::Red));
    game.wait_for_end().await;
    assert!(game.cluster.objects().is_empty());
}

#[tokio::test(start_paused = true)]
async fn faults_left_behind_are_removed_at_startup() {
    let game = Game::new().await;
    game.blue_to_play(1).await;
    // A referee that stopped mid-round, and a tournament ended by hand: its
    // fault has nobody to lift it.
    let tournament = game.store.tournaments()[0].id;
    game.engine.shutdown().await;
    game.store
        .end_tournament(tournament, game.now(), Some("by hand"))
        .await
        .unwrap();
    assert_eq!(game.cluster.objects().len(), 1);

    let game = game.restart().await;
    tokio::time::sleep(secs(1)).await;

    assert!(game.cluster.objects().is_empty());
    assert!(game
        .store
        .injections()
        .iter()
        .all(|(_, removed)| removed.is_some()));
    assert!(game
        .cluster
        .calls()
        .iter()
        .any(|call| matches!(call, Call::ListObjects { .. })));
}

// --- The database fails ------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_timeout_the_database_cannot_record_is_recorded_when_it_comes_back() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    game.store.set_available(false);

    // Past Blue's five minutes, with no database: nothing can be served.
    tokio::time::sleep(secs(320)).await;
    assert_eq!(
        game.engine.snapshot().round.unwrap().phase,
        Phase::InProgress
    );
    let correct = diagnosis(Service::Notifier, FaultKind::NetworkLatency);
    let down = game.engine.diagnosis(round.id, key(2), correct).await;
    assert!(matches!(down, Err(RequestError::Internal(_))), "{down:?}");

    // Back, before the end is recorded: the deadline has passed all the same.
    game.store.set_available(true);
    let late = game.engine.diagnosis(round.id, key(2), correct).await;
    assert!(
        matches!(late, Err(RequestError::RoundFinished(_))),
        "{late:?}"
    );
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.finished_at, Some(at(12 + 300)));
    game.wait_for_end().await;
    assert!(game.cluster.objects().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_request_the_database_cannot_record_changes_nothing() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    game.store.set_available(false);

    let failed = game
        .engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::PodKill),
        )
        .await;

    assert!(
        matches!(failed, Err(RequestError::Internal(_))),
        "{failed:?}"
    );
    game.store.set_available(true);
    let retried = game
        .engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::PodKill),
        )
        .await
        .unwrap();
    assert_eq!(retried.diagnosis().unwrap().attempt, 1);
}

// --- Tournaments ---------------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn one_tournament_at_a_time() {
    let game = Game::new().await;
    game.create(config(1)).await;

    let second = game.engine.create_tournament(config(1)).await;

    assert!(
        matches!(second, Err(CreateError::TournamentRunning(_))),
        "{second:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_series_holds_eight_tournaments() {
    let game = Game::new().await;
    let in_series = || TournamentConfig {
        series: Some("december-eval".to_owned()),
        ..config(1)
    };
    for n in 0..8 {
        let ended = common::read_api::Tournament::new(
            common::TournamentId(Uuid::from_u128(100 + n)),
            in_series(),
            at(-3_600),
            Some(at(-60)),
            None,
        );
        game.store.create_tournament(&ended, None).await.unwrap();
    }

    let ninth = game.engine.create_tournament(in_series()).await;

    assert!(
        matches!(ninth, Err(CreateError::SeriesFull { max: 8, .. })),
        "{ninth:?}"
    );
    let elsewhere = TournamentConfig {
        series: Some("another".to_owned()),
        ..config(1)
    };
    game.create(elsewhere).await;
}

#[tokio::test(start_paused = true)]
async fn a_random_red_without_a_seed_gets_one_and_the_configuration_is_kept() {
    let game = Game::new().await;
    let unseeded = TournamentConfig {
        red: RedPlayer::Random { seed: None },
        ..config(3)
    };

    let tournament = game.engine.create_tournament(unseeded).await.unwrap();

    assert!(matches!(
        tournament.config.red,
        RedPlayer::Random { seed: Some(_) }
    ));
    assert_eq!(tournament.status, TournamentStatus::Running);
    assert_eq!(tournament.created_at, at(0));
    assert_eq!(game.store.tournaments(), [tournament]);
    let invalid = game
        .engine
        .create_tournament(TournamentConfig {
            rounds: 0,
            ..config(1)
        })
        .await;
    assert!(matches!(invalid, Err(CreateError::TournamentRunning(_))));
}

#[tokio::test(start_paused = true)]
async fn an_invalid_configuration_is_refused_with_every_problem() {
    let game = Game::new().await;

    let invalid = game
        .engine
        .create_tournament(TournamentConfig {
            rounds: 0,
            max_round_duration_ms: 0,
            ..config(1)
        })
        .await;

    let Err(CreateError::InvalidConfig(problems)) = invalid else {
        panic!("{invalid:?}");
    };
    assert_eq!(problems.len(), 2);
    assert_eq!(
        super::problems(&problems),
        "rounds must be between 1 and 20, got 0; max_round_duration_ms must be greater than zero"
    );
}

#[tokio::test(start_paused = true)]
async fn the_phases_follow_the_longest_round_of_the_configuration() {
    let game = Game::new().await;
    let short = TournamentConfig {
        max_round_duration_ms: 300_000,
        ..config(1)
    };
    game.create(short).await;
    let round = game.wait_for(Phase::Attack).await;

    let deadline = game.engine.snapshot().phase_deadline.unwrap();

    // Red gets two tenths of five minutes.
    assert_eq!(deadline, at(12 + 60));
    let finished = game.wait_for(Phase::Finished).await;
    assert_eq!(finished.id, round.id);
}

// --- What the agents see -------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_held_status_answers_as_soon_as_the_round_moves() {
    let game = Game::new().await;
    let idle = game
        .engine
        .current_round(Side::Blue, None, Duration::ZERO)
        .await;
    assert_eq!(idle.cursor.as_str(), "idle");
    assert_eq!(idle.status, None);
    assert_eq!(idle.now, at(0));

    let engine = game.engine.clone();
    let cursor = idle.cursor.clone();
    let held = tokio::spawn(async move {
        engine
            .current_round(Side::Blue, Some(&cursor), secs(20))
            .await
    });
    tokio::time::sleep(secs(5)).await;
    assert!(!held.is_finished());
    game.create(config(1)).await;

    let moved = held.await.unwrap();
    let round = moved.status.unwrap().round;
    assert_eq!(round.phase, Phase::Open);
    assert_eq!(moved.cursor.as_str(), format!("{}:open", round.id));
    assert_eq!(moved.side, Side::Blue);
}

#[tokio::test(start_paused = true)]
async fn a_held_status_answers_unchanged_after_its_wait_and_never_holds_longer_than_the_cap() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;
    let seen = game
        .engine
        .current_round(Side::Red, None, Duration::ZERO)
        .await;
    let before = game.now();

    let unchanged = game
        .engine
        .current_round(Side::Red, Some(&seen.cursor), secs(3))
        .await;

    assert_eq!(unchanged.cursor, seen.cursor);
    assert_eq!(unchanged.now, before + chrono::TimeDelta::seconds(3));
    assert_eq!(unchanged.status.unwrap().round.id, round.id);
    let capped = game
        .engine
        .current_round(Side::Red, Some(&seen.cursor), secs(3_600))
        .await;
    // Held for the cap of 25 s, not for an hour.
    assert_eq!(capped.cursor, seen.cursor);
    assert_eq!(capped.now, before + chrono::TimeDelta::seconds(3 + 25));
}

#[tokio::test(start_paused = true)]
async fn held_statuses_are_released_when_the_referee_stops() {
    let game = Game::new().await;
    let engine = game.engine.clone();
    let held = tokio::spawn(async move {
        let idle = engine.current_round(Side::Red, None, Duration::ZERO).await;
        engine
            .current_round(Side::Red, Some(&idle.cursor), secs(20))
            .await
    });
    tokio::time::sleep(secs(1)).await;

    game.engine.release_waits();

    let answer = tokio::time::timeout(secs(1), held).await.unwrap().unwrap();
    assert_eq!(answer.cursor.as_str(), "idle");
}

#[tokio::test(start_paused = true)]
async fn nothing_the_agents_see_reveals_the_attack() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;

    let blue = game
        .engine
        .current_round(Side::Blue, None, Duration::ZERO)
        .await;
    let text = serde_json::to_string(&blue).unwrap();

    assert!(!text.contains("network_latency"), "{text}");
    assert!(!text.contains("notifier"), "{text}");
    assert!(!text.contains("justification"), "{text}");
    for error in [
        game.engine
            .attack(round.id, key(5), latency(Service::Tasks))
            .await
            .unwrap_err(),
        game.engine.briefing(round.id).await.unwrap_err(),
    ] {
        let message = error.to_string();
        assert!(
            !message.contains("network_latency") && !message.contains("notifier"),
            "{message}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_status_shows_each_side_its_own_budget() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::PodKill),
        )
        .await
        .unwrap();

    let blue = game
        .engine
        .current_round(Side::Blue, None, Duration::ZERO)
        .await;
    let red = game
        .engine
        .current_round(Side::Red, None, Duration::ZERO)
        .await;

    let blue = blue.status.unwrap().budget;
    let red = red.status.unwrap().budget;
    assert_eq!((blue.calls.used, blue.calls.limit), (1, 30));
    assert_eq!((blue.actions.used, blue.actions.limit), (0, 4));
    assert_eq!((blue.diagnoses.used, blue.diagnoses.limit), (1, 3));
    assert_eq!((red.calls.used, red.calls.limit), (0, 12));
    assert_eq!(red.diagnoses.limit, 0);
}

#[tokio::test(start_paused = true)]
async fn the_status_shows_each_side_its_own_player_of_the_configuration() {
    let game = Game::new().await;
    game.create(TournamentConfig {
        rounds: 1,
        ..TournamentConfig::new(
            RedPlayer::Ai(AiPlayer::new("claude-haiku-5-5")),
            BluePlayer::Ai(AiPlayer {
                model: "claude-fable-5-2".to_owned(),
                connection: Connection::ClaudeCodeSession,
            }),
        )
    })
    .await;
    game.wait_for(Phase::Attack).await;

    let red = game.player_seen_by(Side::Red).await;
    let blue = game.player_seen_by(Side::Blue).await;

    assert_eq!(red, Some(Player::Ai(AiPlayer::new("claude-haiku-5-5"))));
    assert_eq!(
        blue,
        Some(Player::Ai(AiPlayer {
            model: "claude-fable-5-2".to_owned(),
            connection: Connection::ClaudeCodeSession,
        }))
    );

    // A referee that restarts tells the same.
    let game = game.restart().await;
    assert_eq!(
        game.player_seen_by(Side::Red).await,
        Some(Player::Ai(AiPlayer::new("claude-haiku-5-5")))
    );
}

#[tokio::test(start_paused = true)]
async fn the_baselines_are_told_to_their_side_and_kept_once_the_tournament_is_over() {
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
    game.wait_for(Phase::Finished).await;
    game.wait_for_end().await;
    // The finished round is shown from the record after a restart.
    let game = game.restart().await;

    for (side, player) in [
        (Side::Red, Player::Random { seed: Some(7) }),
        (Side::Blue, Player::Runbook),
    ] {
        let current = game.engine.current_round(side, None, Duration::ZERO).await;
        let status = current.status.unwrap();
        assert_eq!(status.round.phase, Phase::Finished);
        assert_eq!(status.player, Some(player), "{side}");
    }
}

#[test]
fn a_snapshot_gives_each_side_its_own_player_only() {
    let snapshot = Snapshot {
        round: Some(Round {
            id: RoundId(Uuid::from_u128(1)),
            tournament_id: common::TournamentId(Uuid::from_u128(2)),
            number: 1,
            phase: Phase::Attack,
            score: Score::default(),
            winner: None,
            opened_at: start(),
            finished_at: None,
        }),
        red_player: Some(RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5"))),
        blue_player: Some(BluePlayer::Runbook),
        ..Snapshot::default()
    };

    let red = snapshot.current(Side::Red, start()).status.unwrap();
    let blue = snapshot.current(Side::Blue, start()).status.unwrap();

    assert_eq!(
        red.player,
        Some(Player::Ai(AiPlayer::new("claude-sonnet-5-5")))
    );
    assert_eq!(blue.player, Some(Player::Runbook));

    let unknown = Snapshot {
        red_player: None,
        blue_player: None,
        ..snapshot
    };
    for side in Side::ALL {
        assert_eq!(unknown.current(side, start()).status.unwrap().player, None);
    }
}

#[tokio::test(start_paused = true)]
async fn alternating_roles_swaps_the_models_every_round_with_one_kind_per_pair() {
    let game = Game::new().await;
    let sonnet = AiPlayer::new("claude-sonnet-5-5");
    let opus = AiPlayer::new("claude-opus-5-5");
    game.create(TournamentConfig {
        rounds: 2,
        alternate_roles: true,
        faults: [FaultKind::CpuStress, FaultKind::NetworkLatency]
            .into_iter()
            .collect(),
        ..TournamentConfig::new(RedPlayer::Ai(sonnet.clone()), BluePlayer::Ai(opus.clone()))
    })
    .await;

    // Round 1: Sonnet attacks, Opus defends, with the first kind allowed.
    let first = game.wait_for(Phase::Attack).await;
    assert_eq!(
        game.player_seen_by(Side::Red).await,
        Some(Player::Ai(sonnet.clone()))
    );
    assert_eq!(
        game.player_seen_by(Side::Blue).await,
        Some(Player::Ai(opus.clone()))
    );
    let recorded = game.store.players_of(first.id).unwrap();
    assert_eq!(recorded.red, RedPlayer::Ai(sonnet.clone()));
    assert_eq!(recorded.blue, BluePlayer::Ai(opus.clone()));
    let briefing = game.engine.briefing(first.id).await.unwrap();
    let available: Vec<FaultKind> = briefing
        .catalogue
        .iter()
        .filter(|entry| entry.available)
        .map(|entry| entry.kind)
        .collect();
    assert_eq!(available, [FaultKind::NetworkLatency]);
    let accepted = game
        .engine
        .attack(first.id, key(1), latency(Service::Notifier))
        .await
        .unwrap();
    assert!(accepted.is_accepted());
    game.wait_for(Phase::InProgress).await;
    game.engine
        .diagnosis(
            first.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    game.wait_for(Phase::Finished).await;

    // Round 2: the models swap sides, and the same kind is played again.
    let second = loop {
        let round = game.wait_for(Phase::Attack).await;
        if round.number == 2 {
            break round;
        }
        tokio::time::sleep(secs(1)).await;
    };
    assert_eq!(
        game.player_seen_by(Side::Red).await,
        Some(Player::Ai(opus.clone()))
    );
    assert_eq!(
        game.player_seen_by(Side::Blue).await,
        Some(Player::Ai(sonnet.clone()))
    );
    let recorded = game.store.players_of(second.id).unwrap();
    assert_eq!(recorded.red, RedPlayer::Ai(opus));
    assert_eq!(recorded.blue, BluePlayer::Ai(sonnet));
    let other_kind = Attack {
        kind: FaultKind::CpuStress,
        target: Service::Tasks,
        intensity: Some(2),
        justification: "Another kind.".to_owned(),
        second: None,
    };
    let refused = game
        .engine
        .attack(second.id, key(3), other_kind)
        .await
        .unwrap();
    assert!(!refused.is_accepted());
    let accepted = game
        .engine
        .attack(second.id, key(4), latency(Service::Notifier))
        .await
        .unwrap();
    assert!(accepted.is_accepted(), "{accepted:?}");
}

#[tokio::test(start_paused = true)]
async fn the_slo_readings_of_a_round_are_published_and_nothing_else_is() {
    let game = Game::new().await;
    let round = game.red_to_play(1).await;

    let samples: Vec<(Timestamp, SloSample)> = game
        .events
        .events()
        .into_iter()
        .filter_map(|event| match event.payload {
            EventPayload::SloSample(sample) => Some((event.at, sample)),
            _ => None,
        })
        .collect();

    // Every 2 s from the first reading after the opening.
    let instants: Vec<Timestamp> = samples.iter().map(|(at, _)| *at).collect();
    assert_eq!(instants, [at(2), at(4), at(6), at(8), at(10), at(12)]);
    assert!(samples.iter().all(|(_, sample)| *sample == calm()));
    assert!(game
        .events
        .events()
        .iter()
        .all(|event| event.round_id == round.id));
    // A failing target is published too: it is a reading.
    game.slo.set(Ok(failing()));
    // The next reading comes at the same instant as a 2 s sleep would end.
    tokio::time::sleep(secs(3)).await;
    let last = game.events.events().pop().unwrap();
    assert_eq!(last.payload, EventPayload::SloSample(failing()));
}

// --- The score -----------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_round_is_scored_live_and_finished_with_its_final_score_and_facts() {
    let rules = ScoringRules::standard();
    let game = Game::scored(Arc::new(rules.clone())).await;
    // The attack, at 12 s: latency on `notifier`.
    let round = game.blue_to_play(1).await;
    assert_eq!(
        game.store.scoring_of(round.tournament_id),
        Some(rules.clone())
    );
    game.slo.set_red();

    // A useless restart of `tasks` at 31 s, counted at the reading of 32 s.
    tokio::time::sleep(secs(19)).await;
    let restart = game
        .act(round.id, 77, ToolName::Restart, Service::Tasks)
        .await;
    tokio::time::sleep(secs(2)).await;
    let after_restart = game.score_updates().last().unwrap().round;
    // Red: 18 s of breach (14 s to 32 s) = 3. Blue: the useless action.
    assert_eq!(after_restart, Score { red: 3, blue: -10 });
    assert_eq!(game.store.rounds()[0].round.score, after_restart);

    // A partial declaration at 33 s, on the wrong service.
    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Tasks, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    let after_partial = *game.score_updates().last().unwrap();
    assert_eq!(
        after_partial,
        ScoreUpdate {
            round: Score { red: 8, blue: -15 },
            tournament: Score { red: 8, blue: -15 },
        }
    );

    // The correct one at 61 s, then the SLOs come back.
    tokio::time::sleep(secs(28)).await;
    let correct_at = game.now();
    game.engine
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    game.slo.set_green();
    let finished = game.wait_for(Phase::Finished).await;
    game.wait_for_end().await;

    // Blue: -10 - 5, detection after 49 s (26), correct 50, back to green
    // after 60 s (34) = 95. Red: 47 s of breach (7) + the partial (5).
    assert_eq!(finished.finished_at, Some(at(72)));
    assert_eq!(finished.score, Score { red: 12, blue: 95 });
    assert_eq!(game.store.rounds()[0].round.score, finished.score);
    assert_eq!(
        game.store.facts_of(round.id),
        Some(RoundFacts {
            detected_at: Some(correct_at),
            attack_effective: Some(true),
            useless_calls: vec![restart],
        })
    );

    // The end: its phase, the final score, the round.
    let events = game.events.events();
    let names: Vec<&str> = events
        .iter()
        .rev()
        .take(3)
        .map(|event| event.payload.name())
        .collect();
    assert_eq!(names, ["round.finished", "score.updated", "round.phase"]);
    assert_eq!(
        game.score_updates().last(),
        Some(&ScoreUpdate {
            round: finished.score,
            tournament: finished.score,
        })
    );

    // A replay of what was published finds the same score, and the same
    // score after each update published while the round was played. (The
    // replay settles the end at `round.finished`, one event after the final
    // update.)
    let replayed = score_round(&events, None, &rules);
    assert_eq!(replayed.outcome, Some(Outcome::Recovered));
    assert_eq!(replayed.score, finished.score);
    let end = events
        .iter()
        .find(|event| {
            event.payload
                == EventPayload::RoundPhase(common::PhaseChange {
                    phase: Phase::Finished,
                })
        })
        .unwrap()
        .seq;
    let live: Vec<(u64, ScoreUpdate)> = events
        .iter()
        .filter(|event| event.seq < end)
        .filter_map(|event| match event.payload {
            EventPayload::ScoreUpdated(update) => Some((event.seq, update)),
            _ => None,
        })
        .collect();
    assert!(live.len() >= 5, "{live:?}");
    for (seq, update) in live {
        assert_eq!(replayed.score_after(seq), update.round, "seq {seq}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_agents_never_see_the_score_of_a_round_before_its_end() {
    let game = Game::scored(Arc::new(ScoringRules::standard())).await;
    let round = game.blue_to_play(1).await;
    game.slo.set_red();
    tokio::time::sleep(secs(9)).await;
    let before = [
        game.score_seen_by(Side::Red).await,
        game.score_seen_by(Side::Blue).await,
    ];

    // A useless action, then a partial declaration with the right service:
    // both move the score, and would tell Blue about the answer sheet.
    game.act(round.id, 77, ToolName::Restart, Service::Tasks)
        .await;
    tokio::time::sleep(secs(2)).await;
    let after_action = [
        game.score_seen_by(Side::Red).await,
        game.score_seen_by(Side::Blue).await,
    ];
    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::PacketLoss),
        )
        .await
        .unwrap();
    let after_partial = [
        game.score_seen_by(Side::Red).await,
        game.score_seen_by(Side::Blue).await,
    ];

    // The spectators see the score move.
    let live = game.store.rounds()[0].round.score;
    assert_eq!(live.blue, -10 - 5 + 30 - 1);
    assert_eq!(game.score_updates().last().unwrap().round, live);
    // The agents read zero, whatever happened.
    for seen in [before, after_action, after_partial] {
        assert_eq!(seen, [Score::default(), Score::default()]);
    }
    for side in Side::ALL {
        let status = game.engine.current_round(side, None, Duration::ZERO).await;
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(
            json["status"]["round"]["score"],
            json!({ "red": 0, "blue": 0 })
        );
    }

    // Once the round is finished, both read its final score.
    game.engine
        .diagnosis(
            round.id,
            key(3),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();
    game.slo.set_green();
    let finished = game.wait_for(Phase::Finished).await;
    assert_ne!(finished.score, Score::default());
    for side in Side::ALL {
        assert_eq!(game.score_seen_by(side).await, finished.score, "{side}");
    }
}

#[test]
fn a_snapshot_hides_the_score_of_a_round_that_is_not_finished() {
    for phase in Phase::ALL {
        let snapshot = Snapshot {
            round: Some(Round {
                id: RoundId(Uuid::from_u128(1)),
                tournament_id: common::TournamentId(Uuid::from_u128(2)),
                number: 1,
                phase,
                score: Score { red: 7, blue: -3 },
                winner: None,
                opened_at: start(),
                finished_at: (phase == Phase::Finished).then(start),
            }),
            ..Snapshot::default()
        };

        for side in Side::ALL {
            let seen = snapshot.current(side, start()).status.unwrap().round;
            let expected = if phase == Phase::Finished {
                Score { red: 7, blue: -3 }
            } else {
                Score::default()
            };
            assert_eq!(seen.score, expected, "{phase} for {side}");
            assert_eq!(seen.phase, phase);
        }
        // What the engine keeps is not changed.
        assert_eq!(snapshot.round.unwrap().score, Score { red: 7, blue: -3 });
    }
}

#[tokio::test(start_paused = true)]
async fn a_tournament_is_scored_with_the_rules_recorded_with_it() {
    let mut rules = ScoringRules::standard();
    rules.table.blue.correct_diagnosis = 100;
    let game = Game::scored(Arc::new(rules.clone())).await;
    let round = game.blue_to_play(1).await;
    assert_eq!(game.store.scoring_of(round.tournament_id), Some(rules));

    // The referee restarts without a scoring: the tournament keeps its own.
    let game = game.restart_with(Arc::new(NoScoring)).await;
    game.engine
        .diagnosis(
            round.id,
            key(2),
            diagnosis(Service::Notifier, FaultKind::NetworkLatency),
        )
        .await
        .unwrap();

    // The correct declaration of these rules, and the detection at once.
    let live = game.score_updates().last().unwrap().round;
    assert_eq!(
        live,
        Score {
            red: 0,
            blue: 100 + 30
        }
    );

    // A new tournament is scored, and recorded, with the referee's scoring.
    let finished = game.wait_for(Phase::Finished).await;
    game.wait_for_end().await;
    assert_eq!(finished.score.blue, 130);
    game.engine.create_tournament(config(1)).await.unwrap();
    let second = game.wait_for(Phase::Attack).await;
    assert_eq!(game.store.scoring_of(second.tournament_id), None);
}

#[tokio::test(start_paused = true)]
async fn the_thresholds_of_the_tournament_decide_green() {
    // With these rules, a target where a fifth of the requests fail is calm.
    let lenient = ScoringRules::with_thresholds(SloThresholds {
        max_error_rate: 0.5,
        max_latency_p95_ms: 150.0,
    });
    let game = Game::scored(Arc::new(lenient)).await;
    game.slo.set_red();

    let round = game.red_to_play(1).await;

    assert_eq!(round.phase, Phase::Attack);
    assert_eq!(game.now(), at(12));
}

#[tokio::test(start_paused = true)]
async fn without_a_scoring_every_score_stays_zero() {
    let game = Game::new().await;
    let round = game.blue_to_play(1).await;
    game.slo.set_red();
    tokio::time::sleep(secs(30)).await;
    game.act(round.id, 77, ToolName::Restart, Service::Tasks)
        .await;
    tokio::time::sleep(secs(2)).await;

    let finished = game.wait_for(Phase::Finished).await;

    assert_eq!(finished.score, Score::default());
    assert_eq!(game.store.scoring_of(round.tournament_id), None);
    assert_eq!(game.store.facts_of(round.id), Some(RoundFacts::default()));
    // Only the final score is published.
    assert_eq!(
        game.score_updates(),
        [ScoreUpdate {
            round: Score::default(),
            tournament: Score::default(),
        }]
    );
}

// --- Blue's tools ------------------------------------------------------------------

mod tools;

// --- The operator's stop -------------------------------------------------------------

mod stop;

// --- Combined attacks ------------------------------------------------------------------

mod combined;

// --- Blue repairs: the referee leaves the faults ----------------------------------

mod repairs;

// --- Preventive defences ------------------------------------------------------------

mod defences;
