//! [`GameStore`] in memory, for the tests of the engine.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use common::agent_api::{IdempotencyKey, PastAttack};
use common::read_api::{RoundPlayers, Tournament};
use common::{
    Attack, DiagnosisOutcome, Event, FaultKind, GradedDiagnosis, LlmUsage, Phase, Round, RoundId,
    Score, Side, Timestamp, ToolCall, ToolKind, ToolResult, ToolVerdict, TournamentId,
};

use super::{
    AcceptedAttack, CompletedCall, GameStore, KeyedAnswer, RecordedCall, RecordedUsage, RoundFacts,
    StoreError, StoredAnswer, StoredRound, Used,
};
use crate::bus::MemoryEventStore;
use crate::faults::Injection;
use crate::scoring::ScoringRules;

/// [`GameStore`] in memory.
///
/// It keeps the record the way the database does where the engine could
/// tell the difference: one attack per round, one pending fault per round,
/// one answer per key and side (so one usage record per key and side), a
/// finished round that does not change, and a change of several rows that
/// happens entirely or not at all. It checks nothing else.
///
/// [`set_available`](Self::set_available) makes every call fail, the way a
/// database outage does; the events of a round are read from the
/// [`MemoryEventStore`] it was given, if any.
#[derive(Debug, Default)]
pub struct MemoryGameStore {
    inner: Mutex<Memory>,
    events: Option<Arc<MemoryEventStore>>,
}

#[derive(Debug, Default)]
struct Memory {
    unavailable: bool,
    tournaments: Vec<Tournament>,
    /// The scoring rules recorded with each tournament that has some.
    scoring: HashMap<TournamentId, ScoringRules>,
    rounds: Vec<StoredRound>,
    /// Who played each side of each round.
    players: BTreeMap<RoundId, RoundPlayers>,
    /// What the scoring decided about each finished round.
    facts: BTreeMap<RoundId, RoundFacts>,
    /// The rounds the operator stopped.
    stopped: BTreeSet<RoundId>,
    attacks: BTreeMap<RoundId, Attack>,
    /// Every fault saved, in order, with when it was removed.
    injections: Vec<(Injection, Option<Timestamp>)>,
    calls: Vec<(RoundId, ToolCall, Option<ToolResult>)>,
    /// Every model call recorded, in order, with when it was received.
    usages: Vec<(LlmUsage, Timestamp)>,
    answers: HashMap<(Side, IdempotencyKey), KeyedAnswer>,
}

impl MemoryGameStore {
    /// An empty record, without events.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty record that reads the events of a round from `events`.
    #[must_use]
    pub fn with_events(events: Arc<MemoryEventStore>) -> Self {
        Self {
            inner: Mutex::new(Memory::default()),
            events: Some(events),
        }
    }

    /// With `false`, every call fails until this is called again with
    /// `true`. Nothing recorded is lost.
    pub fn set_available(&self, available: bool) {
        self.lock().unavailable = !available;
    }

    /// Every tournament, in the order they were created.
    #[must_use]
    pub fn tournaments(&self) -> Vec<Tournament> {
        self.lock().tournaments.clone()
    }

    /// Every round, in the order they were opened.
    #[must_use]
    pub fn rounds(&self) -> Vec<StoredRound> {
        self.lock().rounds.clone()
    }

    /// Who played each side of a round, as it was opened.
    #[must_use]
    pub fn players_of(&self, round: RoundId) -> Option<RoundPlayers> {
        self.lock().players.get(&round).cloned()
    }

    /// The answer sheet of a round.
    #[must_use]
    pub fn attack_of(&self, round: RoundId) -> Option<Attack> {
        self.lock().attacks.get(&round).cloned()
    }

    /// Every fault saved, oldest first, with when it was removed.
    #[must_use]
    pub fn injections(&self) -> Vec<(Injection, Option<Timestamp>)> {
        self.lock().injections.clone()
    }

    /// Every tool call of a round, with its result, in order.
    #[must_use]
    pub fn calls_of(&self, round: RoundId) -> Vec<(ToolCall, Option<ToolResult>)> {
        self.lock()
            .calls
            .iter()
            .filter(|(of, _, _)| *of == round)
            .map(|(_, call, result)| (call.clone(), result.clone()))
            .collect()
    }

    /// How many idempotency keys were stored.
    #[must_use]
    pub fn answer_count(&self) -> usize {
        self.lock().answers.len()
    }

    /// The model calls recorded for a round, in the order they were
    /// received, with when they were.
    #[must_use]
    pub fn usages_of(&self, round: RoundId) -> Vec<(LlmUsage, Timestamp)> {
        self.lock()
            .usages
            .iter()
            .filter(|(usage, _)| usage.round_id == round)
            .cloned()
            .collect()
    }

    /// The scoring rules recorded with a tournament.
    #[must_use]
    pub fn scoring_of(&self, tournament: TournamentId) -> Option<ScoringRules> {
        self.lock().scoring.get(&tournament).cloned()
    }

    /// What the scoring decided about a finished round.
    #[must_use]
    pub fn facts_of(&self, round: RoundId) -> Option<RoundFacts> {
        self.lock().facts.get(&round).cloned()
    }

    /// Whether a round ended because the operator stopped its tournament.
    #[must_use]
    pub fn is_stopped(&self, round: RoundId) -> bool {
        self.lock().stopped.contains(&round)
    }

    /// Records a tournament as it is, with its scoring rules, for a test that
    /// starts from a stored state.
    pub fn put_tournament(&self, tournament: Tournament, scoring: Option<ScoringRules>) {
        let mut memory = self.lock();
        memory.tournaments.retain(|known| known.id != tournament.id);
        match scoring {
            Some(rules) => memory.scoring.insert(tournament.id, rules),
            None => memory.scoring.remove(&tournament.id),
        };
        memory.tournaments.push(tournament);
    }

    /// Records a round as it is, for a test that starts from a stored state.
    pub fn put_round(&self, round: StoredRound) {
        let mut memory = self.lock();
        memory
            .rounds
            .retain(|stored| stored.round.id != round.round.id);
        memory.rounds.push(round);
    }

    /// Records an answer sheet as it is, for a test that starts from a
    /// stored state.
    pub fn put_attack(&self, round: RoundId, attack: Attack) {
        self.lock().attacks.insert(round, attack);
    }

    fn lock(&self) -> MutexGuard<'_, Memory> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn available(&self) -> Result<MutexGuard<'_, Memory>, StoreError> {
        let memory = self.lock();
        if memory.unavailable {
            return Err(StoreError::Unavailable);
        }
        Ok(memory)
    }
}

fn conflict(what: &str) -> StoreError {
    StoreError::Conflict(what.to_owned())
}

impl Memory {
    fn round_mut(&mut self, id: RoundId) -> Result<&mut StoredRound, StoreError> {
        self.rounds
            .iter_mut()
            .find(|stored| stored.round.id == id)
            .ok_or_else(|| conflict("the round does not exist"))
    }

    /// Checks that `phase` can be entered by the round, without changing it.
    fn can_move(&self, id: RoundId) -> Result<(), StoreError> {
        match self.rounds.iter().find(|stored| stored.round.id == id) {
            Some(stored) if stored.round.phase != Phase::Finished => Ok(()),
            Some(_) => Err(conflict("the round is finished")),
            None => Err(conflict("the round does not exist")),
        }
    }

    fn check_answer(&self, answer: &KeyedAnswer) -> Result<(), StoreError> {
        if self.answers.contains_key(&(answer.side, answer.key)) {
            return Err(conflict("the key was already used by this side"));
        }
        Ok(())
    }

    /// Finishes `round` with the facts of its scoring; returns its end.
    fn finish(&mut self, round: &Round, facts: &RoundFacts) -> Result<Timestamp, StoreError> {
        self.can_move(round.id)?;
        let finished_at = round
            .finished_at
            .ok_or_else(|| conflict("a finished round needs its end"))?;
        let stored = self.round_mut(round.id)?;
        stored.round.phase = Phase::Finished;
        stored.round.finished_at = Some(finished_at);
        stored.round.winner = round.winner;
        stored.round.score = round.score;
        stored.phase_since = finished_at;
        self.facts.insert(round.id, facts.clone());
        Ok(finished_at)
    }

    /// The tournament `id`, when it has not ended.
    fn running_tournament(&mut self, id: TournamentId) -> Result<&mut Tournament, StoreError> {
        self.tournaments
            .iter_mut()
            .find(|tournament| tournament.id == id && tournament.ended_at.is_none())
            .ok_or_else(|| conflict("the tournament does not exist or has already ended"))
    }

    fn diagnoses(&self, round: RoundId) -> Vec<GradedDiagnosis> {
        self.calls
            .iter()
            .filter(|(of, _, _)| *of == round)
            .filter_map(|(_, _, result)| result.as_ref().and_then(|result| result.diagnosis))
            .collect()
    }
}

#[async_trait]
impl GameStore for MemoryGameStore {
    async fn running_tournaments(&self) -> Result<Vec<TournamentId>, StoreError> {
        let memory = self.available()?;
        let mut running: Vec<&Tournament> = memory
            .tournaments
            .iter()
            .filter(|tournament| tournament.ended_at.is_none())
            .collect();
        running.sort_by_key(|tournament| std::cmp::Reverse(tournament.created_at));
        Ok(running
            .into_iter()
            .map(|tournament| tournament.id)
            .collect())
    }

    async fn tournament(&self, id: TournamentId) -> Result<Option<Tournament>, StoreError> {
        let memory = self.available()?;
        Ok(memory
            .tournaments
            .iter()
            .find(|tournament| tournament.id == id)
            .cloned())
    }

    async fn series_size(&self, series: &str) -> Result<u64, StoreError> {
        let memory = self.available()?;
        let size = memory
            .tournaments
            .iter()
            .filter(|tournament| tournament.config.series.as_deref() == Some(series))
            .count();
        Ok(u64::try_from(size).unwrap_or(u64::MAX))
    }

    async fn create_tournament(
        &self,
        tournament: &Tournament,
        scoring: Option<&ScoringRules>,
    ) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        if memory
            .tournaments
            .iter()
            .any(|known| known.id == tournament.id)
        {
            return Err(conflict("the tournament already exists"));
        }
        memory.tournaments.push(tournament.clone());
        if let Some(rules) = scoring {
            memory.scoring.insert(tournament.id, rules.clone());
        }
        Ok(())
    }

    async fn tournament_scoring(
        &self,
        id: TournamentId,
    ) -> Result<Option<ScoringRules>, StoreError> {
        Ok(self.available()?.scoring.get(&id).cloned())
    }

    async fn end_tournament(
        &self,
        id: TournamentId,
        at: Timestamp,
        stop_reason: Option<&str>,
    ) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        let tournament = memory.running_tournament(id)?;
        *tournament = Tournament::new(
            tournament.id,
            tournament.config.clone(),
            tournament.created_at,
            Some(at),
            stop_reason.map(str::to_owned),
        );
        Ok(())
    }

    async fn latest_round(&self) -> Result<Option<StoredRound>, StoreError> {
        let memory = self.available()?;
        Ok(memory
            .rounds
            .iter()
            .max_by_key(|stored| (stored.round.opened_at, stored.round.number))
            .cloned())
    }

    async fn last_round(
        &self,
        tournament: TournamentId,
    ) -> Result<Option<StoredRound>, StoreError> {
        let memory = self.available()?;
        Ok(memory
            .rounds
            .iter()
            .filter(|stored| stored.round.tournament_id == tournament)
            .max_by_key(|stored| stored.round.number)
            .cloned())
    }

    async fn round(&self, id: RoundId) -> Result<Option<StoredRound>, StoreError> {
        let memory = self.available()?;
        Ok(memory
            .rounds
            .iter()
            .find(|stored| stored.round.id == id)
            .cloned())
    }

    async fn open_round(&self, round: &Round, players: &RoundPlayers) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        let taken = memory.rounds.iter().any(|stored| {
            stored.round.id == round.id
                || (stored.round.tournament_id == round.tournament_id
                    && stored.round.number == round.number)
        });
        if taken {
            return Err(conflict("the round already exists"));
        }
        memory.rounds.push(StoredRound {
            round: round.clone(),
            phase_since: round.finished_at.unwrap_or(round.opened_at),
        });
        memory.players.insert(round.id, players.clone());
        Ok(())
    }

    async fn set_phase(
        &self,
        id: RoundId,
        phase: Phase,
        since: Timestamp,
    ) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        memory.can_move(id)?;
        let stored = memory.round_mut(id)?;
        stored.round.phase = phase;
        stored.phase_since = since;
        Ok(())
    }

    async fn set_score(&self, id: RoundId, score: Score) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        memory.can_move(id)?;
        memory.round_mut(id)?.round.score = score;
        Ok(())
    }

    async fn tournament_score(&self, tournament: TournamentId) -> Result<Score, StoreError> {
        let memory = self.available()?;
        Ok(memory
            .rounds
            .iter()
            .filter(|stored| stored.round.tournament_id == tournament)
            .fold(Score::default(), |total, stored| Score {
                red: total.red.saturating_add(stored.round.score.red),
                blue: total.blue.saturating_add(stored.round.score.blue),
            }))
    }

    async fn finish_round(&self, round: &Round, facts: &RoundFacts) -> Result<(), StoreError> {
        self.available()?.finish(round, facts).map(|_| ())
    }

    async fn stop_round(
        &self,
        round: &Round,
        facts: &RoundFacts,
        reason: &str,
    ) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        // Everything is checked before anything changes: all or nothing.
        memory.can_move(round.id)?;
        memory.running_tournament(round.tournament_id)?;
        if round.winner.is_some() {
            return Err(conflict("a stopped round has no winner"));
        }
        let finished_at = memory.finish(round, facts)?;
        memory.stopped.insert(round.id);
        let tournament = memory.running_tournament(round.tournament_id)?;
        *tournament = Tournament::new(
            tournament.id,
            tournament.config.clone(),
            tournament.created_at,
            Some(finished_at),
            Some(reason.to_owned()),
        );
        Ok(())
    }

    async fn save_injections(&self, injections: &[Injection]) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        let same =
            |a: &Injection, b: &Injection| a.round() == b.round() && a.is_second() == b.is_second();
        for (index, injection) in injections.iter().enumerate() {
            let pending = memory
                .injections
                .iter()
                .any(|(saved, removed)| same(saved, injection) && removed.is_none());
            let twice = injections[..index]
                .iter()
                .any(|earlier| same(earlier, injection));
            if pending || twice {
                return Err(conflict("the round already has this fault pending"));
            }
        }
        memory
            .injections
            .extend(injections.iter().map(|injection| (injection.clone(), None)));
        Ok(())
    }

    async fn injection_removed(&self, round: RoundId, at: Timestamp) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        for (saved, removed) in &mut memory.injections {
            if saved.round() == round && removed.is_none() {
                *removed = Some(at);
            }
        }
        Ok(())
    }

    async fn pending_injections(&self) -> Result<Vec<Injection>, StoreError> {
        let memory = self.available()?;
        Ok(memory
            .injections
            .iter()
            .filter(|(_, removed)| removed.is_none())
            .map(|(injection, _)| injection.clone())
            .collect())
    }

    async fn attack(&self, round: RoundId) -> Result<Option<Attack>, StoreError> {
        Ok(self.available()?.attacks.get(&round).cloned())
    }

    async fn kinds_of_round(
        &self,
        tournament: TournamentId,
        number: u32,
    ) -> Result<Vec<FaultKind>, StoreError> {
        let memory = self.available()?;
        Ok(memory
            .rounds
            .iter()
            .find(|stored| {
                stored.round.tournament_id == tournament && stored.round.number == number
            })
            .and_then(|stored| memory.attacks.get(&stored.round.id))
            .map(|attack| attack.faults().iter().map(|fault| fault.kind).collect())
            .unwrap_or_default())
    }

    async fn attack_history(
        &self,
        tournament: TournamentId,
        before: u32,
    ) -> Result<Vec<PastAttack>, StoreError> {
        let memory = self.available()?;
        let mut rounds: Vec<&StoredRound> = memory
            .rounds
            .iter()
            .filter(|stored| {
                stored.round.tournament_id == tournament
                    && stored.round.number < before
                    && stored.round.phase == Phase::Finished
            })
            .collect();
        rounds.sort_by_key(|stored| stored.round.number);

        Ok(rounds
            .into_iter()
            .filter_map(|stored| {
                let attack = memory.attacks.get(&stored.round.id)?.clone();
                let diagnosis: Option<DiagnosisOutcome> = memory
                    .diagnoses(stored.round.id)
                    .iter()
                    .max_by_key(|graded| graded.attempt)
                    .map(|graded| graded.outcome);
                Some(PastAttack {
                    round_number: stored.round.number,
                    attack,
                    diagnosis,
                    winner: stored.round.winner,
                })
            })
            .collect())
    }

    async fn accept_attack(&self, accepted: &AcceptedAttack) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        if memory.attacks.contains_key(&accepted.round) {
            return Err(conflict("the round already has an attack"));
        }
        memory.can_move(accepted.round)?;
        memory.check_answer(&accepted.answer)?;

        memory
            .attacks
            .insert(accepted.round, accepted.attack.clone());
        let stored = memory.round_mut(accepted.round)?;
        stored.round.phase = Phase::InProgress;
        stored.phase_since = accepted.at;
        let answer = accepted.answer.clone();
        memory.answers.insert((answer.side, answer.key), answer);
        Ok(())
    }

    async fn used(&self, round: RoundId, side: Side) -> Result<Used, StoreError> {
        let memory = self.available()?;
        let mut used = Used::default();
        for (_, call, _) in memory
            .calls
            .iter()
            .filter(|(of, call, _)| *of == round && call.side == side)
        {
            let budget_spent = matches!(
                &call.verdict,
                ToolVerdict::Refused {
                    reason: common::RefusalReason::CallBudgetExhausted,
                    ..
                }
            );
            if !budget_spent {
                used.calls += 1;
            }
            if call.verdict.is_allowed() && call.tool.kind() == Some(ToolKind::Action) {
                used.actions += 1;
            }
        }
        Ok(used)
    }

    async fn diagnoses_used(&self, round: RoundId) -> Result<u32, StoreError> {
        let memory = self.available()?;
        Ok(u32::try_from(memory.diagnoses(round).len()).unwrap_or(u32::MAX))
    }

    async fn record_call(&self, recorded: &RecordedCall) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        if memory
            .calls
            .iter()
            .any(|(_, call, _)| call.id == recorded.call.id)
        {
            return Err(conflict("the call already exists"));
        }
        if recorded.recovering_since.is_some() {
            memory.can_move(recorded.round)?;
        }
        memory.check_answer(&recorded.answer)?;
        if let Some(graded) = recorded.result.as_ref().and_then(|result| result.diagnosis) {
            let taken = memory
                .diagnoses(recorded.round)
                .iter()
                .any(|known| known.attempt == graded.attempt);
            if taken || !(1..=3).contains(&graded.attempt) {
                return Err(conflict("the attempt is taken or out of range"));
            }
        }

        memory.calls.push((
            recorded.round,
            recorded.call.clone(),
            recorded.result.clone(),
        ));
        if let Some(since) = recorded.recovering_since {
            let stored = memory.round_mut(recorded.round)?;
            stored.round.phase = Phase::Recovering;
            stored.phase_since = since;
            for (saved, removed) in &mut memory.injections {
                if !recorded.keeps_faults && saved.round() == recorded.round && removed.is_none() {
                    *removed = Some(since);
                }
            }
        }
        if let Some(lifted) = recorded.lifted {
            for (saved, removed) in &mut memory.injections {
                if saved.round() == recorded.round
                    && saved.is_second() == lifted.second
                    && removed.is_none()
                {
                    *removed = Some(lifted.at);
                }
            }
        }
        let answer = recorded.answer.clone();
        memory.answers.insert((answer.side, answer.key), answer);
        Ok(())
    }

    async fn complete_call(&self, completed: &CompletedCall) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        let answer = &completed.answer;
        let same_request = memory
            .answers
            .get(&(answer.side, answer.key))
            .is_some_and(|stored| stored.answer.request == answer.answer.request);
        if !same_request {
            return Err(conflict("the key was not stored for this request"));
        }
        let (_, call, result) = memory
            .calls
            .iter_mut()
            .find(|(of, call, result)| {
                *of == completed.round
                    && call.id == completed.call.id
                    && call.verdict.is_allowed()
                    && result.is_none()
            })
            .ok_or_else(|| conflict("the call does not exist, or is not waiting for its result"))?;
        match (&completed.result, &completed.call.verdict) {
            (Some(ended), ToolVerdict::Allowed) => *result = Some(ended.clone()),
            (None, ToolVerdict::Refused { .. }) => call.verdict = completed.call.verdict.clone(),
            _ => {
                return Err(conflict(
                    "an allowed call ends with a result, a refused one without",
                ))
            }
        }
        memory
            .answers
            .insert((answer.side, answer.key), answer.clone());
        Ok(())
    }

    async fn record_usage(&self, recorded: &RecordedUsage) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        let round = recorded.usage.round_id;
        if !memory.rounds.iter().any(|stored| stored.round.id == round) {
            return Err(conflict("the round does not exist"));
        }
        memory.check_answer(&recorded.answer)?;

        memory
            .usages
            .push((recorded.usage.clone(), recorded.received_at));
        let answer = recorded.answer.clone();
        memory.answers.insert((answer.side, answer.key), answer);
        Ok(())
    }

    async fn answer(
        &self,
        side: Side,
        key: IdempotencyKey,
    ) -> Result<Option<StoredAnswer>, StoreError> {
        let memory = self.available()?;
        Ok(memory
            .answers
            .get(&(side, key))
            .map(|keyed| keyed.answer.clone()))
    }

    async fn save_answer(&self, answer: &KeyedAnswer) -> Result<(), StoreError> {
        let mut memory = self.available()?;
        memory.check_answer(answer)?;
        memory
            .answers
            .insert((answer.side, answer.key), answer.clone());
        Ok(())
    }

    async fn round_events(&self, round: RoundId) -> Result<Vec<Event>, StoreError> {
        drop(self.available()?);
        Ok(self
            .events
            .as_ref()
            .map(|events| {
                events
                    .events()
                    .into_iter()
                    .filter(|event| event.round_id == round)
                    .collect()
            })
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use common::agent_api::IdempotencyKey;
    use common::ToolVerdict;
    use common::{RefusalReason, RoundId, Side, ToolCall, ToolCallId, ToolName, ToolResult};
    use serde_json::{json, Value};
    use sqlx::types::Uuid;

    use super::MemoryGameStore;
    use crate::engine::store::{
        CompletedCall, GameStore, KeyedAnswer, RecordedCall, StoreError, StoredAnswer,
    };

    const REQUEST: &str = "POST /agents/rounds/1/tools {\"tool\":\"logs\"}";

    fn round() -> RoundId {
        RoundId(Uuid::from_u128(1))
    }

    fn call(verdict: ToolVerdict) -> ToolCall {
        ToolCall {
            id: ToolCallId(Uuid::from_u128(3)),
            side: Side::Blue,
            tool: ToolName::Logs,
            args: json!({ "service": "tasks" }).as_object().cloned().unwrap(),
            verdict,
        }
    }

    fn refused() -> ToolVerdict {
        ToolVerdict::Refused {
            reason: RefusalReason::InvalidArguments,
            message: "no pod \"tasks-9\" in arena".to_owned(),
        }
    }

    fn result() -> ToolResult {
        ToolResult {
            call_id: ToolCallId(Uuid::from_u128(3)),
            output: "tasks-1 (tasks), current run: 0 lines".to_owned(),
            is_error: false,
            diagnosis: None,
        }
    }

    fn answer(request: &str, body: Value) -> KeyedAnswer {
        KeyedAnswer {
            side: Side::Blue,
            key: IdempotencyKey(Uuid::from_u128(2)),
            round: round(),
            answer: StoredAnswer {
                request: request.to_owned(),
                status: 200,
                body: Some(body),
            },
        }
    }

    /// A store with a call recorded as allowed, waiting for its result.
    async fn running() -> MemoryGameStore {
        let store = MemoryGameStore::new();
        store
            .record_call(&RecordedCall {
                round: round(),
                call: call(ToolVerdict::Allowed),
                result: None,
                recovering_since: None,
                answer: answer(REQUEST, json!("lost")),
                lifted: None,
                keeps_faults: false,
            })
            .await
            .unwrap();
        store
    }

    async fn body(store: &MemoryGameStore) -> Option<Value> {
        store
            .answer(Side::Blue, IdempotencyKey(Uuid::from_u128(2)))
            .await
            .unwrap()
            .and_then(|stored| stored.body)
    }

    #[tokio::test]
    async fn a_running_call_ends_once_with_its_result_and_the_answer_of_its_key() {
        let store = running().await;
        let completed = CompletedCall {
            round: round(),
            call: call(ToolVerdict::Allowed),
            result: Some(result()),
            answer: answer(REQUEST, json!("done")),
        };

        store.complete_call(&completed).await.unwrap();

        assert_eq!(
            store.calls_of(round()),
            [(call(ToolVerdict::Allowed), Some(result()))]
        );
        assert_eq!(body(&store).await, Some(json!("done")));
        assert!(matches!(
            store.complete_call(&completed).await,
            Err(StoreError::Conflict(_))
        ));
    }

    #[tokio::test]
    async fn a_running_call_can_end_refused_by_its_tool() {
        let store = running().await;

        store
            .complete_call(&CompletedCall {
                round: round(),
                call: call(refused()),
                result: None,
                answer: answer(REQUEST, json!("refused")),
            })
            .await
            .unwrap();

        assert_eq!(store.calls_of(round()), [(call(refused()), None)]);
        assert_eq!(body(&store).await, Some(json!("refused")));
    }

    #[tokio::test]
    async fn an_end_that_does_not_fit_the_record_changes_nothing() {
        let store = running().await;
        let cases = [
            // Another request under the same key.
            CompletedCall {
                round: round(),
                call: call(ToolVerdict::Allowed),
                result: Some(result()),
                answer: answer("POST /agents/rounds/1/tools {}", json!("done")),
            },
            // A call of another round.
            CompletedCall {
                round: RoundId(Uuid::from_u128(9)),
                call: call(ToolVerdict::Allowed),
                result: Some(result()),
                answer: answer(REQUEST, json!("done")),
            },
            // An allowed call without a result, a refused one with one.
            CompletedCall {
                round: round(),
                call: call(ToolVerdict::Allowed),
                result: None,
                answer: answer(REQUEST, json!("done")),
            },
            CompletedCall {
                round: round(),
                call: call(refused()),
                result: Some(result()),
                answer: answer(REQUEST, json!("done")),
            },
        ];

        for completed in cases {
            let ended = store.complete_call(&completed).await;
            assert!(
                matches!(ended, Err(StoreError::Conflict(_))),
                "{completed:?}"
            );
        }
        assert_eq!(
            store.calls_of(round()),
            [(call(ToolVerdict::Allowed), None)]
        );
        assert_eq!(body(&store).await, Some(json!("lost")));
        store.set_available(false);
        assert!(matches!(
            store
                .complete_call(&CompletedCall {
                    round: round(),
                    call: call(ToolVerdict::Allowed),
                    result: Some(result()),
                    answer: answer(REQUEST, json!("done")),
                })
                .await,
            Err(StoreError::Unavailable)
        ));
    }
}
