//! The agents' access to the referee.
//!
//! Agents never touch the cluster: everything they do is a request to the
//! referee. [`Referee`] is that access as a trait, one method per endpoint of
//! the agent API (`common::agent_api`, specified in `docs/agent-api.md`). The
//! agent loops and the baselines depend on the trait, never on HTTP:
//!
//! | Item | What it is |
//! | --- | --- |
//! | [`Referee`] | The trait: what an agent can ask the referee |
//! | [`HttpReferee`] | The real implementation, over HTTP with the side key |
//! | [`fake::FakeReferee`] | An in-memory referee for tests, scriptable, that enforces the rules |
//! | [`RefereeError`] | Why a call did not return its answer |
//! | [`wait_for_turn`] | Waits for the calling side's turn without polling in a loop |
//! | [`TextSequencer`] | Numbers the chunks of reasoning text |
//! | [`new_idempotency_key`] | Draws the key of one logical request |
//!
//! # Refusals are answers
//!
//! A tool call the referee refuses (unknown tool, budget spent, argument out
//! of bounds) and an attack it refuses come back as `Ok`, with the verdict in
//! the answer: the agent loop hands the reason to its model and goes on. An
//! `Err` means the request was not served; [`RefereeError::OutOfTurn`] is the
//! one that belongs to the game (the round ended or changed phase).
//!
//! # Doing things once
//!
//! Each of [`Referee::submit_attack`], [`Referee::call_tool`],
//! [`Referee::submit_diagnosis`] and [`Referee::report_usage`] takes an
//! [`IdempotencyKey`]. Draw one key per thing that must happen once and reuse
//! it if you send that same request again: the referee then answers what it
//! answered the first time and does nothing twice. [`HttpReferee`] relies on
//! it to retry lost requests by itself.

use std::time::Duration;

use async_trait::async_trait;
use common::agent_api::{
    AttackResponse, CurrentRound, Cursor, IdempotencyKey, RedBriefing, TextAck, TextChunk,
    ToolRequest, ToolResponse,
};
use common::{Attack, Diagnosis, LlmUsage, RoundId};

mod error;
pub mod fake;
mod http;
mod text;
mod turn;

pub use error::RefereeError;
pub use http::{HttpReferee, HttpRefereeBuilder, RetryPolicy, DEFAULT_TIMEOUT};
pub use text::TextSequencer;
pub use turn::{wait_for_turn, DEFAULT_POLL};

/// What an agent can ask the referee, for the side its key belongs to.
///
/// Every method is one endpoint of the agent API. `docs/agent-api.md` says
/// who may call it and in which phase; a call outside those rules is an
/// `Err`, never a panic.
#[async_trait]
pub trait Referee: Send + Sync {
    /// The round being played, as this side may see it:
    /// `GET /agents/rounds/current`.
    ///
    /// With `after`, the cursor of an earlier answer, the referee holds the
    /// request until the round or its phase changes, for `wait` at most, then
    /// answers with the current state whether it changed or not. Without
    /// `after` it answers at once.
    async fn current_round(
        &self,
        after: Option<&Cursor>,
        wait: Duration,
    ) -> Result<CurrentRound, RefereeError>;

    /// What Red decides from: `GET /agents/rounds/{id}/briefing`. Red only,
    /// in phase `attack`.
    async fn briefing(&self, round: RoundId) -> Result<RedBriefing, RefereeError>;

    /// Red's attack: `POST /agents/rounds/{id}/attack`. Red only, in phase
    /// `attack`. A refused attack is an `Ok` answer and Red may submit
    /// another one, with a new key.
    async fn submit_attack(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        attack: &Attack,
    ) -> Result<AttackResponse, RefereeError>;

    /// One tool call: `POST /agents/rounds/{id}/tools`. On the caller's
    /// turn. A refused call is an `Ok` answer.
    ///
    /// The request is sent as it is, whatever a model put in it: the referee
    /// is the one that records and refuses an unknown tool or malformed
    /// arguments.
    async fn call_tool(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        request: &ToolRequest,
    ) -> Result<ToolResponse, RefereeError>;

    /// Blue's diagnosis: `POST /agents/rounds/{id}/diagnosis`. Blue only, in
    /// phase `in_progress`. Same effect and same answer as a `declare` tool
    /// call with these arguments.
    async fn submit_diagnosis(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        diagnosis: &Diagnosis,
    ) -> Result<ToolResponse, RefereeError>;

    /// A chunk of reasoning text: `POST /agents/rounds/{id}/text`. In any
    /// phase but `finished`.
    ///
    /// The text is for spectators. A failure here must never stop a round:
    /// log it and go on with the next chunk.
    async fn send_text(&self, round: RoundId, chunk: &TextChunk) -> Result<TextAck, RefereeError>;

    /// The usage of one model call: `POST /agents/usage`. At any time, also
    /// after the round is finished.
    ///
    /// `key` identifies the model call. Reporting again with the same key
    /// stores nothing new, so a report can be repeated until it succeeds.
    async fn report_usage(&self, key: IdempotencyKey, usage: &LlmUsage)
        -> Result<(), RefereeError>;
}

/// Draws the key of one logical request: a random UUID.
///
/// Call it once for each tool call, diagnosis, attack or model call, and keep
/// the key for as long as that request may be sent again.
#[must_use]
pub fn new_idempotency_key() -> IdempotencyKey {
    IdempotencyKey(uuid::Uuid::new_v4())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::new_idempotency_key;

    #[test]
    fn idempotency_keys_are_distinct_random_uuids() {
        let keys: HashSet<_> = (0..100).map(|_| new_idempotency_key()).collect();

        assert_eq!(keys.len(), 100);
        assert!(keys.iter().all(|key| key.0.get_version_num() == 4));
    }
}
