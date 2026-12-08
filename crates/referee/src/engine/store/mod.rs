//! What the engine records, behind a trait.
//!
//! Every method is one atomic change or one read of the game's record:
//! [`PgGameStore`] runs it on the referee's database (a transaction when it
//! writes several rows), [`MemoryGameStore`] keeps the same record in memory
//! for the engine's tests, with the same rules where they matter (one attack
//! per round, one pending fault per round, one answer per key).
//!
//! The record is what survives a restart of the referee: the tournament and
//! its configuration, each round with its phase and when it entered it, the
//! answer sheet, the faults that may still be in the cluster, every tool call
//! and diagnosis, and the answer given to every idempotency key.

mod memory;
mod pg;

use async_trait::async_trait;
use common::agent_api::{IdempotencyKey, PastAttack};
use common::read_api::Tournament;
use common::{Attack, Event, FaultKind, Phase, Round, RoundId, Side, Timestamp, ToolCall};
use common::{ToolResult, TournamentId};
use thiserror::Error;

pub use self::memory::MemoryGameStore;
pub use self::pg::PgGameStore;
pub use crate::db::idempotency_keys::StoredAnswer;
pub use crate::db::rounds::StoredRound;
pub use crate::db::tool_calls::Used;
use crate::db::DbError;
use crate::faults::Injection;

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
/// for a correct diagnosis, the round entering `recovering` and its fault
/// removed, in one change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedCall {
    /// The round of the call.
    pub round: RoundId,
    /// The call and its verdict.
    pub call: ToolCall,
    /// What it returned; for a `declare`, with the graded diagnosis.
    pub result: Option<ToolResult>,
    /// When the round entered `recovering` and its fault was removed, for a
    /// correct diagnosis.
    pub recovering_since: Option<Timestamp>,
    /// The caller's answer.
    pub answer: KeyedAnswer,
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
    /// Records a new tournament.
    async fn create_tournament(&self, tournament: &Tournament) -> Result<(), StoreError>;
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
    /// Records a new round, in phase `open`.
    async fn open_round(&self, round: &Round) -> Result<(), StoreError>;
    /// Moves a round that is not finished to `phase`, entered at `since`.
    async fn set_phase(
        &self,
        id: RoundId,
        phase: Phase,
        since: Timestamp,
    ) -> Result<(), StoreError>;
    /// Finishes a round: its `finished_at`, `winner` and `score` are final.
    async fn finish_round(&self, round: &Round) -> Result<(), StoreError>;

    // Faults.

    /// Records a fault about to be applied, as pending.
    async fn save_injection(&self, injection: &Injection) -> Result<(), StoreError>;
    /// Records that the pending fault of `round`, if any, was removed.
    async fn injection_removed(&self, round: RoundId, at: Timestamp) -> Result<(), StoreError>;
    /// The faults that may still be in the cluster, oldest first.
    async fn pending_injections(&self) -> Result<Vec<Injection>, StoreError>;
    /// The answer sheet of a round, or `None` before the attack.
    async fn attack(&self, round: RoundId) -> Result<Option<Attack>, StoreError>;
    /// The kind of the attack of round `number` of `tournament`.
    async fn kind_of_round(
        &self,
        tournament: TournamentId,
        number: u32,
    ) -> Result<Option<FaultKind>, StoreError>;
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
