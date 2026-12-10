//! The round engine: the one owner of the running tournament and its round.
//!
//! [`Engine`] is a handle to a task that plays a tournament from its
//! creation to its end: it opens the rounds one after the other, drives the
//! state machine of [`round`](crate::round) with its inputs and with real
//! timers for the deadlines, rules on Red's attack and Blue's diagnoses,
//! removes the fault after every round, and records and publishes all of
//! it. The HTTP routes are thin calls to the handle.
//!
//! # A tournament
//!
//! `POST /api/tournaments` creates it ([`Engine::create_tournament`]): one
//! at a time, the configuration validated, the seed of a random Red drawn
//! when it has none. Then, for each of its rounds:
//!
//! 1. **Before the round.** The load generator must run (its pods, through
//!    the cluster) and, from the second round on, the sync of `arena` after
//!    the previous round must be done and the SLOs green for 60 s after it.
//!    The round is opened as soon as all hold, or the tournament stops when
//!    they do not within 3 minutes of the end of the previous round (of the
//!    creation, for the first), or at once when the sync fails. Event: none.
//! 2. **`open`.** The round is recorded and announced (`round.opened`). The
//!    SLOs are read every 2 s and published (`slo.sample`, until the round
//!    ends). Ten seconds of green readings in a row are the calm: the round
//!    moves to `attack` (`round.phase`).
//! 3. **`attack`**, Red's turn. Red reads its briefing, may observe the
//!    cluster with the observation tools ([`Engine::tool`], published as
//!    `tool.call` and `tool.result` of side `red`), and attacks
//!    ([`Engine::attack`]). A valid attack is planned, its fault stored,
//!    applied, and recorded as the answer sheet with the move to
//!    `in_progress`, in one transaction (`red.attack`, then `round.phase`).
//!    A refused attack changes nothing; Red may try again.
//! 4. **`in_progress`**, Blue's turn. Blue observes and acts with its tools
//!    ([`Engine::tool`]): each call is ruled on by the engine, then run
//!    outside it, and recorded and published when it returns (`tool.call`,
//!    `tool.result`). Each diagnosis ([`Engine::diagnosis`], or a `declare`
//!    sent to the tools) is a `declare` tool call, graded against the answer
//!    sheet (`tool.call`, `tool.result`). A correct one lifts the fault and
//!    moves the round to `recovering` (`round.phase`).
//! 5. **`recovering`.** Ten seconds of green readings in a row and the round
//!    is recovered: Blue wins (`round.phase` to `finished`, then
//!    `round.finished`).
//! 6. **A timeout** ends the round in any phase, dated at the deadline, with
//!    the outcome and the winner of the state machine (same two events).
//! 7. **Cleanup.** The fault of the round is removed
//!    ([`Injection::remove`](crate::faults::Injection), then
//!    [`remove_chaos`](crate::faults::remove_chaos) for the round), which
//!    also puts back what a deployment fault patched. Then the sync of
//!    `arena` starts ([`ArenaSync`]: an Argo CD sync,
//!    [`ArgoCdSync`](crate::argocd::ArgoCdSync)), on a task of its own, so
//!    that it holds up no request. Then the next round (1), whose green
//!    period starts once the sync is done, or the end of the tournament
//!    after its last round: `finished`, or `stopped` with the reason when it
//!    gave up. A sync that fails stops the tournament, without a retry:
//!    [`ArgoCdSync`](crate::argocd::ArgoCdSync) already tries a request the
//!    API server did not answer again, and a sync Argo CD itself failed
//!    (a manifest it cannot apply) fails the same way the next time; the
//!    next round would be played on what Blue left of this one. After the
//!    last round, or in a stopped tournament, its failure is only logged.
//!
//! # Stopping a tournament
//!
//! The operator stops the running tournament with
//! `POST /api/tournaments/{id}/stop` ([`Engine::stop_tournament`]). The
//! tournament is recorded `stopped`, with the reason
//! [`Tournament::OPERATOR_STOP_REASON`], at the instant of the stop, and no
//! other round opens; what else happens depends on where it stands:
//!
//! - **A round is played**, in any phase: it ends at once through the state
//!   machine ([`Input::Stop`](crate::round::Input::Stop)), with the outcome
//!   `stopped` and no winner, dated at the stop. It is scored like any end
//!   (no end-of-round points: see [`scoring`]), and its end, its mark of a
//!   stopped round and the end of the tournament are recorded in one change
//!   ([`GameStore::stop_round`]); then `round.phase` to `finished`,
//!   `score.updated` and `round.finished` are published, as for any end.
//!   The agents' requests get `round_finished` from then on. The round is
//!   then cleaned up like any other (its running tool calls first, then its
//!   fault, retried, then the sweep), and that is the last thing the
//!   tournament does.
//! - **Between two rounds**, while the next one waits for green: the end is
//!   recorded and the wait is over. While the fault of a finished round is
//!   being removed, the end is recorded and the cleanup goes on to its end.
//! - **After its last round**, while that round is cleaned up or the end of
//!   the tournament is recorded, there is nothing left to stop:
//!   [`StopError::Ending`].
//!
//! The answer is the tournament as recorded. A tournament that is already
//! stopped is answered as it is, so a repeated stop is harmless; a finished
//! one is [`StopError::Finished`]. Since the end is recorded before
//! anything is answered, a referee that restarts never resumes a stopped
//! tournament, and the sweep at startup removes a fault whose cleanup it
//! did not finish.
//!
//! Every round is scored ([`Scoring`], see [`scoring`]): live after each SLO
//! sample and each diagnosis (`score.updated` when the score changes), and
//! finally when it ends, before the end is published (`round.phase` to
//! `finished`, `score.updated`, `round.finished`). A tournament is scored
//! with the rules recorded with it. The agents never see the score of a
//! round before it is finished ([`Snapshot::current`]): it follows from the
//! answer sheet.
//!
//! # Time
//!
//! The deadlines are those of the state machine, from the instant each phase
//! was entered, which is stored with the phase (`rounds.phase_since`). A
//! request is ruled on with the referee's clock at the moment the engine
//! takes it: once the deadline of the phase has passed it gets
//! `round_finished`, even before the timeout is recorded. The transitions a
//! request causes are dated at that moment; a timeout is dated at its
//! deadline, however late it is noticed. A tool call allowed before the
//! deadline runs to its end, for [`settings::TOOL_TIMEOUT`] at most, and
//! keeps its answer when the round ends meanwhile; the cleanup of the round
//! waits for it before it removes the fault.
//!
//! # Restart
//!
//! The engine keeps nothing that is not in the database. At startup it
//! resumes the tournament that is running where the record says it is: a
//! round being played continues in its phase and keeps its deadline (a
//! referee that was down past it times the round out at once), a finished
//! round is cleaned up again, the attempts and the budgets are counted from
//! the record, and the idempotency keys answer as before. The faults that
//! may still be in the cluster are in the record before they are applied:
//! every one that does not belong to the round being played in
//! `in_progress` is removed at startup, and every Chaos Mesh object of the
//! referee too when no fault is being played. A tournament that cannot be
//! resumed (its configuration cannot be read, or a newer one runs) is
//! stopped with the reason, never left looking alive.
//!
//! # Failures in the middle of a round
//!
//! - **The cluster.** An attack whose fault cannot be planned or applied
//!   gets `500`, its fault is taken away, nothing is recorded and the round
//!   stays in `attack`. A correct diagnosis whose fault cannot be lifted
//!   gets `500` and is not recorded: the attempt is not used. A cleanup that
//!   cannot remove the fault tries again every 2 s; past 3 minutes the
//!   tournament stops, and the fault stays on the list the engine sweeps
//!   every 30 s until it is gone.
//! - **The database.** A request gets `500` and records nothing. A
//!   transition of the referee's own (calm, recovery, timeout) is tried
//!   again every 2 s, the round staying where it was: a deadline that
//!   passes meanwhile is still the end of the round, and requests get
//!   `round_finished` from it on. Events are published after their record
//!   is committed; one the bus cannot store is logged and lost for the
//!   spectators, never for the game.
//! - **Prometheus.** No reading is never green: the calm and the recovery
//!   wait, the round times out, and the wait before the next round stops the
//!   tournament after 3 minutes, saying the SLOs could not be read.
//!
//! The engine must be the only one: the referee runs as a single replica,
//! replaced with the `Recreate` strategy (M3-16).

mod actor;
pub mod clock;
pub mod guardrails;
pub mod rules;
pub mod scoring;
pub mod settings;
pub mod slo;
pub mod store;
pub mod sync;

use std::sync::Arc;
use std::time::Duration;

use common::agent_api::{
    paths, AttackResponse, Budget, CurrentRound, Cursor, IdempotencyKey, RedBriefing, RoundStatus,
    ToolArgs, ToolRequest, ToolResponse,
};
use common::read_api::{BluePlayer, ConfigError, RedPlayer, Tournament, TournamentConfig};
use common::{
    Attack, Diagnosis, LlmUsage, Round, RoundId, Side, Timestamp, ToolName, TournamentId,
};
use serde_json::{Map, Value};
use thiserror::Error;
use tokio::sync::{mpsc, oneshot, watch};

use self::actor::{Actor, Command, Ruled};
pub use self::clock::Clock;
pub use self::rules::Fingerprint;
pub use self::scoring::{FinalScore, NoScoring, Scoring};
pub use self::settings::Settings;
pub use self::slo::{FakeSlo, PrometheusSlo, SloError, SloHealth, SloSource, SloThresholds};
pub use self::store::{GameStore, MemoryGameStore, PgGameStore, RoundFacts, StoreError};
pub use self::sync::{ArenaSync, LogOnlySync, SyncError};
use crate::bus::EventBus;
use crate::cluster::Cluster;
use crate::faults::Catalogue;
use crate::tools::prometheus::Prometheus;

/// Everything the engine works with. External systems are traits, so that
/// tests give fakes: [`MemoryGameStore`], [`FakeCluster`](crate::cluster::FakeCluster),
/// [`FakePrometheus`](crate::tools::prometheus::FakePrometheus),
/// [`EventBus::in_memory`], [`FakeSlo`], and a [`Clock`] on Tokio's paused
/// clock.
#[derive(Clone)]
pub struct Deps {
    /// The record of the game.
    pub store: Arc<dyn GameStore>,
    /// The target application, for the faults and Blue's tools.
    pub cluster: Arc<dyn Cluster>,
    /// Prometheus, for Blue's `promql` tool: a client of its own, with the
    /// timeout of a query of Blue's, not the short one of the SLO readings.
    pub prometheus: Arc<dyn Prometheus>,
    /// The SLO series.
    pub slo: Arc<dyn SloSource>,
    /// The sync of `arena` after a round.
    pub sync: Arc<dyn ArenaSync>,
    /// The scores of a round.
    pub scoring: Arc<dyn Scoring>,
    /// Where events are published.
    pub events: EventBus,
    /// The clock of the game.
    pub clock: Clock,
    /// The tunables.
    pub settings: Settings,
    /// What green is.
    pub thresholds: SloThresholds,
    /// The fault catalogue.
    pub catalogue: Catalogue,
}

/// What the agents may see of the game, kept up to date by the engine: the
/// most recent round, the deadline of its phase, what each side used, and
/// who plays each side.
///
/// The agents are served it through [`current`](Self::current), which hides
/// the score of a round that is not finished and gives each side its own
/// player only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The most recent round, whatever its phase; `None` before the first.
    /// Its score may be the score so far.
    pub round: Option<Round>,
    /// When its phase times out; `None` once it is finished.
    pub phase_deadline: Option<Timestamp>,
    /// Red's budget in that round.
    pub red: Budget,
    /// Blue's budget in that round.
    pub blue: Budget,
    /// Who plays Red in that round: the player of its tournament's
    /// configuration. `None` when the configuration cannot be read.
    pub red_player: Option<RedPlayer>,
    /// Who plays Blue in that round.
    pub blue_player: Option<BluePlayer>,
    /// The rules of that round's tournament.
    pub rules: Option<common::read_api::Rules>,
    /// The preventive defences of that round's tournament.
    pub defences: Option<common::read_api::Defences>,
}

impl Snapshot {
    /// The cursor of `GET /agents/rounds/current`.
    #[must_use]
    pub fn cursor(&self) -> Cursor {
        rules::cursor(self.round.as_ref())
    }

    /// The answer to `GET /agents/rounds/current` for `side` at `now`.
    ///
    /// The score of a round that is not finished is zero, for both sides:
    /// the score so far follows from the answer sheet (a useless action
    /// costs Blue at once, a `partial` declaration with the right service
    /// brings the detection), so it would tell an agent what its grades do
    /// not. The score is served once the round is finished.
    ///
    /// Each side gets its own budget and its own player, never the other
    /// side's: which model plays Blue is none of Red's business, and the
    /// other way round.
    #[must_use]
    pub fn current(&self, side: Side, now: Timestamp) -> CurrentRound {
        CurrentRound {
            cursor: self.cursor(),
            side,
            now,
            status: self.round.as_ref().map(|round| RoundStatus {
                round: shown_to_agents(round),
                phase_deadline: self.phase_deadline,
                budget: match side {
                    Side::Red => self.red,
                    Side::Blue => self.blue,
                },
                player: match side {
                    Side::Red => self.red_player.clone().map(Into::into),
                    Side::Blue => self.blue_player.clone().map(Into::into),
                },
                rules: self.rules,
                defences: match side {
                    Side::Red => None,
                    Side::Blue => self.defences.filter(|defences| !defences.is_none()),
                },
            }),
        }
    }
}

/// `round` as an agent may see it: without its score until it is finished.
fn shown_to_agents(round: &Round) -> Round {
    let mut round = round.clone();
    if round.phase != common::Phase::Finished {
        round.score = common::Score::default();
    }
    round
}

/// Why an agent's request was not served. Each is one error code of the
/// agent API; none says anything about the attack.
#[derive(Debug, Error)]
pub enum RequestError {
    /// `round_not_found`.
    #[error("round {0} does not exist")]
    RoundNotFound(RoundId),
    /// `idempotency_key_reused`.
    #[error("idempotency key {0} was already used for a different request")]
    KeyReused(IdempotencyKey),
    /// `wrong_phase`.
    #[error("{0}")]
    WrongPhase(String),
    /// `round_finished`.
    #[error("{0}")]
    RoundFinished(String),
    /// `internal`: the cause is logged, never sent.
    #[error("internal server error")]
    Internal(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Why a tournament was not created.
#[derive(Debug, Error)]
pub enum CreateError {
    /// `tournament_running`.
    #[error("tournament {0} is running: a tournament can only be created once it has ended")]
    TournamentRunning(TournamentId),
    /// `tournament_running`: the tournament was stopped, and the cleanup of
    /// its last round is not over.
    #[error(
        "tournament {0} was stopped and the fault of its last round is being removed: try \
         again in a moment"
    )]
    Stopping(TournamentId),
    /// `series_full`.
    #[error("the series `{series}` already holds {max} tournaments")]
    SeriesFull {
        /// The series of the configuration.
        series: String,
        /// The most a series holds.
        max: usize,
    },
    /// `invalid_config`: every rule the configuration breaks.
    #[error("{}", problems(.0))]
    InvalidConfig(Vec<ConfigError>),
    /// `internal`: the cause is logged, never sent.
    #[error("internal server error")]
    Internal(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Why a tournament was not stopped.
#[derive(Debug, Error)]
pub enum StopError {
    /// `tournament_not_found`.
    #[error("no tournament has the id {0}")]
    NotFound(TournamentId),
    /// `tournament_not_running`: it played every round.
    #[error("tournament {0} is finished: every round was played, there is nothing to stop")]
    Finished(TournamentId),
    /// `tournament_not_running`: it played its last round and ends once
    /// that round is cleaned up.
    #[error(
        "tournament {0} has played its last round and is ending: there is nothing left to stop"
    )]
    Ending(TournamentId),
    /// `internal`: nothing was changed; the cause is logged, never sent.
    #[error("internal server error")]
    Internal(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// The rules a configuration breaks, as one message.
#[must_use]
pub fn problems(problems: &[ConfigError]) -> String {
    problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// The handle of the engine. Cheap to clone: every clone talks to the same
/// task.
#[derive(Clone)]
pub struct Engine {
    commands: mpsc::Sender<Command>,
    snapshot: watch::Receiver<Snapshot>,
    release: Arc<watch::Sender<bool>>,
    clock: Clock,
    max_wait: Duration,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("cursor", &self.snapshot.borrow().cursor())
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Restores the game from the record and starts the task: the running
    /// tournament, if any, is resumed where it stands (see the module
    /// documentation). Must be called from within a Tokio runtime.
    ///
    /// # Errors
    ///
    /// When the record cannot be read.
    pub async fn start(deps: Deps) -> Result<Self, StoreError> {
        let (commands, receiver) = mpsc::channel(64);
        let clock = deps.clock;
        let max_wait = deps.settings.max_wait;
        let mut actor = Actor::new(deps, receiver);
        actor.restore().await?;
        Ok(Self::spawn(actor, commands, clock, max_wait))
    }

    /// An engine on a record known to be empty, started without reading it:
    /// what the unit tests of the routes build their state with.
    #[cfg(test)]
    pub(crate) fn idle(deps: Deps) -> Self {
        let (commands, receiver) = mpsc::channel(64);
        let clock = deps.clock;
        let max_wait = deps.settings.max_wait;
        Self::spawn(Actor::new(deps, receiver), commands, clock, max_wait)
    }

    fn spawn(
        actor: Actor,
        commands: mpsc::Sender<Command>,
        clock: Clock,
        max_wait: Duration,
    ) -> Self {
        let snapshot = actor.snapshot_receiver();
        tokio::spawn(actor.run());
        Self {
            commands,
            snapshot,
            release: Arc::new(watch::Sender::new(false)),
            clock,
            max_wait,
        }
    }

    async fn ask<T>(&self, command: impl FnOnce(oneshot::Sender<T>) -> Command) -> Option<T> {
        let (reply, answer) = oneshot::channel();
        self.commands.send(command(reply)).await.ok()?;
        answer.await.ok()
    }

    /// Creates a tournament and starts it at once.
    ///
    /// # Errors
    ///
    /// See [`CreateError`].
    pub async fn create_tournament(
        &self,
        config: TournamentConfig,
    ) -> Result<Tournament, CreateError> {
        self.ask(|reply| Command::CreateTournament { config, reply })
            .await
            .unwrap_or_else(|| Err(CreateError::Internal(stopped())))
    }

    /// Stops the tournament `id`: see the module documentation. The answer
    /// is the tournament, `stopped`, as recorded.
    ///
    /// # Errors
    ///
    /// See [`StopError`].
    pub async fn stop_tournament(&self, id: TournamentId) -> Result<Tournament, StopError> {
        self.ask(|reply| Command::Stop {
            tournament: id,
            reply,
        })
        .await
        .unwrap_or_else(|| Err(StopError::Internal(stopped())))
    }

    /// What the engine shows now.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.borrow().clone()
    }

    /// A receiver of what the engine shows, which wakes up at every change.
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<Snapshot> {
        self.snapshot.clone()
    }

    /// The clock of the game.
    #[must_use]
    pub fn clock(&self) -> Clock {
        self.clock
    }

    /// `GET /agents/rounds/current`: the round as `side` may see it.
    ///
    /// With `after`, the cursor of an earlier answer, the answer is held
    /// until the cursor changes or `wait` has passed, `wait` being capped at
    /// [`Settings::max_wait`]; it also comes at once when the referee shuts
    /// down ([`release_waits`](Self::release_waits)).
    pub async fn current_round(
        &self,
        side: Side,
        after: Option<&Cursor>,
        wait: Duration,
    ) -> CurrentRound {
        let mut changes = self.snapshot.clone();
        let mut released = self.release.subscribe();
        let Some(after) = after else {
            return self.snapshot.borrow().current(side, self.clock.now());
        };
        let deadline = tokio::time::Instant::now() + wait.min(self.max_wait);

        loop {
            if changes.borrow_and_update().cursor() != *after || *released.borrow() {
                break;
            }
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { break },
                () = tokio::time::sleep_until(deadline) => break,
                _ = released.changed() => {}
            }
        }
        let current = changes.borrow().current(side, self.clock.now());
        current
    }

    /// Answers every held `GET /agents/rounds/current` at once, and every
    /// later one without holding it: the referee is shutting down.
    pub fn release_waits(&self) {
        self.release.send_replace(true);
    }

    /// `GET /agents/rounds/{id}/briefing`: what Red decides from, in its
    /// turn. The caller has checked that the request comes from Red.
    ///
    /// # Errors
    ///
    /// `round_not_found`, `wrong_phase`, `round_finished`, `internal`.
    pub async fn briefing(&self, round: RoundId) -> Result<RedBriefing, RequestError> {
        self.ask(|reply| Command::Briefing { round, reply })
            .await
            .unwrap_or_else(|| Err(RequestError::Internal(stopped())))
    }

    /// `POST /agents/rounds/{id}/attack`: Red's attack. The caller has
    /// checked that the request comes from Red.
    ///
    /// # Errors
    ///
    /// `round_not_found`, `idempotency_key_reused`, `wrong_phase`,
    /// `round_finished`, `internal`. A refused attack is an answer.
    pub async fn attack(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        attack: Attack,
    ) -> Result<AttackResponse, RequestError> {
        self.ask(|reply| Command::Attack {
            round,
            key,
            attack,
            reply,
        })
        .await
        .unwrap_or_else(|| Err(RequestError::Internal(stopped())))
    }

    /// `POST /agents/rounds/{id}/diagnosis`: Blue's diagnosis, a typed
    /// `declare`. The caller has checked that the request comes from Blue.
    ///
    /// # Errors
    ///
    /// See [`declare`](Self::declare).
    pub async fn diagnosis(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        diagnosis: Diagnosis,
    ) -> Result<ToolResponse, RequestError> {
        let request = Fingerprint::post(&paths::diagnosis(round), &diagnosis);
        let args = ToolArgs::Declare(diagnosis).to_args();
        self.declare(Side::Blue, round, key, request, args).await
    }

    /// A `declare` tool call by `side`, with its raw arguments: the one
    /// operation behind the diagnosis endpoint, and behind a `declare` sent
    /// to the tools endpoint (M3-09). [`tool`](Self::tool) sends a request
    /// whose tool is `declare` here, with
    /// [`tools_fingerprint`](Self::tools_fingerprint) and the request's
    /// `args`, before anything else: [`tools::execute`](crate::tools::execute)
    /// runs the ten other tools and refuses a `declare`.
    ///
    /// The guardrails of [`guardrails::rule_declare`] refuse it (an answer,
    /// recorded and published as `tool.call`), or it is graded against the
    /// answer sheet (`tool.call`, `tool.result`); a correct diagnosis lifts
    /// the fault and moves the round to `recovering` before the answer.
    ///
    /// # Errors
    ///
    /// `round_not_found`, `idempotency_key_reused`, `wrong_phase`,
    /// `round_finished`, `internal`.
    pub async fn declare(
        &self,
        side: Side,
        round: RoundId,
        key: IdempotencyKey,
        request: Fingerprint,
        args: Map<String, Value>,
    ) -> Result<ToolResponse, RequestError> {
        self.ask(|reply| Command::Declare {
            side,
            round,
            key,
            request,
            args,
            reply,
        })
        .await
        .unwrap_or_else(|| Err(RequestError::Internal(stopped())))
    }

    /// The fingerprint of a request to the tools endpoint: what its
    /// idempotency key is checked against, for a `declare` sent to
    /// [`declare`](Self::declare) as for any other tool.
    #[must_use]
    pub fn tools_fingerprint(round: RoundId, request: &ToolRequest) -> Fingerprint {
        Fingerprint::post(&paths::tools(round), request)
    }

    /// `POST /agents/rounds/{id}/tools`: one tool call of `side`, whichever
    /// side, in its own turn: Red may observe in `attack`, before it attacks
    /// (an action or a `declare` of Red is refused with `tool_not_allowed`),
    /// Blue may call its eleven tools in `in_progress`.
    ///
    /// A `declare` goes to [`declare`](Self::declare) with
    /// [`tools_fingerprint`](Self::tools_fingerprint): the one place a
    /// diagnosis is graded. Any other call is ruled on like the other
    /// requests (the round, the key, the turn) and then by the guardrails of
    /// [`guardrails::rule_tool`], in the order of the contract. A refusal is
    /// an answer, recorded and published as `tool.call`. An allowed call is
    /// recorded first, then the engine runs it with
    /// [`tools::execute`](crate::tools::execute) on a task of its own, so
    /// that a slow cluster or Prometheus holds up no other request, for
    /// [`settings::TOOL_TIMEOUT`] at most, with the instant it was allowed as
    /// its `now`; its end is recorded and published as `tool.call` and
    /// `tool.result` when it returns, and answered. A request that goes away
    /// meanwhile does not stop the call.
    ///
    /// A call allowed before the deadline of the phase keeps its answer when
    /// the round ends while it runs, and the cleanup of the round waits for
    /// it. The same request sent again while it runs gets its answer when it
    /// returns; the tool runs once.
    ///
    /// # Errors
    ///
    /// `round_not_found`, `idempotency_key_reused`, `wrong_phase`,
    /// `round_finished`, `internal`. A refused call is an answer.
    pub async fn tool(
        &self,
        side: Side,
        round: RoundId,
        key: IdempotencyKey,
        request: ToolRequest,
    ) -> Result<ToolResponse, RequestError> {
        if request.tool == ToolName::Declare {
            let fingerprint = Self::tools_fingerprint(round, &request);
            return self
                .declare(side, round, key, fingerprint, request.args)
                .await;
        }
        let ruled = self
            .ask(|reply| Command::Tool {
                side,
                round,
                key,
                request,
                reply,
            })
            .await
            .unwrap_or_else(|| Err(RequestError::Internal(stopped())))?;
        match ruled {
            Ruled::Answered(response) => Ok(response),
            Ruled::Waiting(answer) => actor::wait(answer).await,
        }
    }

    /// `POST /agents/usage`: the usage of one model call, reported by `side`
    /// with `key`, the identity of the call. The caller has checked that the
    /// record names `side`.
    ///
    /// Served in every phase, `finished` included, and for any round the
    /// record holds, played or not: a call that ended after its round still
    /// cost its tokens. The usage is recorded with the answer to the key,
    /// then published as `llm.usage`; a key sent again with the same record
    /// is answered from the record, and nothing is stored or published
    /// again.
    ///
    /// # Errors
    ///
    /// `round_not_found`, `idempotency_key_reused`, `internal`.
    pub async fn report_usage(
        &self,
        side: Side,
        key: IdempotencyKey,
        usage: LlmUsage,
    ) -> Result<(), RequestError> {
        self.ask(|reply| Command::Usage {
            side,
            key,
            usage,
            reply,
        })
        .await
        .unwrap_or_else(|| Err(RequestError::Internal(stopped())))
    }

    /// Stops the task, leaving the game as it is: the running tournament is
    /// resumed by the next start. Held requests are answered.
    pub async fn shutdown(&self) {
        self.release_waits();
        let _ = self.ask(|reply| Command::Shutdown { reply }).await;
    }
}

fn stopped() -> Box<dyn std::error::Error + Send + Sync> {
    "the round engine is stopped".into()
}

#[cfg(test)]
mod tests;
