//! `POST /agents/rounds/{id}/text`: a numbered chunk of an agent's reasoning,
//! for the spectators. Both sides, in any phase but `finished`.
//!
//! - **Numbering.** The side is the one of the key, and each side numbers
//!   its chunks of a round from 1. A chunk numbered above the last one
//!   accepted is appended, whatever the gap; any other is dropped and still
//!   answered `200`, so a retry is harmless without an idempotency key
//!   ([`EventBus::text_chunk`](crate::bus::EventBus::text_chunk)). The answer
//!   is the highest number accepted from the side in the round.
//! - **Limits.** `seq` from 1, a `text` that is not empty and holds at most
//!   [`MAX_CHUNK_BYTES`]: anything else is `invalid_request`. No rate limit:
//!   the bus batches the text whatever its pace.
//! - **Phases.** The round must exist (`round_not_found`) and be the round
//!   being played, before the deadline of its phase: `round_finished`
//!   otherwise, a repeat included. The status the engine shows says so
//!   without asking the engine, so text never waits behind a move of the
//!   game.
//! - **Secrecy.** The text reaches the live stream batched every 100 ms;
//!   Red's only once its round is over ([`crate::bus`]).

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use common::agent_api::{TextAck, TextChunk};
use common::{Phase, RoundId, Timestamp};

use super::{body, round_id, AgentError, Caller};
use crate::db::rounds;
use crate::engine::{RequestError, Snapshot};
use crate::state::AppState;

/// Most text one chunk holds, in bytes of UTF-8. The agents send at most
/// 2,000 characters a chunk, which is 8,000 bytes at most.
pub(crate) const MAX_CHUNK_BYTES: usize = 16 * 1024;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/rounds/{id}/text", post(text))
}

async fn text(
    State(state): State<AppState>,
    Caller(side): Caller,
    path: Result<Path<String>, PathRejection>,
    payload: Result<Bytes, BytesRejection>,
) -> Result<Json<TextAck>, AgentError> {
    let round = round_id(path)?;
    let chunk: TextChunk = body(payload, "a text chunk")?;
    check(&chunk)?;
    takes_text(&state, round).await?;
    let last_seq = state
        .events
        .text_chunk(round, side, chunk.seq, &chunk.text)
        .await
        .map_err(|error| RequestError::Internal(Box::new(error)))?;
    Ok(Json(TextAck { last_seq }))
}

/// Refuses what the contract calls an invalid chunk: a `seq` of 0, an empty
/// text, or more text than [`MAX_CHUNK_BYTES`].
fn check(chunk: &TextChunk) -> Result<(), AgentError> {
    if chunk.seq == 0 || chunk.text.is_empty() {
        return Err(AgentError::invalid(
            "a text chunk needs a `seq` from 1 and a `text` that is not empty",
        ));
    }
    if chunk.text.len() > MAX_CHUNK_BYTES {
        return Err(AgentError::invalid(format!(
            "a text chunk holds at most {MAX_CHUNK_BYTES} bytes of text; this one holds {}",
            chunk.text.len()
        )));
    }
    Ok(())
}

/// Whether `round` takes text now: `round_not_found` when it does not exist,
/// `round_finished` when it is not the round being played or its phase has
/// passed its deadline.
async fn takes_text(state: &AppState, round: RoundId) -> Result<(), RequestError> {
    let snapshot = state.engine.snapshot();
    if let Some(answer) = current_round_takes_text(&snapshot, round, state.engine.clock().now()) {
        return answer;
    }
    // Rounds are played one at a time: any other round is over, if it exists.
    match rounds::find(&state.db, round).await {
        Ok(Some(found)) => Err(RequestError::RoundFinished(format!(
            "round {} is finished",
            found.number
        ))),
        Ok(None) => Err(RequestError::RoundNotFound(round)),
        Err(error) => Err(RequestError::Internal(Box::new(error))),
    }
}

/// What the status the engine shows says of text for `round` at `now`, on
/// the engine's clock; `None` when `round` is not the round it shows.
///
/// The round takes text until the deadline of its phase, even when the
/// engine has not ended the phase yet. A round without a deadline is not
/// being played (it is finished, or its tournament stopped), as for the
/// engine.
fn current_round_takes_text(
    snapshot: &Snapshot,
    round: RoundId,
    now: Timestamp,
) -> Option<Result<(), RequestError>> {
    let current = snapshot.round.as_ref().filter(|shown| shown.id == round)?;
    if current.phase == Phase::Finished {
        return Some(Err(RequestError::RoundFinished(format!(
            "round {} is finished",
            current.number
        ))));
    }
    if snapshot
        .phase_deadline
        .is_none_or(|deadline| now >= deadline)
    {
        return Some(Err(RequestError::RoundFinished(format!(
            "round {} is finished: its phase `{}` has passed its deadline",
            current.number, current.phase
        ))));
    }
    Some(Ok(()))
}

#[cfg(test)]
mod tests;
