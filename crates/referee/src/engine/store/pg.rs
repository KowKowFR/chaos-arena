//! [`GameStore`] on the referee's database.

use async_trait::async_trait;
use common::agent_api::{IdempotencyKey, PastAttack};
use common::read_api::Tournament;
use common::{
    Attack, Event, FaultKind, Phase, Round, RoundId, Side, Timestamp, ToolVerdict, TournamentId,
};
use sqlx::PgPool;

use super::{
    AcceptedAttack, CompletedCall, GameStore, KeyedAnswer, RecordedCall, StoreError, StoredAnswer,
    StoredRound, Used,
};
use crate::db::{
    attacks, diagnoses, events, idempotency_keys, injections, rounds, tool_calls, tournaments,
};
use crate::faults::Injection;

/// [`GameStore`] on the referee's database: one statement per read, one
/// transaction per change of several rows.
#[derive(Debug, Clone)]
pub struct PgGameStore {
    pool: PgPool,
}

impl PgGameStore {
    /// A store on the connection pool of the referee.
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn conflict(what: &str) -> StoreError {
    StoreError::Conflict(what.to_owned())
}

#[async_trait]
impl GameStore for PgGameStore {
    async fn running_tournaments(&self) -> Result<Vec<TournamentId>, StoreError> {
        Ok(tournaments::running(&self.pool).await?)
    }

    async fn tournament(&self, id: TournamentId) -> Result<Option<Tournament>, StoreError> {
        Ok(tournaments::find(&self.pool, id).await?)
    }

    async fn series_size(&self, series: &str) -> Result<u64, StoreError> {
        Ok(tournaments::count_in_series(&self.pool, series).await?)
    }

    async fn create_tournament(&self, tournament: &Tournament) -> Result<(), StoreError> {
        Ok(tournaments::create(&self.pool, tournament).await?)
    }

    async fn end_tournament(
        &self,
        id: TournamentId,
        at: Timestamp,
        stop_reason: Option<&str>,
    ) -> Result<(), StoreError> {
        if tournaments::end(&self.pool, id, at, stop_reason).await? {
            Ok(())
        } else {
            Err(conflict(
                "the tournament does not exist or has already ended",
            ))
        }
    }

    async fn latest_round(&self) -> Result<Option<StoredRound>, StoreError> {
        Ok(rounds::latest(&self.pool).await?)
    }

    async fn last_round(
        &self,
        tournament: TournamentId,
    ) -> Result<Option<StoredRound>, StoreError> {
        Ok(rounds::last_of_tournament(&self.pool, tournament).await?)
    }

    async fn round(&self, id: RoundId) -> Result<Option<StoredRound>, StoreError> {
        Ok(rounds::find_stored(&self.pool, id).await?)
    }

    async fn open_round(&self, round: &Round) -> Result<(), StoreError> {
        Ok(rounds::insert(&self.pool, round).await?)
    }

    async fn set_phase(
        &self,
        id: RoundId,
        phase: Phase,
        since: Timestamp,
    ) -> Result<(), StoreError> {
        if rounds::set_phase(&self.pool, id, phase, since).await? {
            Ok(())
        } else {
            Err(conflict("the round does not exist or is finished"))
        }
    }

    async fn finish_round(&self, round: &Round) -> Result<(), StoreError> {
        let finished_at = round
            .finished_at
            .ok_or_else(|| conflict("a finished round needs its end"))?;
        if rounds::finish(&self.pool, round.id, finished_at, round.winner, round.score).await? {
            Ok(())
        } else {
            Err(conflict("the round does not exist or is already finished"))
        }
    }

    async fn save_injection(&self, injection: &Injection) -> Result<(), StoreError> {
        Ok(injections::insert(&self.pool, injection).await?)
    }

    async fn injection_removed(&self, round: RoundId, at: Timestamp) -> Result<(), StoreError> {
        injections::mark_removed(&self.pool, round, at).await?;
        Ok(())
    }

    async fn pending_injections(&self) -> Result<Vec<Injection>, StoreError> {
        Ok(injections::pending(&self.pool).await?)
    }

    async fn attack(&self, round: RoundId) -> Result<Option<Attack>, StoreError> {
        Ok(attacks::find(&self.pool, round).await?)
    }

    async fn kind_of_round(
        &self,
        tournament: TournamentId,
        number: u32,
    ) -> Result<Option<FaultKind>, StoreError> {
        Ok(attacks::kind_of_round(&self.pool, tournament, number).await?)
    }

    async fn attack_history(
        &self,
        tournament: TournamentId,
        before: u32,
    ) -> Result<Vec<PastAttack>, StoreError> {
        Ok(attacks::history(&self.pool, tournament, before).await?)
    }

    async fn accept_attack(&self, accepted: &AcceptedAttack) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(crate::db::DbError::from)?;
        attacks::insert(&mut *tx, accepted.round, &accepted.attack).await?;
        if !rounds::set_phase(&mut *tx, accepted.round, Phase::InProgress, accepted.at).await? {
            return Err(conflict("the round does not exist or is finished"));
        }
        insert_answer(&mut tx, &accepted.answer).await?;
        tx.commit().await.map_err(crate::db::DbError::from)?;
        Ok(())
    }

    async fn used(&self, round: RoundId, side: Side) -> Result<Used, StoreError> {
        Ok(tool_calls::used(&self.pool, round, side).await?)
    }

    async fn diagnoses_used(&self, round: RoundId) -> Result<u32, StoreError> {
        Ok(diagnoses::count_for_round(&self.pool, round).await?)
    }

    async fn record_call(&self, recorded: &RecordedCall) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(crate::db::DbError::from)?;
        tool_calls::insert(&mut *tx, recorded.round, &recorded.call).await?;
        if let Some(result) = &recorded.result {
            if !tool_calls::record_result(&mut *tx, result).await? {
                return Err(conflict("the call already has a result"));
            }
        }
        if let Some(since) = recorded.recovering_since {
            if !rounds::set_phase(&mut *tx, recorded.round, Phase::Recovering, since).await? {
                return Err(conflict("the round does not exist or is finished"));
            }
            injections::mark_removed(&mut *tx, recorded.round, since).await?;
        }
        insert_answer(&mut tx, &recorded.answer).await?;
        tx.commit().await.map_err(crate::db::DbError::from)?;
        Ok(())
    }

    async fn complete_call(&self, completed: &CompletedCall) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await.map_err(crate::db::DbError::from)?;
        let ended = match (&completed.result, &completed.call.verdict) {
            (Some(result), ToolVerdict::Allowed) => {
                tool_calls::record_result(&mut *tx, result).await?
            }
            (None, ToolVerdict::Refused { reason, message }) => {
                tool_calls::refuse(&mut *tx, completed.call.id, *reason, message).await?
            }
            _ => {
                return Err(conflict(
                    "an allowed call ends with a result, a refused one without",
                ));
            }
        };
        if !ended {
            return Err(conflict(
                "the call does not exist, or is not waiting for its result",
            ));
        }
        let answer = &completed.answer;
        if !idempotency_keys::replace(&mut *tx, answer.side, answer.key, &answer.answer).await? {
            return Err(conflict("the key was not stored for this request"));
        }
        tx.commit().await.map_err(crate::db::DbError::from)?;
        Ok(())
    }

    async fn answer(
        &self,
        side: Side,
        key: IdempotencyKey,
    ) -> Result<Option<StoredAnswer>, StoreError> {
        Ok(idempotency_keys::find(&self.pool, side, key).await?)
    }

    async fn save_answer(&self, answer: &KeyedAnswer) -> Result<(), StoreError> {
        Ok(idempotency_keys::insert(
            &self.pool,
            answer.side,
            answer.key,
            answer.round,
            &answer.answer,
        )
        .await?)
    }

    async fn round_events(&self, round: RoundId) -> Result<Vec<Event>, StoreError> {
        Ok(events::list_for_round(&self.pool, round).await?)
    }
}

async fn insert_answer(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    answer: &KeyedAnswer,
) -> Result<(), StoreError> {
    idempotency_keys::insert(
        &mut **tx,
        answer.side,
        answer.key,
        answer.round,
        &answer.answer,
    )
    .await?;
    Ok(())
}
