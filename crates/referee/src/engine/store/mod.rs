//! What the engine records, behind a trait.
//!
//! Every method is one atomic change or one read of the game's record:
//! [`PgGameStore`] runs it on the referee's database (a transaction when it
//! writes several rows), [`MemoryGameStore`] keeps the same record in memory
//! for the engine's tests, with the same rules where they matter (one attack
//! per round, one pending fault per round, one answer per key).
//!
//! The record is what survives a restart of the referee: the tournament with
//! its configuration and its scoring rules, each round with its phase, when
//! it entered it and its score, the answer sheet, the faults that may still
//! be in the cluster, every tool call and diagnosis, the usage of every model
//! call, the answer given to every idempotency key, what the scoring decided
//! about each finished round, and which round the operator stopped.

mod memory;
mod pg;

use async_trait::async_trait;
use common::agent_api::{IdempotencyKey, PastAttack};
use common::read_api::{RoundPlayers, Tournament};
use common::{Attack, Event, FaultKind, Phase, Round, RoundId, Score, Side, Timestamp, ToolCall};
use common::{LlmUsage, ToolCallId, ToolResult, TournamentId};
use thiserror::Error;

pub use self::memory::MemoryGameStore;
pub use self::pg::PgGameStore;
pub use crate::db::idempotency_keys::StoredAnswer;
pub use crate::db::rounds::StoredRound;
pub use crate::db::tool_calls::Used;
use crate::db::DbError;
use crate::faults::Injection;
use crate::scoring::ScoringRules;

/// What the scoring decided about a finished round, recorded with its end:
/// the facts the results of a tournament are built on. `docs/scoring.md`
/// defines each one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoundFacts {
    /// When the scoring counts the fault as detected: the first time Blue
    /// named the attacked service. `None` when it never did.
    pub detected_at: Option<Timestamp>,
    /// Whether the attack breached the SLOs long enough to count; `None` for
    /// a round without an attack.
    pub attack_effective: Option<bool>,
    /// Blue's allowed actions counted as useless, in the order they were
    /// made.
    pub useless_calls: Vec<ToolCallId>,
}

/// Why the record could not be read or changed. Nothing was changed.
#[derive(Debug, Error)]
pub enum StoreError {
    /// The database failed or refused the change.
    #[error(transparent)]
    Db(#[from] DbError),
    /// The change does not fit what is recorded: the round finished
    /// meanwhile, a key or a fault is already there.
    #[error("{0}")]
    Conflict(String),
    /// The store cannot be reached (the in-memory store, made unavailable by
    /// a test).
    #[error("the store is unavailable")]
    Unavailable,
}

/// The answer given to an idempotency key, to be stored with what its
/// request changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyedAnswer {
    /// The side that sent the request.
    pub side: Side,
    /// Its idempotency key.
    pub key: IdempotencyKey,
    /// The round the request was about.
    pub round: RoundId,
    /// The request and its answer.
    pub answer: StoredAnswer,
}

/// An accepted attack: the answer sheet, the round entering `in_progress`
/// at `at`, and Red's answer, in one change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedAttack {
    /// The round attacked.
    pub round: RoundId,
    /// The attack, with the intensity applied.
    pub attack: Attack,
    /// When the round entered `in_progress`.
    pub at: Timestamp,
    /// Red's answer.
    pub answer: KeyedAnswer,
}

/// A tool call the referee ruled on, with its result if it was allowed and,
/// for a correct diagnosis, the fault it lifted, or the round entering
/// `recovering` with its faults removed, in one change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedCall {
    /// The round of the call.
    pub round: RoundId,
    /// The call and its verdict.
    pub call: ToolCall,
    /// What it returned; for a `declare`, with the graded diagnosis.
    pub result: Option<ToolResult>,
    /// When the round entered `recovering` and its faults were removed, for
    /// the correct diagnosis that named its last fault.
    pub recovering_since: Option<Timestamp>,
    /// The fault a correct diagnosis lifted while another one of a combined
    /// attack stays active: recorded as removed with the call.
    pub lifted: Option<LiftedFault>,
    /// Whether the faults stay in place when the round moves to
    /// `recovering`: in a tournament whose referee does not lift faults
    /// ([`Rules::referee_repairs`](common::read_api::Rules::referee_repairs)),
    /// they are removed with the cleanup of the round, not with the call.
    pub keeps_faults: bool,
    /// The caller's answer.
    pub answer: KeyedAnswer,
}

/// One fault of a combined attack lifted by a correct diagnosis, while the
/// other one stays active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiftedFault {
    /// Whether it is the second fault of the attack.
    pub second: bool,
    /// When it was removed.
    pub at: Timestamp,
}

/// The end of a tool call that was recorded as allowed before it ran: its
/// result, or its refusal by the tool itself, and the caller's answer in
/// place of the one stored with the key when the call was allowed, in one
/// change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedCall {
    /// The round of the call.
    pub round: RoundId,
    /// The call with its final verdict: allowed, or refused from what the
    /// tool read (a pod that does not exist).
    pub call: ToolCall,
    /// What it returned; `None` when it was refused.
    pub result: Option<ToolResult>,
    /// The caller's answer.
    pub answer: KeyedAnswer,
}

/// The usage of one model call and the answer to the key it was reported
/// with, in one change: the key is the identity of the call, so the call is
/// recorded once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedUsage {
    /// The usage, as the agent reported it.
    pub usage: LlmUsage,
    /// When the referee received the report.
    pub received_at: Timestamp,
    /// The caller's answer: `204`, without a body.
    pub answer: KeyedAnswer,
}

/// The record of the game, as the engine reads and changes it.
#[async_trait]
pub trait GameStore: Send + Sync {
    // Tournaments.

    /// The tournaments that have not ended, newest first.
    async fn running_tournaments(&self) -> Result<Vec<TournamentId>, StoreError>;
    /// A tournament, or `None`.
    async fn tournament(&self, id: TournamentId) -> Result<Option<Tournament>, StoreError>;
    /// How many tournaments belong to `series`.
    async fn series_size(&self, series: &str) -> Result<u64, StoreError>;
    /// Records a new tournament, with the rules it is scored with when it
    /// has some.
    async fn create_tournament(
        &self,
        tournament: &Tournament,
        scoring: Option<&ScoringRules>,
    ) -> Result<(), StoreError>;
    /// The rules a tournament is scored with, as recorded when it was
    /// created; `None` when it has none, or does not exist.
    async fn tournament_scoring(
        &self,
        id: TournamentId,
    ) -> Result<Option<ScoringRules>, StoreError>;
    /// Ends a tournament: finished without a reason, stopped with one.
    async fn end_tournament(
        &self,
        id: TournamentId,
        at: Timestamp,
        stop_reason: Option<&str>,
    ) -> Result<(), StoreError>;

    // Rounds.

    /// The most recently opened round of any tournament.
    async fn latest_round(&self) -> Result<Option<StoredRound>, StoreError>;
    /// The round of `tournament` with the highest number.
    async fn last_round(&self, tournament: TournamentId)
        -> Result<Option<StoredRound>, StoreError>;
    /// A round, or `None`.
    async fn round(&self, id: RoundId) -> Result<Option<StoredRound>, StoreError>;
    /// Records a new round, in phase `open`, with who plays each side.
    async fn open_round(&self, round: &Round, players: &RoundPlayers) -> Result<(), StoreError>;
    /// Moves a round that is not finished to `phase`, entered at `since`.
    async fn set_phase(
        &self,
        id: RoundId,
        phase: Phase,
        since: Timestamp,
    ) -> Result<(), StoreError>;
    /// Records the score of a round that is not finished: its points so far.
    async fn set_score(&self, id: RoundId, score: Score) -> Result<(), StoreError>;
    /// The sum of the scores of the rounds of a tournament, the one being
    /// played included.
    async fn tournament_score(&self, tournament: TournamentId) -> Result<Score, StoreError>;
    /// Finishes a round: its `finished_at`, `winner` and `score` are final,
    /// and the facts of its scoring are recorded with them.
    async fn finish_round(&self, round: &Round, facts: &RoundFacts) -> Result<(), StoreError>;
    /// Stops the tournament of `round` while the round is played: the round
    /// is finished as [`finish_round`](Self::finish_round) does, marked as
    /// stopped (it has no winner), and its tournament ends at the end of the
    /// round with `reason`, in one change. A conflict when the round is
    /// finished, has a winner, or its tournament has ended.
    async fn stop_round(
        &self,
        round: &Round,
        facts: &RoundFacts,
        reason: &str,
    ) -> Result<(), StoreError>;

    // Faults.

    /// Records the faults of an attack about to be applied, as pending: one,
    /// or both of a combined attack, in one change.
    async fn save_injections(&self, injections: &[Injection]) -> Result<(), StoreError>;
    /// Records that the pending faults of `round`, if any, were removed.
    async fn injection_removed(&self, round: RoundId, at: Timestamp) -> Result<(), StoreError>;
    /// The faults that may still be in the cluster, oldest first.
    async fn pending_injections(&self) -> Result<Vec<Injection>, StoreError>;
    /// The answer sheet of a round, or `None` before the attack.
    async fn attack(&self, round: RoundId) -> Result<Option<Attack>, StoreError>;
    /// The kinds of the attack of round `number` of `tournament`: none, one,
    /// or two for a combined attack.
    async fn kinds_of_round(
        &self,
        tournament: TournamentId,
        number: u32,
    ) -> Result<Vec<FaultKind>, StoreError>;
    /// Red's attacks in the finished rounds before `before`, oldest first.
    async fn attack_history(
        &self,
        tournament: TournamentId,
        before: u32,
    ) -> Result<Vec<PastAttack>, StoreError>;
    /// Records an accepted attack; see [`AcceptedAttack`].
    async fn accept_attack(&self, accepted: &AcceptedAttack) -> Result<(), StoreError>;

    // Tool calls.

    /// What `side` has used of its calls and actions in `round`.
    async fn used(&self, round: RoundId, side: Side) -> Result<Used, StoreError>;
    /// How many diagnoses were graded in `round`.
    async fn diagnoses_used(&self, round: RoundId) -> Result<u32, StoreError>;
    /// Records a tool call; see [`RecordedCall`].
    async fn record_call(&self, recorded: &RecordedCall) -> Result<(), StoreError>;
    /// Records the end of a call recorded as allowed and without a result;
    /// see [`CompletedCall`]. A conflict when the call does not wait for its
    /// end or the key was not stored for this request.
    async fn complete_call(&self, completed: &CompletedCall) -> Result<(), StoreError>;

    // Usage.

    /// Records the usage of a model call; see [`RecordedUsage`].
    async fn record_usage(&self, recorded: &RecordedUsage) -> Result<(), StoreError>;

    // Idempotency keys.

    /// The answer `side` got for `key`, or `None`.
    async fn answer(
        &self,
        side: Side,
        key: IdempotencyKey,
    ) -> Result<Option<StoredAnswer>, StoreError>;
    /// Records an answer that changed nothing else (a refused attack).
    async fn save_answer(&self, answer: &KeyedAnswer) -> Result<(), StoreError>;

    // The timeline.

    /// Every event of a round, in stream order.
    async fn round_events(&self, round: RoundId) -> Result<Vec<Event>, StoreError>;
}
