//! The task that owns the running tournament.
//!
//! Everything that changes the game goes through it, one thing at a time:
//! the agents' requests (commands), the readings of the SLOs, and its own
//! timers (the deadline of a phase, a step to try again, the sweep of faults
//! left behind). The decisions are the pure functions of
//! [`rules`](super::rules), [`guardrails`](super::guardrails), the state
//! machine of [`round`](crate::round) and the green rule of
//! [`slo`](super::slo); this module gathers their inputs and carries their
//! outcome out, in this order: the cluster, then the record, then the
//! events and the status the agents see. Blue's tools are the exception:
//! the task rules on a call and records it, but the call runs outside it
//! (module `calls`).

mod calls;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use common::agent_api::{
    paths, side_to_move, AttackResponse, AttackVerdict, Budget, IdempotencyKey, RedBriefing,
    ToolRequest, ToolResponse,
};
use common::read_api::{RedPlayer, Tournament, TournamentConfig, TournamentStatus};
use common::{
    Attack, EventPayload, Fault, FaultKind, LlmUsage, PhaseChange, Round, RoundId, Score,
    ScoreUpdate, Side, SloSample, Timestamp, ToolCall, ToolCallId, ToolName, ToolResult,
    ToolVerdict, TournamentId,
};
use common::{DiagnosisOutcome, Phase, Service};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::types::Uuid;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

pub(super) use self::calls::{wait, Ruled};
use self::calls::{Returned, Running, RETURNED_QUEUE};
use super::guardrails::{rule_declare, Ruling};
use super::rules::{self, AttackRules, Fingerprint};
use super::scoring::Scoring;
use super::settings::round_config;
use super::slo::{GreenStreak, SloError, SloThresholds};
use super::store::{
    AcceptedAttack, KeyedAnswer, LiftedFault, RecordedCall, RecordedUsage, StoreError,
    StoredAnswer, StoredRound, Used,
};
use super::{CreateError, Deps, RequestError, Snapshot, StopError, SyncError};
use crate::cluster::{Cluster, Description, ObjectRef};
use crate::db::DbError;
use crate::faults::{self, Injection};
use crate::round::{Input, Outcome, RoundConfig, RoundState, Transition};

/// One reading of the SLOs, or why there is none.
pub(super) type Reading = Result<SloSample, SloError>;

/// The longest the engine waits for the cluster in one step. The client of
/// the cluster has its own timeout per request; this bounds a step of
/// several requests, during which the engine serves nobody.
const CLUSTER_STEP_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest a read for Red's briefing may take: it is information, and a
/// cluster that does not answer must not eat Red's turn.
const BRIEFING_READ_TIMEOUT: Duration = Duration::from_secs(2);

/// What the handle asks the task.
pub(super) enum Command {
    CreateTournament {
        config: TournamentConfig,
        reply: oneshot::Sender<Result<Tournament, CreateError>>,
    },
    Briefing {
        round: RoundId,
        reply: oneshot::Sender<Result<RedBriefing, RequestError>>,
    },
    Attack {
        round: RoundId,
        key: IdempotencyKey,
        attack: Attack,
        reply: oneshot::Sender<Result<AttackResponse, RequestError>>,
    },
    Declare {
        side: Side,
        round: RoundId,
        key: IdempotencyKey,
        request: Fingerprint,
        args: Map<String, Value>,
        reply: oneshot::Sender<Result<ToolResponse, RequestError>>,
    },
    /// A call to a tool other than `declare`, to rule on.
    Tool {
        side: Side,
        round: RoundId,
        key: IdempotencyKey,
        request: ToolRequest,
        reply: oneshot::Sender<Result<Ruled, RequestError>>,
    },
    Usage {
        side: Side,
        key: IdempotencyKey,
        usage: LlmUsage,
        reply: oneshot::Sender<Result<(), RequestError>>,
    },
    /// The operator stops a tournament.
    Stop {
        tournament: TournamentId,
        reply: oneshot::Sender<Result<Tournament, StopError>>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

/// The running tournament.
struct Run {
    /// As recorded: `stopped` once the operator stopped it.
    tournament: Tournament,
    round_config: RoundConfig,
    /// How its rounds are scored: with the rules recorded with it.
    scoring: Arc<dyn Scoring>,
    stage: Stage,
    /// The operator stopped it and its end is recorded: the cleanup of its
    /// round, if one is being cleaned up, is the last thing it does.
    stopped: bool,
}

/// Where the running tournament stands.
enum Stage {
    /// Before round `number`: waiting for green (between two rounds) and for
    /// the load generator.
    Waiting(Waiting),
    /// A round is played.
    Playing(LiveRound),
    /// A round is finished and its fault is being removed.
    Cleaning(Cleaning),
    /// The tournament is over; its end is being recorded.
    Ending { stop_reason: Option<String> },
}

/// How long the SLOs must stay green after an attack, with preventive
/// defences in place, for the round to end as parried.
pub(super) const PARRY_PERIOD: Duration = Duration::from_secs(60);

/// How long the rollout of the preventive defences may take before the
/// round opens.
const DEFENCES_ROLLOUT: Duration = Duration::from_secs(45);

struct Waiting {
    number: u32,
    /// Past it, the tournament stops.
    deadline: Timestamp,
    /// How long the SLOs must stay green first; `None` before the first
    /// round, whose `open` phase checks the calm itself.
    green_for: Option<Duration>,
    streak: GreenStreak,
    /// Why the round could not be opened yet, for the stop reason.
    problem: WaitProblem,
    /// The round after which the sync of `arena` runs: until it is done,
    /// no reading counts towards the green period.
    syncing: Option<RoundId>,
    /// Whether the preventive defences of the tournament were set up for
    /// this round (once `arena` is back to Git).
    defended: bool,
    /// Once defences were set up: the round does not open before, so that
    /// their rollout is over when Red attacks.
    settled_at: Option<Timestamp>,
}

/// Why the next round is not opened yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WaitProblem {
    /// No reading has come yet.
    NothingYet,
    /// The SLOs could not be read.
    NoReading(String),
    /// The SLOs were read and were not green long enough.
    NotGreen,
    /// The load generator is not running.
    LoadGeneratorDown,
    /// The cluster could not be asked about the load generator.
    Cluster(String),
    /// The sync of `arena` after the previous round is not done.
    Syncing,
}

pub(super) struct LiveRound {
    round: Round,
    state: RoundState,
    /// The answer sheet, once the attack is applied.
    attack: Option<Attack>,
    /// The faults applied to the round and not removed yet: those Blue has
    /// not named. One, or two for a combined attack, until the correct
    /// diagnoses lift them.
    injections: Vec<Injection>,
    /// The kinds of the previous round's attack.
    previous_kinds: Vec<FaultKind>,
    /// Green readings in a row, in `open` and `recovering`.
    streak: GreenStreak,
    /// What each side used, Red first.
    used: [Used; 2],
    /// Diagnoses graded.
    diagnoses: u32,
    /// The faults Blue named correctly that stay in place, in a tournament
    /// whose referee does not lift faults: `true` for the second fault of a
    /// combined attack. They are no longer on the answer sheet.
    named: Vec<bool>,
}

struct Cleaning {
    round: Round,
    injections: Vec<Injection>,
    started_at: Timestamp,
    next_attempt: Timestamp,
}

/// The sweep of faults that were not removed when they should have been.
struct Sweep {
    needed: bool,
    next: Timestamp,
    /// Also delete every Chaos Mesh object of the referee, of any round:
    /// once, at startup, when no fault is being played.
    everywhere: bool,
    /// Sweeps in a row that left something behind: the first is a warning,
    /// the next ones are not repeated at that level.
    failures: u32,
}

const fn index(side: Side) -> usize {
    match side {
        Side::Red => 0,
        Side::Blue => 1,
    }
}

fn internal(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> RequestError {
    RequestError::Internal(error.into())
}

pub(super) struct Actor {
    deps: Deps,
    commands: mpsc::Receiver<Command>,
    readings: mpsc::Receiver<Reading>,
    readings_tx: mpsc::Sender<Reading>,
    snapshot: watch::Sender<Snapshot>,
    run: Option<Run>,
    shown: Snapshot,
    sampler: Option<JoinHandle<()>>,
    not_before: Option<Timestamp>,
    sweep: Sweep,
    last_sample: Option<SloSample>,
    /// The tool calls that run, by side and idempotency key.
    calls: HashMap<(Side, IdempotencyKey), Running>,
    /// What the tool calls gave once they ran.
    returned: mpsc::Receiver<Returned>,
    returned_tx: mpsc::Sender<Returned>,
    /// How the syncs of `arena` ended.
    synced: mpsc::Receiver<Synced>,
    synced_tx: mpsc::Sender<Synced>,
}

/// How the sync of `arena` after a round ended.
struct Synced {
    round: RoundId,
    result: Result<(), SyncError>,
}

/// Why the end of a round was not recorded. Nothing was.
#[derive(Debug, thiserror::Error)]
enum EndError {
    #[error("the timeline of the round could not be read for its final score: {0}")]
    Timeline(StoreError),
    #[error("the end of the round could not be recorded: {0}")]
    Record(StoreError),
}

/// What wakes the task up.
enum Next {
    Timer,
    Reading(Reading),
    Returned(Returned),
    Synced(Synced),
    Command(Option<Command>),
}

impl Actor {
    /// The task, on an empty game: no tournament, no round shown. The sweep
    /// of faults left behind runs at the first occasion.
    pub(super) fn new(deps: Deps, commands: mpsc::Receiver<Command>) -> Self {
        let (readings_tx, readings) = mpsc::channel(4);
        let (returned_tx, returned) = mpsc::channel(RETURNED_QUEUE);
        let (synced_tx, synced) = mpsc::channel(4);
        let now = deps.clock.now();
        Self {
            snapshot: watch::Sender::new(Snapshot::default()),
            deps,
            commands,
            readings,
            readings_tx,
            run: None,
            shown: Snapshot::default(),
            sampler: None,
            not_before: None,
            sweep: Sweep {
                needed: true,
                next: now,
                everywhere: true,
                failures: 0,
            },
            last_sample: None,
            calls: HashMap::new(),
            returned,
            returned_tx,
            synced,
            synced_tx,
        }
    }

    /// Takes the state of the record: the running tournament is resumed
    /// where it stands, and the most recent round is shown.
    pub(super) async fn restore(&mut self) -> Result<(), StoreError> {
        let now = self.deps.clock.now();
        let store = Arc::clone(&self.deps.store);
        let actor = self;

        let running = store.running_tournaments().await?;
        if let Some((newest, older)) = running.split_first() {
            for id in older {
                tracing::warn!(tournament_id = %id, "stopping a tournament left running next to a newer one");
                store
                    .end_tournament(
                        *id,
                        now,
                        Some("the referee found it running next to a newer tournament at startup"),
                    )
                    .await?;
            }
            match store.tournament(*newest).await {
                Ok(Some(tournament)) => actor.run = Some(actor.resume(tournament, now).await?),
                Ok(None) => {}
                Err(StoreError::Db(DbError::InvalidStoredValue { reason, .. })) => {
                    tracing::error!(tournament_id = %newest, %reason, "the configuration of the running tournament cannot be read");
                    store
                        .end_tournament(
                            *newest,
                            now,
                            Some("its configuration could not be read when the referee restarted"),
                        )
                        .await?;
                }
                Err(error) => return Err(error),
            }
        }

        actor.shown = match &actor.run {
            Some(Run {
                stage: Stage::Playing(_),
                ..
            }) => actor.snapshot_of_play(),
            _ => {
                let latest = store.latest_round().await?;
                let mut shown = Snapshot::default();
                if let Some(stored) = latest {
                    let config = actor.config_of(&stored.round).await;
                    shown.red = actor
                        .budget_of(&stored.round, config.as_ref(), Side::Red)
                        .await?;
                    shown.blue = actor
                        .budget_of(&stored.round, config.as_ref(), Side::Blue)
                        .await?;
                    if let Some(config) = config {
                        let players = config.players_in_round(stored.round.number);
                        shown.red_player = Some(players.red);
                        shown.blue_player = Some(players.blue);
                        shown.rules = Some(config.rules);
                        shown.defences = Some(config.defences);
                    }
                    shown.round = Some(stored.round);
                }
                shown
            }
        };
        actor.snapshot.send_replace(actor.shown.clone());
        Ok(())
    }

    /// The configuration of the tournament of a round of any tournament,
    /// for the status shown at startup; `None` when it cannot be read.
    async fn config_of(&self, round: &Round) -> Option<TournamentConfig> {
        self.deps
            .store
            .tournament(round.tournament_id)
            .await
            .ok()
            .flatten()
            .map(|tournament| tournament.config)
    }

    /// The budget `side` had in a round of any tournament, for the status
    /// shown at startup, under the configuration of its tournament (the
    /// default one when it cannot be read).
    async fn budget_of(
        &self,
        round: &Round,
        config: Option<&TournamentConfig>,
        side: Side,
    ) -> Result<Budget, StoreError> {
        let store = &self.deps.store;
        let default = TournamentConfig::default();
        let config = config.unwrap_or(&default);
        let used = store.used(round.id, side).await?;
        let diagnoses = match side {
            Side::Blue => store.diagnoses_used(round.id).await?,
            Side::Red => 0,
        };
        Ok(rules::budget(
            rules::limits(side, config, &self.deps.settings),
            used,
            diagnoses,
        ))
    }

    /// How a tournament found at startup is scored: with the rules recorded
    /// with it, or the scoring of the referee when it has none, or rules this
    /// referee cannot read.
    async fn scoring_of(&self, tournament: TournamentId) -> Result<Arc<dyn Scoring>, StoreError> {
        match self.deps.store.tournament_scoring(tournament).await {
            Ok(Some(rules)) => Ok(Arc::new(rules)),
            Ok(None) => Ok(Arc::clone(&self.deps.scoring)),
            Err(StoreError::Db(DbError::InvalidStoredValue { reason, .. })) => {
                tracing::error!(tournament_id = %tournament, %reason, "the scoring rules of the tournament cannot be read; it is scored with the current ones");
                Ok(Arc::clone(&self.deps.scoring))
            }
            Err(error) => Err(error),
        }
    }

    /// Where a running tournament found at startup stands.
    async fn resume(&self, tournament: Tournament, now: Timestamp) -> Result<Run, StoreError> {
        let store = Arc::clone(&self.deps.store);
        let scoring = self.scoring_of(tournament.id).await?;
        let config = round_config(Duration::from_millis(
            tournament.config.max_round_duration_ms,
        ));
        let pending = store.pending_injections().await?;
        let pending_of = |round: RoundId| -> Vec<Injection> {
            pending
                .iter()
                .filter(|injection| injection.round() == round)
                .cloned()
                .collect()
        };

        let stage = match store.last_round(tournament.id).await? {
            None => Stage::Waiting(Waiting {
                number: 1,
                deadline: after(now, self.deps.settings.green_timeout),
                green_for: None,
                streak: GreenStreak::default(),
                problem: WaitProblem::NothingYet,
                syncing: None,
                defended: false,
                settled_at: None,
            }),
            Some(StoredRound { round, .. }) if round.phase == Phase::Finished => {
                // The cleanup may not have run, or not to its end: it runs
                // again, every step of it can.
                Stage::Cleaning(Cleaning {
                    injections: pending_of(round.id),
                    round,
                    started_at: now,
                    next_attempt: now,
                })
            }
            Some(StoredRound { round, phase_since }) => {
                let number = round.number;
                let previous_kinds = match number {
                    1 => Vec::new(),
                    _ => store.kinds_of_round(tournament.id, number - 1).await?,
                };
                // Only a round being played in `in_progress` has faults
                // applied: those Blue has not named yet, one of a combined
                // attack when the other was lifted; and in `recovering`, those
                // of a tournament whose referee does not lift faults (none
                // are pending otherwise). Any other fault pending for it is
                // left over and goes to the sweep.
                let injections = match round.phase {
                    Phase::InProgress | Phase::Recovering => pending_of(round.id),
                    _ => Vec::new(),
                };
                let live = LiveRound {
                    attack: store.attack(round.id).await?,
                    injections,
                    previous_kinds,
                    streak: GreenStreak::default(),
                    used: [
                        store.used(round.id, Side::Red).await?,
                        store.used(round.id, Side::Blue).await?,
                    ],
                    diagnoses: store.diagnoses_used(round.id).await?,
                    named: Vec::new(),
                    state: RoundState {
                        phase: round.phase,
                        since: phase_since,
                    },
                    round,
                };
                tracing::info!(
                    tournament_id = %tournament.id,
                    round_id = %live.round.id,
                    number,
                    phase = %live.round.phase,
                    "resuming the round that was being played"
                );
                Stage::Playing(live)
            }
        };

        Ok(Run {
            tournament,
            round_config: config,
            scoring,
            stage,
            stopped: false,
        })
    }

    pub(super) fn snapshot_receiver(&self) -> watch::Receiver<Snapshot> {
        self.snapshot.subscribe()
    }

    /// Serves until the handle asks it to stop or is dropped.
    pub(super) async fn run(mut self) {
        if self.run.is_some() {
            self.start_sampler();
        }
        loop {
            let wake = self.next_wake().map(|at| self.deps.clock.instant_at(at));
            let timer = async move {
                match wake {
                    Some(instant) => tokio::time::sleep_until(instant).await,
                    None => std::future::pending::<()>().await,
                }
            };
            let next = tokio::select! {
                biased;
                () = timer => Next::Timer,
                Some(reading) = self.readings.recv() => Next::Reading(reading),
                Some(returned) = self.returned.recv() => Next::Returned(returned),
                Some(synced) = self.synced.recv() => Next::Synced(synced),
                command = self.commands.recv() => Next::Command(command),
            };
            match next {
                Next::Timer => self.on_timer().await,
                Next::Reading(reading) => self.on_reading(reading).await,
                Next::Returned(returned) => {
                    let now = self.now();
                    self.catch_up(now).await;
                    self.complete_tool(returned, now).await;
                }
                Next::Synced(synced) => self.on_synced(synced).await,
                Next::Command(Some(Command::Shutdown { reply })) => {
                    self.stop_sampler();
                    let _ = reply.send(());
                    return;
                }
                Next::Command(Some(command)) => self.on_command(command).await,
                Next::Command(None) => {
                    self.stop_sampler();
                    return;
                }
            }
        }
    }

    fn now(&self) -> Timestamp {
        self.deps.clock.now()
    }

    /// What green is for the running tournament: the thresholds of its
    /// scoring rules, so that the state machine and the score read the SLOs
    /// alike; the configured ones when it has no rules.
    fn thresholds(&self) -> SloThresholds {
        self.run
            .as_ref()
            .and_then(|run| run.scoring.rules())
            .map_or(self.deps.thresholds, |rules| rules.thresholds)
    }

    // --- Timers -----------------------------------------------------------

    fn next_wake(&self) -> Option<Timestamp> {
        let stage = self.run.as_ref().and_then(|run| match &run.stage {
            Stage::Waiting(waiting) => Some(waiting.deadline),
            Stage::Playing(live) => live.state.deadline(&run.round_config),
            Stage::Cleaning(cleaning) => Some(cleaning.next_attempt),
            Stage::Ending { .. } => Some(Timestamp::MIN_UTC),
        });
        let sweep = self.sweep.needed.then_some(self.sweep.next);
        let wake = [stage, sweep].into_iter().flatten().min()?;
        Some(
            self.not_before
                .map_or(wake, |not_before| wake.max(not_before)),
        )
    }

    /// A step failed: everything waits a little before the next attempt.
    fn retry_later(&mut self, now: Timestamp) {
        self.not_before = Some(after(now, self.deps.settings.retry_delay));
    }

    fn may_act(&self, now: Timestamp) -> bool {
        self.not_before.is_none_or(|not_before| now >= not_before)
    }

    async fn on_timer(&mut self) {
        let now = self.now();
        if !self.may_act(now) {
            return;
        }
        self.not_before = None;
        self.catch_up(now).await;

        let due = self.run.as_ref().map(|run| match &run.stage {
            Stage::Waiting(waiting) => now >= waiting.deadline,
            Stage::Playing(_) => false,
            Stage::Cleaning(cleaning) => now >= cleaning.next_attempt,
            Stage::Ending { .. } => true,
        });
        if due == Some(true) {
            match self.run.as_ref().map(|run| &run.stage) {
                Some(Stage::Waiting(_)) => self.give_up_waiting(now).await,
                Some(Stage::Cleaning(_)) => self.clean(now).await,
                Some(Stage::Ending { .. }) => self.end(now).await,
                _ => {}
            }
        }
        if self.sweep.needed && now >= self.sweep.next && self.may_act(now) {
            self.sweep(now).await;
        }
    }

    /// Times the round out if the deadline of its phase has passed: before
    /// anything else is done about the round, so that nothing is ruled on a
    /// round that is over.
    async fn catch_up(&mut self, now: Timestamp) {
        let Some(Run {
            stage: Stage::Playing(live),
            round_config,
            ..
        }) = &self.run
        else {
            return;
        };
        let expired = live
            .state
            .deadline(round_config)
            .is_some_and(|deadline| now >= deadline);
        if expired && self.may_act(now) {
            self.step(Input::Tick, now).await;
        }
    }

    // --- Readings ----------------------------------------------------------

    async fn on_reading(&mut self, reading: Reading) {
        let now = self.now();
        if let Ok(sample) = &reading {
            self.last_sample = Some(sample.clone());
        }
        self.catch_up(now).await;
        let green = self.thresholds().is_green_reading(&reading);

        match self.run.as_ref().map(|run| &run.stage) {
            Some(Stage::Playing(live)) => {
                let round = live.round.id;
                if let Ok(sample) = reading {
                    self.publish(round, now, EventPayload::SloSample(sample))
                        .await;
                    self.rescore(now).await;
                }
                self.observe_play(now, green).await;
            }
            Some(Stage::Waiting(_)) => self.observe_wait(now, green, &reading).await,
            _ => {}
        }
    }

    /// In `open`, green long enough is the calm Red waits for; in
    /// `recovering`, it is the recovery Blue waits for; in `in_progress`,
    /// with preventive defences, it is a parried attack.
    async fn observe_play(&mut self, now: Timestamp, green: bool) {
        let settings = self.deps.settings;
        let defended = self
            .run
            .as_ref()
            .is_some_and(|run| !run.tournament.config.defences.is_none());
        let Some(live) = self.live_mut() else {
            return;
        };
        let (period, input) = match live.state.phase {
            Phase::Open => (settings.calm_period, Input::CalmConfirmed),
            Phase::Recovering => (settings.recovery_period, Input::SlosGreen),
            // With preventive defences, SLOs that stay green after the attack
            // mean the defences absorbed it.
            Phase::InProgress if defended => (PARRY_PERIOD, Input::Parried),
            _ => return,
        };
        live.streak.observe(now, green);
        if live.streak.reached(now, period) && self.may_act(now) {
            self.step(input, now).await;
        }
    }

    async fn observe_wait(&mut self, now: Timestamp, green: bool, reading: &Reading) {
        let Some(Run {
            stage: Stage::Waiting(waiting),
            ..
        }) = &mut self.run
        else {
            return;
        };
        if waiting.syncing.is_some() {
            // The green period starts once `arena` is back to Git.
            waiting.streak = GreenStreak::default();
            waiting.problem = WaitProblem::Syncing;
            if now >= waiting.deadline {
                self.give_up_waiting(now).await;
            }
            return;
        }
        if !waiting.defended {
            waiting.defended = true;
            if self.set_up_defences(now).await {
                return;
            }
        }
        let Some(Run {
            stage: Stage::Waiting(waiting),
            ..
        }) = &mut self.run
        else {
            return;
        };
        waiting.streak.observe(now, green);
        let ready = waiting
            .green_for
            .is_none_or(|period| waiting.streak.reached(now, period))
            && waiting.settled_at.is_none_or(|settled| now >= settled);

        if ready {
            match self.load_generator_running().await {
                Ok(true) => {
                    if self.may_act(now) && self.open_round(now).await {
                        return;
                    }
                }
                Ok(false) => self.set_wait_problem(WaitProblem::LoadGeneratorDown),
                Err(error) => self.set_wait_problem(WaitProblem::Cluster(error)),
            }
        } else {
            self.set_wait_problem(match reading {
                Err(error) => WaitProblem::NoReading(error.to_string()),
                Ok(_) => WaitProblem::NotGreen,
            });
        }

        let expired = matches!(
            &self.run,
            Some(Run { stage: Stage::Waiting(waiting), .. }) if now >= waiting.deadline
        );
        if expired {
            self.give_up_waiting(now).await;
        }
    }

    /// Sets the preventive defences of the tournament up before the next
    /// round; `true` when it did, and the green period starts over.
    async fn set_up_defences(&mut self, now: Timestamp) -> bool {
        let Some(Run { tournament, .. }) = &self.run else {
            return false;
        };
        let defences = tournament.config.defences;
        if defences.is_none() {
            return false;
        }
        let cluster = Arc::clone(&self.deps.cluster);
        if let Err(error) = within(crate::defences::set_up(cluster.as_ref(), defences)).await {
            tracing::warn!(%error, "the preventive defences could not all be set up");
        }
        let settings = self.deps.settings;
        if let Some(Run {
            stage: Stage::Waiting(waiting),
            ..
        }) = &mut self.run
        {
            waiting.streak = GreenStreak::default();
            waiting.green_for = Some(settings.green_period);
            waiting.settled_at = Some(after(now, DEFENCES_ROLLOUT));
        }
        tracing::info!(?defences, "preventive defences set up");
        true
    }

    fn set_wait_problem(&mut self, problem: WaitProblem) {
        if let Some(Run {
            stage: Stage::Waiting(waiting),
            ..
        }) = &mut self.run
        {
            waiting.problem = problem;
        }
    }

    async fn load_generator_running(&self) -> Result<bool, String> {
        let cluster = Arc::clone(&self.deps.cluster);
        let pods = within(cluster.list_pods(None)).await?;
        Ok(rules::load_generator_running(&pods))
    }

    async fn give_up_waiting(&mut self, now: Timestamp) {
        let Some(Run {
            stage: Stage::Waiting(waiting),
            ..
        }) = &self.run
        else {
            return;
        };
        let reason = wait_failure(
            waiting.number,
            waiting.green_for,
            self.deps.settings.green_timeout,
            &waiting.problem,
        );
        tracing::warn!(number = waiting.number, %reason, "the tournament stops");
        self.end_with(now, Some(reason)).await;
    }

    // --- The round ----------------------------------------------------------

    fn live(&self) -> Option<&LiveRound> {
        match &self.run {
            Some(Run {
                stage: Stage::Playing(live),
                ..
            }) => Some(live),
            _ => None,
        }
    }

    fn live_mut(&mut self) -> Option<&mut LiveRound> {
        match &mut self.run {
            Some(Run {
                stage: Stage::Playing(live),
                ..
            }) => Some(live),
            _ => None,
        }
    }

    async fn open_round(&mut self, now: Timestamp) -> bool {
        let Some(Run {
            tournament,
            stage: Stage::Waiting(waiting),
            ..
        }) = &self.run
        else {
            return false;
        };
        let number = waiting.number;
        let tournament_id = tournament.id;
        let players = tournament.config.players_in_round(number);
        let store = Arc::clone(&self.deps.store);

        let previous_kinds = match number {
            1 => Ok(Vec::new()),
            _ => store.kinds_of_round(tournament_id, number - 1).await,
        };
        let round = Round {
            id: RoundId(Uuid::new_v4()),
            tournament_id,
            number,
            phase: Phase::Open,
            score: Score::default(),
            winner: None,
            opened_at: now,
            finished_at: None,
        };
        let opened = match previous_kinds {
            Ok(previous_kinds) => store
                .open_round(&round, &players)
                .await
                .map(|()| previous_kinds),
            Err(error) => Err(error),
        };
        let previous_kinds = match opened {
            Ok(previous_kinds) => previous_kinds,
            Err(error) => {
                tracing::error!(%error, number, "the round could not be opened; trying again");
                self.retry_later(now);
                return false;
            }
        };

        tracing::info!(
            tournament_id = %tournament_id,
            round_id = %round.id,
            number,
            red = players.red.ai().map_or("random", |ai| ai.model.as_str()),
            blue = players.blue.ai().map_or("runbook", |ai| ai.model.as_str()),
            "round opened"
        );
        let live = LiveRound {
            round: round.clone(),
            state: RoundState::open(now),
            attack: None,
            injections: Vec::new(),
            previous_kinds,
            streak: GreenStreak::default(),
            used: [Used::default(); 2],
            diagnoses: 0,
            named: Vec::new(),
        };
        if let Some(run) = &mut self.run {
            run.stage = Stage::Playing(live);
        }
        self.publish(round.id, now, EventPayload::RoundOpened(round))
            .await;
        self.show_play();
        true
    }

    /// Applies an input of the referee's own to the round: the calm, the
    /// recovery, the passing of time.
    async fn step(&mut self, input: Input, now: Timestamp) {
        let Some(Run {
            stage: Stage::Playing(live),
            round_config,
            ..
        }) = &self.run
        else {
            return;
        };
        let step = match live.state.apply(input, now, round_config) {
            Ok(step) => step,
            Err(error) => {
                tracing::warn!(%error, round_id = %live.round.id, "input refused by the state machine");
                return;
            }
        };
        let Some(transition) = step.transition else {
            return;
        };
        if transition.to == Phase::Finished {
            self.finish(transition, now).await;
        } else {
            self.enter(transition, step.state, now).await;
        }
    }

    /// Records a change of phase that does not end the round, then shows it.
    async fn enter(&mut self, transition: Transition, state: RoundState, now: Timestamp) {
        let Some(live) = self.live() else {
            return;
        };
        let round = live.round.id;
        if let Err(error) = self
            .deps
            .store
            .set_phase(round, transition.to, transition.at)
            .await
        {
            tracing::error!(%error, round_id = %round, phase = %transition.to, "the change of phase could not be recorded; trying again");
            self.retry_later(now);
            return;
        }
        if let Some(live) = self.live_mut() {
            live.state = state;
            live.round.phase = transition.to;
            live.streak = GreenStreak::default();
        }
        tracing::info!(round_id = %round, from = %transition.from, to = %transition.to, "round changed phase");
        self.publish_phase(round, transition.at, transition.to)
            .await;
        self.show_play();
    }

    /// Records the end of the round with its final score, publishes it, then
    /// starts its cleanup. A failure is tried again a little later.
    async fn finish(&mut self, transition: Transition, now: Timestamp) {
        let Some(round) = self.live().map(|live| live.round.id) else {
            return;
        };
        if let Err(error) = self.end_round(transition, now, None).await {
            tracing::error!(%error, round_id = %round, "the end of the round will be tried again");
            self.retry_later(now);
        }
    }

    /// Records the end of the round being played, with its final score, then
    /// publishes it and starts its cleanup. With `stop_reason`, the operator
    /// stopped the tournament: the round is recorded as stopped and the end
    /// of the tournament with it, in the same change.
    async fn end_round(
        &mut self,
        transition: Transition,
        now: Timestamp,
        stop_reason: Option<&str>,
    ) -> Result<(), EndError> {
        let Some(Run {
            stage: Stage::Playing(live),
            scoring,
            ..
        }) = &self.run
        else {
            return Ok(());
        };
        let outcome = transition.outcome.unwrap_or(Outcome::Recovered);
        let scoring = Arc::clone(scoring);
        let mut round = live.round.clone();
        round.phase = Phase::Finished;
        round.finished_at = Some(transition.at);
        round.winner = outcome.winner();

        // The score is final before anything is recorded or published: the
        // timeline is everything published so far, the end comes after.
        let timeline = self
            .deps
            .store
            .round_events(round.id)
            .await
            .map_err(EndError::Timeline)?;
        let final_score = scoring.final_score(&round, outcome, &timeline);
        round.score = final_score.score;

        let store = &self.deps.store;
        match stop_reason {
            None => store.finish_round(&round, &final_score.facts).await,
            Some(reason) => store.stop_round(&round, &final_score.facts, reason).await,
        }
        .map_err(EndError::Record)?;
        tracing::info!(
            round_id = %round.id,
            number = round.number,
            outcome = ?outcome,
            winner = round.winner.map(Side::as_str),
            "round finished"
        );

        let Some(run) = &mut self.run else {
            return Ok(());
        };
        if let Some(reason) = stop_reason {
            run.tournament = stopped_at(&run.tournament, transition.at, reason);
            run.stopped = true;
        }
        let injections = match std::mem::replace(
            &mut run.stage,
            Stage::Cleaning(Cleaning {
                round: round.clone(),
                injections: Vec::new(),
                started_at: now,
                next_attempt: now,
            }),
        ) {
            Stage::Playing(live) => live.injections,
            _ => Vec::new(),
        };
        if let Stage::Cleaning(cleaning) = &mut run.stage {
            cleaning.injections = injections;
        }

        self.publish_phase(round.id, transition.at, Phase::Finished)
            .await;
        self.publish_score(&round, transition.at).await;
        self.publish(
            round.id,
            transition.at,
            EventPayload::RoundFinished(round.clone()),
        )
        .await;
        self.shown.round = Some(round);
        self.shown.phase_deadline = None;
        self.send_shown();
        Ok(())
    }

    // --- The score ------------------------------------------------------------

    /// Scores the round being played from its timeline; when the score
    /// changed, records it in the round and publishes it. Called after each
    /// SLO sample and each diagnosis. A failure leaves the score as it was
    /// until the next call.
    async fn rescore(&mut self, now: Timestamp) {
        let Some(Run {
            stage: Stage::Playing(live),
            scoring,
            ..
        }) = &self.run
        else {
            return;
        };
        let scoring = Arc::clone(scoring);
        let round = live.round.clone();

        let timeline = match self.deps.store.round_events(round.id).await {
            Ok(timeline) => timeline,
            Err(error) => {
                tracing::warn!(%error, round_id = %round.id, "the timeline of the round could not be read for its score");
                return;
            }
        };
        let score = scoring.live_score(&round, &timeline);
        if score == round.score {
            return;
        }
        if let Err(error) = self.deps.store.set_score(round.id, score).await {
            tracing::warn!(%error, round_id = %round.id, "the score of the round could not be recorded");
            return;
        }
        let Some(live) = self.live_mut() else {
            return;
        };
        live.round.score = score;
        let round = live.round.clone();
        self.publish_score(&round, now).await;
    }

    /// Publishes `score.updated` for `round`, whose score is recorded: its
    /// score and the total of its tournament, this round included.
    async fn publish_score(&self, round: &Round, at: Timestamp) {
        match self.deps.store.tournament_score(round.tournament_id).await {
            Ok(tournament) => {
                let update = ScoreUpdate {
                    round: round.score,
                    tournament,
                };
                self.publish(round.id, at, EventPayload::ScoreUpdated(update))
                    .await;
            }
            Err(error) => {
                tracing::warn!(%error, round_id = %round.id, "the score of the tournament could not be read; no score update is published");
            }
        }
    }

    // --- Cleanup ------------------------------------------------------------

    /// Removes the fault of the finished round, then goes on to the next
    /// round, or ends the tournament after its last one.
    async fn clean(&mut self, now: Timestamp) {
        // The tool calls of the round that still run go first: the removal
        // of the fault is the last change the round makes to the cluster.
        if self.postpone_cleanup(now) {
            return;
        }
        let Some(Run {
            tournament,
            stage: Stage::Cleaning(cleaning),
            stopped,
            ..
        }) = &self.run
        else {
            return;
        };
        let round = cleaning.round.clone();
        let started_at = cleaning.started_at;
        let last = round.number >= tournament.config.rounds;
        let stopped = *stopped;
        let cluster = Arc::clone(&self.deps.cluster);

        let removed = match remove_faults(cluster.as_ref(), round.id, &cleaning.injections).await {
            Ok(()) => self
                .deps
                .store
                .injection_removed(round.id, now)
                .await
                .map_err(|error| error.to_string()),
            Err(error) => Err(error),
        };

        match removed {
            Ok(()) => {
                self.start_sync(round.id);
                tracing::info!(round_id = %round.id, "round cleaned up");
                if stopped {
                    // Its end is recorded: the stopped tournament is over.
                    self.close();
                    return;
                }
                let settings = self.deps.settings;
                if let Some(run) = &mut self.run {
                    run.stage = if last {
                        Stage::Ending { stop_reason: None }
                    } else {
                        Stage::Waiting(Waiting {
                            number: round.number + 1,
                            deadline: after(started_at, settings.green_timeout),
                            green_for: Some(settings.green_period),
                            streak: GreenStreak::default(),
                            problem: WaitProblem::NothingYet,
                            syncing: Some(round.id),
                            defended: false,
                            settled_at: None,
                        })
                    };
                }
                if last {
                    self.end(now).await;
                }
            }
            Err(error) => {
                tracing::error!(%error, round_id = %round.id, "the fault of the round could not be removed");
                let timeout = self.deps.settings.green_timeout;
                if now >= after(started_at, timeout) && stopped {
                    // Its end is recorded already: the sweep takes over.
                    self.sweep.needed = true;
                    tracing::error!(round_id = %round.id, "the fault of the last round of the stopped tournament is left to the sweep");
                    self.close();
                } else if now >= after(started_at, timeout) {
                    self.sweep.needed = true;
                    let reason = format!(
                        "the fault of round {} could not be removed within {} s of its end: {error}",
                        round.number,
                        timeout.as_secs()
                    );
                    self.end_with(now, Some(reason)).await;
                } else if let Some(Run {
                    stage: Stage::Cleaning(cleaning),
                    ..
                }) = &mut self.run
                {
                    cleaning.next_attempt = after(now, self.deps.settings.retry_delay);
                }
            }
        }
    }

    /// Starts the sync of `arena` after `round` on a task of its own: it may
    /// take a minute, during which the engine serves the agents and keeps
    /// its deadlines. Its end comes back as [`Synced`].
    fn start_sync(&self, round: RoundId) {
        let sync = Arc::clone(&self.deps.sync);
        let synced = self.synced_tx.clone();
        tokio::spawn(async move {
            let result = sync.sync_after(round).await;
            // The engine is gone: nobody waits for the sync any more.
            let _ = synced.send(Synced { round, result }).await;
        });
    }

    /// The sync of `arena` after a round ended. Done, the green period of
    /// the next round can start; failed, the tournament stops: the next
    /// round would be played on what Blue left of the previous one.
    async fn on_synced(&mut self, Synced { round, result }: Synced) {
        let now = self.now();
        let waiting = match &mut self.run {
            Some(Run {
                stage: Stage::Waiting(waiting),
                ..
            }) if waiting.syncing == Some(round) => waiting,
            // The last round, or a stopped tournament: nothing waits for it.
            _ => {
                match result {
                    Ok(()) => tracing::info!(round_id = %round, "`arena` synced"),
                    Err(error) => {
                        tracing::error!(%error, round_id = %round, "the sync of `arena` failed");
                    }
                }
                return;
            }
        };
        match result {
            Ok(()) => {
                tracing::info!(round_id = %round, "`arena` synced; the green period starts");
                waiting.syncing = None;
                waiting.streak = GreenStreak::default();
                waiting.problem = WaitProblem::NothingYet;
            }
            Err(error) => {
                let number = waiting.number;
                let reason = format!(
                    "round {number} could not start: the sync of `arena` after round {} failed: \
                     {error}",
                    number - 1
                );
                tracing::warn!(%reason, "the tournament stops");
                self.end_with(now, Some(reason)).await;
            }
        }
    }

    /// Ends the tournament with `stop_reason`: `stopped` with one, `finished`
    /// without.
    async fn end_with(&mut self, now: Timestamp, stop_reason: Option<String>) {
        if let Some(run) = &mut self.run {
            run.stage = Stage::Ending { stop_reason };
        }
        self.end(now).await;
    }

    async fn end(&mut self, now: Timestamp) {
        let Some(Run {
            tournament,
            stage: Stage::Ending { stop_reason },
            ..
        }) = &self.run
        else {
            return;
        };
        let id = tournament.id;
        if let Err(error) = self
            .deps
            .store
            .end_tournament(id, now, stop_reason.as_deref())
            .await
        {
            tracing::error!(%error, tournament_id = %id, "the end of the tournament could not be recorded; trying again");
            self.retry_later(now);
            return;
        }
        match stop_reason {
            Some(reason) => tracing::warn!(tournament_id = %id, %reason, "tournament stopped"),
            None => tracing::info!(tournament_id = %id, "tournament finished"),
        }
        self.close();
    }

    /// The running tournament is over and its end recorded: the engine plays
    /// nothing until the next one is created.
    fn close(&mut self) {
        self.run = None;
        self.stop_sampler();
        self.send_shown();
    }

    // --- The operator's stop ------------------------------------------------------

    /// Stops the tournament `id`: see "Stopping a tournament" in the
    /// documentation of the engine. Nothing changes when it fails.
    async fn stop(&mut self, id: TournamentId, now: Timestamp) -> Result<Tournament, StopError> {
        let Some(run) = self.run.as_ref().filter(|run| run.tournament.id == id) else {
            return self.stop_recorded(id, now).await;
        };
        if run.stopped {
            return Ok(run.tournament.clone());
        }
        let last = run.tournament.config.rounds;
        match &run.stage {
            Stage::Playing(live) => {
                // The phase has not passed its deadline: `catch_up` timed the
                // round out before the command when it had, unless a failed
                // step made everything wait; the stop is then refused.
                let step = live
                    .state
                    .apply(Input::Stop, now, &run.round_config)
                    .map_err(|error| StopError::Internal(error.into()))?;
                let Some(transition) = step.transition else {
                    return Err(StopError::Internal(
                        "the state machine did not end the round".into(),
                    ));
                };
                let round = live.round.id;
                self.end_round(transition, now, Some(Tournament::OPERATOR_STOP_REASON))
                    .await
                    .map_err(|error| StopError::Internal(error.into()))?;
                tracing::warn!(tournament_id = %id, round_id = %round, "tournament stopped by the operator in the middle of a round; the round is being cleaned up");
            }
            Stage::Cleaning(cleaning) if cleaning.round.number >= last => {
                return Err(StopError::Ending(id));
            }
            Stage::Ending { .. } => return Err(StopError::Ending(id)),
            Stage::Waiting(_) | Stage::Cleaning(_) => {
                self.deps
                    .store
                    .end_tournament(id, now, Some(Tournament::OPERATOR_STOP_REASON))
                    .await
                    .map_err(|error| StopError::Internal(error.into()))?;
                tracing::warn!(tournament_id = %id, "tournament stopped by the operator between two rounds");
                let Some(run) = &mut self.run else {
                    return Err(StopError::Internal("the tournament is gone".into()));
                };
                run.tournament = stopped_at(&run.tournament, now, Tournament::OPERATOR_STOP_REASON);
                run.stopped = true;
                let tournament = run.tournament.clone();
                // Nothing to clean up while waiting for the next round; a
                // fault being removed is removed first.
                if matches!(run.stage, Stage::Waiting(_)) {
                    self.close();
                }
                return Ok(tournament);
            }
        }
        self.run
            .as_ref()
            .map(|run| run.tournament.clone())
            .ok_or_else(|| StopError::Internal("the tournament is gone".into()))
    }

    /// Stops a tournament the engine does not play: as its record says.
    async fn stop_recorded(
        &mut self,
        id: TournamentId,
        now: Timestamp,
    ) -> Result<Tournament, StopError> {
        let store = Arc::clone(&self.deps.store);
        let recorded = store
            .tournament(id)
            .await
            .map_err(|error| StopError::Internal(error.into()))?
            .ok_or(StopError::NotFound(id))?;
        match recorded.status {
            // Stopped already, by the operator or by the referee: harmless.
            TournamentStatus::Stopped => Ok(recorded),
            TournamentStatus::Finished => Err(StopError::Finished(id)),
            // Recorded as running, but nobody plays it: it ends here, and
            // the sweep removes what it may have left in the cluster.
            TournamentStatus::Running => {
                store
                    .end_tournament(id, now, Some(Tournament::OPERATOR_STOP_REASON))
                    .await
                    .map_err(|error| StopError::Internal(error.into()))?;
                tracing::warn!(tournament_id = %id, "a tournament recorded as running but not played was stopped by the operator");
                self.sweep.needed = true;
                Ok(stopped_at(&recorded, now, Tournament::OPERATOR_STOP_REASON))
            }
        }
    }

    // --- The sweep -----------------------------------------------------------

    /// Removes the faults that are still pending for no round being played:
    /// those of a failed attack whose removal failed too, of a cleanup that
    /// gave up, of a referee that stopped.
    async fn sweep(&mut self, now: Timestamp) {
        let active = self.live().and_then(|live| {
            matches!(live.state.phase, Phase::InProgress | Phase::Recovering)
                .then_some(live.round.id)
        });
        let cleaning = match &self.run {
            Some(Run {
                stage: Stage::Cleaning(cleaning),
                ..
            }) => Some(cleaning.round.id),
            _ => None,
        };
        let pending = match self.deps.store.pending_injections().await {
            Ok(pending) => pending,
            Err(error) => {
                tracing::warn!(%error, "the faults left behind could not be listed");
                self.sweep.next = after(now, self.deps.settings.sweep_interval);
                return;
            }
        };

        let cluster = Arc::clone(&self.deps.cluster);
        let mut left = false;
        // Every pending fault of a round is removed before the round's faults
        // are recorded as removed: both of a combined attack, or none.
        let mut rounds: Vec<(RoundId, Vec<Injection>)> = Vec::new();
        for injection in pending {
            let round = injection.round();
            match rounds.iter_mut().find(|(id, _)| *id == round) {
                Some((_, injections)) => injections.push(injection),
                None => rounds.push((round, vec![injection])),
            }
        }
        for (round, injections) in rounds {
            if Some(round) == active || Some(round) == cleaning {
                continue;
            }
            let removed = match remove_faults(cluster.as_ref(), round, &injections).await {
                Ok(()) => self
                    .deps
                    .store
                    .injection_removed(round, now)
                    .await
                    .map_err(|error| error.to_string()),
                Err(error) => Err(error),
            };
            match removed {
                Ok(()) => tracing::info!(round_id = %round, "a fault left behind was removed"),
                Err(error) => {
                    left = true;
                    if self.sweep.failures == 0 {
                        tracing::warn!(%error, round_id = %round, "a fault left behind could not be removed yet; trying again");
                    } else {
                        tracing::debug!(%error, round_id = %round, "a fault left behind could not be removed yet");
                    }
                }
            }
        }

        if self.sweep.everywhere && active.is_none() {
            match within(faults::remove_chaos(cluster.as_ref(), None)).await {
                Ok(0) => self.sweep.everywhere = false,
                Ok(deleted) => {
                    tracing::info!(deleted, "Chaos Mesh objects left behind were deleted");
                    self.sweep.everywhere = false;
                }
                Err(error) => {
                    left = true;
                    if self.sweep.failures == 0 {
                        tracing::warn!(%error, "the Chaos Mesh objects left behind could not be listed; trying again");
                    } else {
                        tracing::debug!(%error, "the Chaos Mesh objects left behind could not be listed");
                    }
                }
            }
        }

        self.sweep.needed = left;
        self.sweep.failures = if left { self.sweep.failures + 1 } else { 0 };
        self.sweep.next = after(now, self.deps.settings.sweep_interval);
    }

    // --- Commands --------------------------------------------------------------

    async fn on_command(&mut self, command: Command) {
        let now = self.now();
        self.catch_up(now).await;
        match command {
            Command::CreateTournament { config, reply } => {
                let _ = reply.send(self.create(config, now).await);
            }
            Command::Briefing { round, reply } => {
                let _ = reply.send(self.briefing(round, now).await);
            }
            Command::Attack {
                round,
                key,
                attack,
                reply,
            } => {
                let _ = reply.send(self.attack(round, key, attack, now).await);
            }
            Command::Declare {
                side,
                round,
                key,
                request,
                args,
                reply,
            } => {
                let _ = reply.send(self.declare(side, round, key, request, args, now).await);
            }
            Command::Tool {
                side,
                round,
                key,
                request,
                reply,
            } => {
                let _ = reply.send(self.rule_tool(side, round, key, request, now).await);
            }
            Command::Usage {
                side,
                key,
                usage,
                reply,
            } => {
                let _ = reply.send(self.usage(side, key, usage, now).await);
            }
            Command::Stop { tournament, reply } => {
                let _ = reply.send(self.stop(tournament, now).await);
            }
            Command::Shutdown { reply } => {
                let _ = reply.send(());
            }
        }
    }

    async fn create(
        &mut self,
        mut config: TournamentConfig,
        now: Timestamp,
    ) -> Result<Tournament, CreateError> {
        if let Some(run) = &self.run {
            return Err(if run.stopped {
                CreateError::Stopping(run.tournament.id)
            } else {
                CreateError::TournamentRunning(run.tournament.id)
            });
        }
        let problems = config.problems();
        if !problems.is_empty() {
            return Err(CreateError::InvalidConfig(problems));
        }
        if let Some(series) = &config.series {
            let size = self
                .deps
                .store
                .series_size(series)
                .await
                .map_err(|error| CreateError::Internal(error.into()))?;
            let max = TournamentConfig::MAX_SERIES_TOURNAMENTS;
            if size >= u64::try_from(max).unwrap_or(u64::MAX) {
                return Err(CreateError::SeriesFull {
                    series: series.clone(),
                    max,
                });
            }
        }
        if let RedPlayer::Random { seed: None } = config.red {
            config.red = RedPlayer::Random {
                seed: Some(draw_seed()),
            };
        }

        let tournament = Tournament::new(TournamentId(Uuid::new_v4()), config, now, None, None);
        // A tournament whose referee does not lift faults is scored so: a
        // fault Blue names still counts against it until Blue repairs it.
        let scoring: Arc<dyn Scoring> = match self.deps.scoring.rules() {
            Some(rules) if !tournament.config.rules.referee_repairs => {
                Arc::new(crate::scoring::ScoringRules {
                    referee_repairs: false,
                    ..rules.clone()
                })
            }
            _ => Arc::clone(&self.deps.scoring),
        };
        self.deps
            .store
            .create_tournament(&tournament, scoring.rules())
            .await
            .map_err(|error| CreateError::Internal(error.into()))?;
        tracing::info!(
            tournament_id = %tournament.id,
            rounds = tournament.config.rounds,
            "tournament created"
        );

        let settings = self.deps.settings;
        self.run = Some(Run {
            round_config: round_config(Duration::from_millis(
                tournament.config.max_round_duration_ms,
            )),
            scoring,
            stage: Stage::Waiting(Waiting {
                number: 1,
                deadline: after(now, settings.green_timeout),
                green_for: None,
                streak: GreenStreak::default(),
                problem: WaitProblem::NothingYet,
                syncing: None,
                defended: false,
                settled_at: None,
            }),
            tournament: tournament.clone(),
            stopped: false,
        });
        self.start_sampler();
        Ok(tournament)
    }

    /// Finds the round of a request: `round_not_found` when it does not
    /// exist.
    async fn locate(&self, id: RoundId) -> Result<Located, RequestError> {
        if self.live().is_some_and(|live| live.round.id == id) {
            return Ok(Located::Live);
        }
        if let Some(Run {
            stage: Stage::Cleaning(cleaning),
            ..
        }) = &self.run
        {
            if cleaning.round.id == id {
                return Ok(Located::Over(cleaning.round.number));
            }
        }
        match self.deps.store.round(id).await {
            Ok(Some(stored)) => Ok(Located::Over(stored.round.number)),
            Ok(None) => Err(RequestError::RoundNotFound(id)),
            Err(error) => Err(internal(error)),
        }
    }

    /// Checks that it is `side`'s turn in the round, on the referee's clock:
    /// `round_finished` once the round is over or its phase has passed its
    /// deadline, `wrong_phase` when the round waits for nobody or for the
    /// other side.
    fn check_turn(
        &self,
        located: &Located,
        side: Side,
        now: Timestamp,
    ) -> Result<(), RequestError> {
        let (Located::Live, Some(live), Some(run)) = (located, self.live(), &self.run) else {
            let number = match located {
                Located::Over(number) => *number,
                Located::Live => 0,
            };
            return Err(RequestError::RoundFinished(format!(
                "round {number} is finished"
            )));
        };
        let expired = live
            .state
            .deadline(&run.round_config)
            .is_none_or(|deadline| now >= deadline);
        if expired {
            return Err(RequestError::RoundFinished(format!(
                "round {} is finished: its phase `{}` has passed its deadline",
                live.round.number, live.state.phase
            )));
        }
        // When the referee does not lift faults, Blue repairs in
        // `recovering`: the faults are named and still in place.
        let repairing = side == Side::Blue
            && live.state.phase == Phase::Recovering
            && !run.tournament.config.rules.referee_repairs;
        if side_to_move(live.state.phase) != Some(side) && !repairing {
            return Err(RequestError::WrongPhase(format!(
                "the round is in phase `{}`: it is not {side}'s turn",
                live.state.phase
            )));
        }
        Ok(())
    }

    /// The stored answer to `key`, when the side already sent this request.
    async fn replay<T: DeserializeOwned>(
        &self,
        side: Side,
        key: IdempotencyKey,
        request: &Fingerprint,
    ) -> Result<Option<T>, RequestError> {
        let Some(stored) = self.deps.store.answer(side, key).await.map_err(internal)? else {
            return Ok(None);
        };
        if stored.request != request.as_str() {
            return Err(RequestError::KeyReused(key));
        }
        let body = stored
            .body
            .ok_or_else(|| internal("the stored answer has no body"))?;
        serde_json::from_value(body).map(Some).map_err(internal)
    }

    async fn briefing(
        &mut self,
        round: RoundId,
        now: Timestamp,
    ) -> Result<RedBriefing, RequestError> {
        let located = self.locate(round).await?;
        self.check_turn(&located, Side::Red, now)?;
        let (Some(run), Some(live)) = (&self.run, self.live()) else {
            return Err(internal("no round is played"));
        };

        let catalogue = AttackRules {
            catalogue: &self.deps.catalogue,
            allowed: &run.tournament.config.faults,
            previous: &live.previous_kinds,
            imposed: run.tournament.config.pair_fault(live.round.number),
            game: run.tournament.config.rules,
        }
        .entries();
        let history = self
            .deps
            .store
            .attack_history(run.tournament.id, live.round.number)
            .await
            .map_err(internal)?;
        let cluster_state = self.cluster_state().await;

        Ok(RedBriefing {
            catalogue,
            cluster_state,
            history,
            pair_rules: faults::pair_rules(&run.tournament.config.rules),
        })
    }

    async fn cluster_state(&self) -> String {
        let cluster = Arc::clone(&self.deps.cluster);
        let mut services = Vec::new();
        for service in Service::ALL {
            let deployment = ObjectRef::Deployment(service);
            let read = cluster.describe(&deployment);
            let state = match within_for(BRIEFING_READ_TIMEOUT, read).await {
                Ok(Description::Deployment { deployment, .. }) => {
                    Ok((deployment.replicas.ready, deployment.replicas.desired))
                }
                Ok(Description::Pod { .. }) => Err("not a deployment".to_owned()),
                Err(error) => Err(error),
            };
            services.push((service, state));
        }
        rules::cluster_state(&services, self.last_sample.as_ref())
    }

    async fn attack(
        &mut self,
        round: RoundId,
        key: IdempotencyKey,
        attack: Attack,
        now: Timestamp,
    ) -> Result<AttackResponse, RequestError> {
        let request = Fingerprint::post(&paths::attack(round), &attack);
        let located = self.locate(round).await?;
        if let Some(answer) = self.replay(Side::Red, key, &request).await? {
            return Ok(answer);
        }
        self.check_turn(&located, Side::Red, now)?;
        let (Some(run), Some(live)) = (&self.run, self.live()) else {
            return Err(internal("no round is played"));
        };

        let judged = AttackRules {
            catalogue: &self.deps.catalogue,
            allowed: &run.tournament.config.faults,
            previous: &live.previous_kinds,
            imposed: run.tournament.config.pair_fault(live.round.number),
            game: run.tournament.config.rules,
        }
        .judge_attack(&attack);
        let valid = match judged {
            Ok(valid) => valid,
            Err(refusal) => {
                let response = AttackResponse {
                    verdict: AttackVerdict::Refused {
                        reason: refusal.reason,
                        message: refusal.message,
                    },
                };
                let answer = keyed(Side::Red, key, round, &request, &response)?;
                self.deps
                    .store
                    .save_answer(&answer)
                    .await
                    .map_err(internal)?;
                tracing::info!(round_id = %round, reason = %refusal.reason, "attack refused");
                return Ok(response);
            }
        };

        // The state machine first: nothing is applied that it would refuse.
        let step = live
            .state
            .apply(Input::AttackApplied, now, &run.round_config)
            .map_err(internal)?;
        let cluster = Arc::clone(&self.deps.cluster);
        let longest = run.round_config.max_round_duration();

        // Every fault is planned and stored before any is applied: a fault
        // is never in the cluster without a record of how to remove it, and
        // planning the second fault reads the cluster before the first one
        // changes it.
        let mut injections = Vec::with_capacity(valid.len());
        for (index, fault) in valid.iter().enumerate() {
            let planned = faults::plan_fault(cluster.as_ref(), round, fault, index == 1, longest);
            injections.push(within(planned).await.map_err(internal)?);
        }
        self.deps
            .store
            .save_injections(&injections)
            .await
            .map_err(internal)?;
        for injection in &injections {
            if let Err(error) = within(injection.apply(cluster.as_ref())).await {
                self.undo(&injections, now).await;
                return Err(internal(error));
            }
        }

        let response = AttackResponse {
            verdict: AttackVerdict::Accepted,
        };
        let accepted = AcceptedAttack {
            round,
            attack: attack.clone(),
            at: now,
            answer: keyed(Side::Red, key, round, &request, &response)?,
        };
        if let Err(error) = self.deps.store.accept_attack(&accepted).await {
            self.undo(&injections, now).await;
            return Err(internal(error));
        }

        if let Some(live) = self.live_mut() {
            live.state = step.state;
            live.round.phase = step.state.phase;
            live.attack = Some(attack.clone());
            live.injections = injections;
            live.streak = GreenStreak::default();
        }
        tracing::info!(round_id = %round, combined = attack.is_combined(), "attack applied");
        self.publish(round, now, EventPayload::RedAttack(attack))
            .await;
        self.publish_phase(round, now, Phase::InProgress).await;
        self.show_play();
        Ok(response)
    }

    /// Takes away the faults of an attack that failed after they were saved:
    /// both of a combined attack, whichever were applied. What cannot be
    /// removed now is left to the sweep.
    async fn undo(&mut self, injections: &[Injection], now: Timestamp) {
        let Some(round) = injections.first().map(Injection::round) else {
            return;
        };
        let cluster = Arc::clone(&self.deps.cluster);
        let undone = match remove_faults(cluster.as_ref(), round, injections).await {
            Ok(()) => self
                .deps
                .store
                .injection_removed(round, now)
                .await
                .map_err(|error| error.to_string()),
            Err(error) => Err(error),
        };
        if let Err(error) = undone {
            tracing::error!(%error, round_id = %round, "a fault that failed to apply could not be removed; the sweep will");
            self.sweep.needed = true;
            self.sweep.next = after(now, self.deps.settings.retry_delay);
        }
    }

    async fn declare(
        &mut self,
        side: Side,
        round: RoundId,
        key: IdempotencyKey,
        request: Fingerprint,
        args: Map<String, Value>,
        now: Timestamp,
    ) -> Result<ToolResponse, RequestError> {
        let located = self.locate(round).await?;
        if let Some(answer) = self.replay(side, key, &request).await? {
            return Ok(answer);
        }
        self.check_turn(&located, side, now)?;
        if self
            .live()
            .is_some_and(|live| live.state.phase == Phase::Recovering)
        {
            return Err(RequestError::WrongPhase(
                "every fault is named: repair the service with your actions, there is nothing \
                 left to declare"
                    .to_owned(),
            ));
        }
        let (Some(run), Some(live)) = (&self.run, self.live()) else {
            return Err(internal("no round is played"));
        };

        let limits = rules::limits(side, &run.tournament.config, &self.deps.settings);
        let diagnoses = match side {
            Side::Blue => live.diagnoses,
            Side::Red => 0,
        };
        let mut used = live.used[index(side)];
        let before = rules::budget(limits, used, diagnoses);
        let id = ToolCallId(Uuid::new_v4());
        let ruling = rule_declare(side, before, &args);
        // Recorded, answered and published as sent, but for U+0000, which
        // the database refuses.
        let args = crate::tools::storable_args(&args);

        match ruling {
            Ruling::Refuse { reason, message } => {
                if reason != common::RefusalReason::CallBudgetExhausted {
                    used.calls += 1;
                }
                let call = ToolCall {
                    id,
                    side,
                    tool: ToolName::Declare,
                    args,
                    verdict: ToolVerdict::Refused { reason, message },
                };
                let response = ToolResponse {
                    call: call.clone(),
                    result: None,
                    budget: rules::budget(limits, used, diagnoses),
                };
                let recorded = RecordedCall {
                    round,
                    call: call.clone(),
                    result: None,
                    recovering_since: None,
                    answer: keyed(side, key, round, &request, &response)?,
                    lifted: None,
                    keeps_faults: false,
                };
                self.deps
                    .store
                    .record_call(&recorded)
                    .await
                    .map_err(internal)?;
                if let Some(live) = self.live_mut() {
                    live.used[index(side)] = used;
                }
                self.publish(round, now, EventPayload::ToolCall(call)).await;
                self.rescore(now).await;
                self.show_play();
                Ok(response)
            }
            Ruling::Grade(diagnosis) => {
                let Some(attack) = live.attack.as_ref() else {
                    return Err(internal("the round has no answer sheet"));
                };
                // Whether a correct diagnosis lifts its fault, or Blue has
                // to repair the service itself (`rules.referee_repairs`).
                let repairs = run.tournament.config.rules.referee_repairs;
                // Graded against the faults Blue has not named yet: those
                // still applied, but those named and kept in place.
                let active: Vec<Fault> = active_faults(attack, &live.injections)
                    .into_iter()
                    .filter(|fault| !live.named.contains(&(*fault != attack.first())))
                    .collect();
                let (outcome, named) = rules::grade_against(&active, &diagnosis);
                let graded = rules::graded(diagnosis, outcome, diagnoses);
                let correct = outcome == DiagnosisOutcome::Correct;
                // Whether the fault named is the second of the attack.
                let named_second =
                    named.and_then(|index| active.get(index).map(|fault| *fault != attack.first()));
                // The injection of the fault named, if it is still pending
                // and the referee lifts it.
                let lifted = named_second.filter(|_| repairs).and_then(|second| {
                    live.injections
                        .iter()
                        .position(|injection| injection.is_second() == second)
                });
                // The round recovers once no fault is left.
                let last = correct && active.len() <= 1;
                let step = if last {
                    Some(
                        live.state
                            .apply(Input::DiagnosisCorrect, now, &run.round_config)
                            .map_err(internal)?,
                    )
                } else {
                    None
                };

                // A correct diagnosis lifts its fault before anything is
                // recorded: if the cluster refuses, the attempt is not used
                // and the same request can be sent again.
                let cluster = Arc::clone(&self.deps.cluster);
                let lifting: Vec<&Injection> = match (last, lifted) {
                    // Blue repairs: the faults stay until the round ends.
                    _ if !repairs => Vec::new(),
                    // The last fault: whatever is still pending goes.
                    (true, _) => live.injections.iter().collect(),
                    (false, Some(index)) => live.injections.get(index).into_iter().collect(),
                    (false, None) => Vec::new(),
                };
                for injection in lifting {
                    within(injection.remove(cluster.as_ref()))
                        .await
                        .map_err(internal)?;
                }
                let lifted_fault = match (last, lifted) {
                    (false, Some(index)) => {
                        live.injections.get(index).map(|injection| LiftedFault {
                            second: injection.is_second(),
                            at: now,
                        })
                    }
                    _ => None,
                };
                let output = if correct && !last {
                    rules::declare_output_with_fault_left(&graded)
                } else if last && !repairs {
                    rules::declare_output_with_repair_left(&graded)
                } else {
                    rules::declare_output(&graded)
                };

                used.calls += 1;
                let call = ToolCall {
                    id,
                    side,
                    tool: ToolName::Declare,
                    args,
                    verdict: ToolVerdict::Allowed,
                };
                let result = ToolResult {
                    call_id: id,
                    output,
                    is_error: false,
                    diagnosis: Some(graded),
                };
                let response = ToolResponse {
                    call: call.clone(),
                    result: Some(result.clone()),
                    budget: rules::budget(limits, used, diagnoses + 1),
                };
                let recorded = RecordedCall {
                    round,
                    call: call.clone(),
                    result: Some(result.clone()),
                    recovering_since: last.then_some(now),
                    answer: keyed(side, key, round, &request, &response)?,
                    lifted: lifted_fault,
                    keeps_faults: !repairs,
                };
                self.deps
                    .store
                    .record_call(&recorded)
                    .await
                    .map_err(internal)?;

                if let Some(live) = self.live_mut() {
                    live.used[index(side)] = used;
                    live.diagnoses += 1;
                    if let Some(index) = lifted.filter(|_| !last) {
                        live.injections.remove(index);
                    }
                    if let Some(second) = named_second.filter(|_| !repairs) {
                        live.named.push(second);
                    }
                    if let Some(step) = step {
                        live.state = step.state;
                        live.round.phase = step.state.phase;
                        if repairs {
                            live.injections.clear();
                        }
                        live.streak = GreenStreak::default();
                    }
                }
                tracing::info!(round_id = %round, attempt = graded.attempt, outcome = %outcome, "diagnosis graded");
                self.publish(round, now, EventPayload::ToolCall(call)).await;
                self.publish(round, now, EventPayload::ToolResult(result))
                    .await;
                if last {
                    self.publish_phase(round, now, Phase::Recovering).await;
                }
                self.rescore(now).await;
                self.show_play();
                Ok(response)
            }
        }
    }

    /// The usage of one model call. Not a move of the game: no phase is
    /// checked, so a call that ended after its round is counted in it, and
    /// nothing the engine shows changes. The key is the identity of the
    /// call: the usage is recorded with its answer, once, then published.
    async fn usage(
        &self,
        side: Side,
        key: IdempotencyKey,
        usage: LlmUsage,
        now: Timestamp,
    ) -> Result<(), RequestError> {
        let round = usage.round_id;
        let request = Fingerprint::post(paths::USAGE, &usage);
        self.locate(round).await?;
        if self.answered(side, key, &request).await?.is_some() {
            return Ok(());
        }

        let recorded = RecordedUsage {
            usage: usage.clone(),
            received_at: now,
            answer: KeyedAnswer {
                side,
                key,
                round,
                answer: StoredAnswer {
                    request: request.as_str().to_owned(),
                    status: 204,
                    body: None,
                },
            },
        };
        self.deps
            .store
            .record_usage(&recorded)
            .await
            .map_err(internal)?;
        tracing::debug!(
            round_id = %round,
            side = %side,
            model = %usage.model,
            total_tokens = usage.total_tokens(),
            cost_micro_usd = usage.cost_micro_usd,
            "model call recorded"
        );
        self.publish(round, now, EventPayload::LlmUsage(usage))
            .await;
        Ok(())
    }

    /// The answer `side` got for `key`, when it already sent this request:
    /// `idempotency_key_reused` when it sent another one with it.
    async fn answered(
        &self,
        side: Side,
        key: IdempotencyKey,
        request: &Fingerprint,
    ) -> Result<Option<StoredAnswer>, RequestError> {
        let Some(stored) = self.deps.store.answer(side, key).await.map_err(internal)? else {
            return Ok(None);
        };
        if stored.request != request.as_str() {
            return Err(RequestError::KeyReused(key));
        }
        Ok(Some(stored))
    }

    // --- What is shown ------------------------------------------------------

    fn snapshot_of_play(&self) -> Snapshot {
        let (Some(run), Some(live)) = (&self.run, self.live()) else {
            return self.shown.clone();
        };
        let config = &run.tournament.config;
        let settings = &self.deps.settings;
        let players = config.players_in_round(live.round.number);
        Snapshot {
            round: Some(live.round.clone()),
            phase_deadline: live.state.deadline(&run.round_config),
            red: rules::budget(
                rules::limits(Side::Red, config, settings),
                live.used[index(Side::Red)],
                0,
            ),
            blue: rules::budget(
                rules::limits(Side::Blue, config, settings),
                live.used[index(Side::Blue)],
                live.diagnoses,
            ),
            red_player: Some(players.red),
            blue_player: Some(players.blue),
            rules: Some(config.rules),
            defences: Some(config.defences),
        }
    }

    /// Shows the round being played to the agents.
    fn show_play(&mut self) {
        self.shown = self.snapshot_of_play();
        self.send_shown();
    }

    fn send_shown(&self) {
        let shown = self.shown.clone();
        self.snapshot.send_if_modified(|current| {
            if *current == shown {
                false
            } else {
                *current = shown;
                true
            }
        });
    }

    // --- Events ---------------------------------------------------------------

    async fn publish(&self, round: RoundId, at: Timestamp, payload: EventPayload) {
        let name = payload.name();
        if let Err(error) = self.deps.events.publish(round, at, payload).await {
            tracing::error!(%error, round_id = %round, event = name, "an event of the round could not be published");
        }
    }

    async fn publish_phase(&self, round: RoundId, at: Timestamp, phase: Phase) {
        self.publish(round, at, EventPayload::RoundPhase(PhaseChange { phase }))
            .await;
    }

    // --- The sampler ------------------------------------------------------------

    fn start_sampler(&mut self) {
        self.stop_sampler();
        let slo = Arc::clone(&self.deps.slo);
        let readings = self.readings_tx.clone();
        let every = self.deps.settings.slo_poll_interval;
        self.sampler = Some(tokio::spawn(async move {
            let mut ticker = tokio::time::interval(every);
            ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                ticker.tick().await;
                let reading = slo.read().await;
                if readings.send(reading).await.is_err() {
                    return;
                }
            }
        }));
    }

    fn stop_sampler(&mut self) {
        if let Some(sampler) = self.sampler.take() {
            sampler.abort();
        }
    }
}

/// Where the round of a request is.
enum Located {
    /// It is the round being played.
    Live,
    /// It is over, or not played any more: its number.
    Over(u32),
}

/// `at` plus `duration`, or the latest instant when that is too far.
fn after(at: Timestamp, duration: Duration) -> Timestamp {
    chrono::TimeDelta::from_std(duration)
        .ok()
        .and_then(|delta| at.checked_add_signed(delta))
        .unwrap_or(Timestamp::MAX_UTC)
}

/// A cluster operation, bounded by [`CLUSTER_STEP_TIMEOUT`], with its error
/// as text.
async fn within<T, E: std::fmt::Display>(
    operation: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, String> {
    within_for(CLUSTER_STEP_TIMEOUT, operation).await
}

/// A cluster operation, bounded by `limit`, with its error as text.
async fn within_for<T, E: std::fmt::Display>(
    limit: Duration,
    operation: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, String> {
    match tokio::time::timeout(limit, operation).await {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(_) => Err(format!(
            "the cluster did not answer within {} s",
            limit.as_secs()
        )),
    }
}

/// The faults of `attack` Blue has not named yet: those whose injection is
/// still pending, the first fault being the one without `second`. When no
/// injection is known (a record from before injections were kept per
/// fault), every fault of the attack.
fn active_faults(attack: &Attack, injections: &[Injection]) -> Vec<Fault> {
    let faults = attack.faults();
    if injections.is_empty() {
        return faults;
    }
    faults
        .into_iter()
        .enumerate()
        .filter(|(index, _)| {
            injections
                .iter()
                .any(|injection| injection.is_second() == (*index == 1))
        })
        .map(|(_, fault)| fault)
        .collect()
}

/// Removes every fault of `round`: its injections (both of a combined
/// attack), then any Chaos Mesh object of the round, the safety net for an
/// object the injections do not know. Every injection is tried even when one
/// fails, so that one fault stuck in the cluster never keeps the other in;
/// the first error is returned, and the call can be made again.
async fn remove_faults(
    cluster: &dyn Cluster,
    round: RoundId,
    injections: &[Injection],
) -> Result<(), String> {
    let mut failure = None;
    for injection in injections {
        if let Err(error) = within(injection.remove(cluster)).await {
            failure.get_or_insert(error);
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    within(faults::remove_chaos(cluster, Some(round))).await?;
    Ok(())
}

/// The answer to store with the record of a request.
fn keyed(
    side: Side,
    key: IdempotencyKey,
    round: RoundId,
    request: &Fingerprint,
    response: &impl Serialize,
) -> Result<KeyedAnswer, RequestError> {
    Ok(KeyedAnswer {
        side,
        key,
        round,
        answer: StoredAnswer {
            request: request.as_str().to_owned(),
            status: 200,
            body: Some(serde_json::to_value(response).map_err(internal)?),
        },
    })
}

/// `tournament`, stopped at `at` for `reason`: what its record says once
/// its end is recorded.
fn stopped_at(tournament: &Tournament, at: Timestamp, reason: &str) -> Tournament {
    Tournament::new(
        tournament.id,
        tournament.config.clone(),
        tournament.created_at,
        Some(at),
        Some(reason.to_owned()),
    )
}

/// A seed for a random Red that was given none.
fn draw_seed() -> u32 {
    let random = Uuid::new_v4().as_u128();
    u32::try_from(random & u128::from(u32::MAX)).unwrap_or_default()
}

/// Why a tournament stops when round `number` could not start in time.
pub(super) fn wait_failure(
    number: u32,
    green_for: Option<Duration>,
    timeout: Duration,
    problem: &WaitProblem,
) -> String {
    let why = match problem {
        WaitProblem::NothingYet => "no reading of the SLOs came".to_owned(),
        WaitProblem::NoReading(error) => format!("the SLOs could not be read: {error}"),
        WaitProblem::NotGreen => match green_for {
            Some(period) => format!("the SLOs did not stay green for {} s", period.as_secs()),
            None => "the SLOs were not green".to_owned(),
        },
        WaitProblem::LoadGeneratorDown => format!(
            "the load generator (deployment `{}` in `arena`) is not running: without its \
             traffic no SLO can be green",
            rules::LOAD_GENERATOR
        ),
        WaitProblem::Cluster(error) => format!("the cluster could not be read: {error}"),
        WaitProblem::Syncing => format!(
            "the sync of `arena` after round {} was not done",
            number.saturating_sub(1)
        ),
    };
    match number {
        1 => format!(
            "round 1 could not start within {} s of the creation of the tournament: {why}",
            timeout.as_secs()
        ),
        _ => format!(
            "round {number} could not start within {} s of the end of round {}: {why}",
            timeout.as_secs(),
            number - 1
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{wait_failure, WaitProblem};

    #[test]
    fn a_stop_reason_says_which_round_could_not_start_and_why() {
        let timeout = Duration::from_secs(180);
        let green = Some(Duration::from_secs(60));

        assert_eq!(
            wait_failure(4, green, timeout, &WaitProblem::NotGreen),
            "round 4 could not start within 180 s of the end of round 3: the SLOs did not stay \
             green for 60 s"
        );
        assert_eq!(
            wait_failure(1, None, timeout, &WaitProblem::LoadGeneratorDown),
            "round 1 could not start within 180 s of the creation of the tournament: the load \
             generator (deployment `k6` in `arena`) is not running: without its traffic no SLO \
             can be green"
        );
        assert!(wait_failure(
            2,
            green,
            timeout,
            &WaitProblem::NoReading("down".to_owned())
        )
        .ends_with("the SLOs could not be read: down"));
        assert!(wait_failure(
            2,
            green,
            timeout,
            &WaitProblem::Cluster("refused".to_owned())
        )
        .ends_with("the cluster could not be read: refused"));
        assert!(wait_failure(2, green, timeout, &WaitProblem::NothingYet)
            .ends_with("no reading of the SLOs came"));
        assert_eq!(
            wait_failure(3, green, timeout, &WaitProblem::Syncing),
            "round 3 could not start within 180 s of the end of round 2: the sync of `arena` \
             after round 2 was not done"
        );
    }
}
