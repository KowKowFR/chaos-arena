//! Waiting for a side's turn.

use std::time::Duration;

use common::agent_api::{CurrentRound, Cursor};
use tokio::time::Instant;

use super::{Referee, RefereeError};

/// How long one request of [`wait_for_turn`] asks the referee to hold when
/// the caller has no reason to choose otherwise.
pub const DEFAULT_POLL: Duration = Duration::from_secs(25);

/// Shortest time between two requests that brought nothing new.
const MIN_INTERVAL: Duration = Duration::from_secs(1);

/// Waits until it is the calling side's turn and returns the state of that
/// turn.
///
/// `after` is the cursor of the last state the caller has dealt with, `None`
/// when it has seen nothing yet. The function returns the first state that
/// differs from it and in which the referee is waiting for the calling side
/// ([`CurrentRound::is_my_turn`]). Passing the cursor of the turn that was
/// just played is what keeps an agent from playing the same turn twice.
///
/// The wait costs one held request per `poll` and no more: each request
/// carries the latest cursor, so the referee answers when something changes.
/// A referee that answers early with nothing new is not asked again within
/// the same second.
///
/// # Errors
///
/// The first error of [`Referee::current_round`] is returned as it is. The
/// caller decides whether to call again; nothing is lost by doing so with the
/// same `after`.
pub async fn wait_for_turn<R>(
    referee: &R,
    after: Option<Cursor>,
    poll: Duration,
) -> Result<CurrentRound, RefereeError>
where
    R: Referee + ?Sized,
{
    let mut after = after;

    loop {
        let asked = Instant::now();
        let current = referee.current_round(after.as_ref(), poll).await?;

        if after.as_ref() == Some(&current.cursor) {
            let elapsed = asked.elapsed();
            if elapsed < MIN_INTERVAL {
                tokio::time::sleep(MIN_INTERVAL - elapsed).await;
            }
        } else if current.is_my_turn() {
            return Ok(current);
        }

        after = Some(current.cursor);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use common::agent_api::{
        AttackResponse, IdempotencyKey, RedBriefing, TextAck, TextChunk, ToolRequest, ToolResponse,
    };
    use common::{Attack, Diagnosis, FaultKind, LlmUsage, Phase, RoundId, Service, Side};

    use super::*;
    use crate::referee_client::fake::{FakeReferee, Request};

    fn fault() -> Attack {
        Attack {
            kind: FaultKind::PacketLoss,
            target: Service::Tasks,
            intensity: Some(30),
            justification: "Test fault.".to_owned(),
            second: None,
        }
    }

    fn polls(fake: &FakeReferee) -> usize {
        fake.requests()
            .iter()
            .filter(|recorded| matches!(recorded.request, Request::CurrentRound { .. }))
            .count()
    }

    #[tokio::test(start_paused = true)]
    async fn returns_at_once_when_it_is_already_the_turn() {
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());

        let current = wait_for_turn(&fake.client(Side::Blue), None, DEFAULT_POLL)
            .await
            .unwrap();

        assert_eq!(current.round_id(), Some(round));
        assert_eq!(current.phase(), Some(Phase::InProgress));
        assert_eq!(polls(&fake), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_through_the_phases_of_the_other_side_with_one_request_per_change() {
        let fake = FakeReferee::new();
        let blue = fake.client(Side::Blue);
        let waiting =
            tokio::spawn(async move { wait_for_turn(&blue, None, DEFAULT_POLL).await.unwrap() });

        // Nothing is running, then a round opens, then Red plays: three
        // states that are not Blue's turn.
        tokio::time::sleep(Duration::from_secs(3)).await;
        let round = fake.open_round();
        tokio::time::sleep(Duration::from_secs(3)).await;
        fake.set_phase(Phase::Attack);
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(!waiting.is_finished());

        fake.set_phase(Phase::InProgress);
        let current = waiting.await.unwrap();

        assert_eq!(current.round_id(), Some(round));
        assert!(current.is_my_turn());
        assert_eq!(polls(&fake), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn the_turn_already_played_is_not_returned_again() {
        let fake = FakeReferee::new();
        fake.start_round_with_fault(fault());
        let blue = fake.client(Side::Blue);
        let played = wait_for_turn(&blue, None, DEFAULT_POLL).await.unwrap();

        let waiter = blue.clone();
        let cursor = played.cursor.clone();
        let waiting = tokio::spawn(async move {
            wait_for_turn(&waiter, Some(cursor), DEFAULT_POLL)
                .await
                .unwrap()
        });
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(!waiting.is_finished());

        fake.finish_round();
        let next = fake.start_round_with_fault(fault());
        let current = waiting.await.unwrap();

        assert_eq!(current.round_id(), Some(next));
        assert_ne!(current.cursor, played.cursor);
    }

    #[tokio::test(start_paused = true)]
    async fn an_unchanged_answer_costs_one_request_per_poll() {
        let fake = FakeReferee::new();
        let red = fake.client(Side::Red);
        let waiting = tokio::spawn(async move {
            wait_for_turn(&red, None, Duration::from_secs(10))
                .await
                .unwrap()
        });

        tokio::time::sleep(Duration::from_secs(35)).await;
        let asked = polls(&fake);
        fake.start_round_awaiting_attack(RedBriefing {
            catalogue: Vec::new(),
            cluster_state: String::new(),
            history: Vec::new(),
            pair_rules: Vec::new(),
        });
        waiting.await.unwrap();

        // One immediate answer, then one held request per 10 s.
        assert_eq!(asked, 5);
    }

    /// A referee that never holds a request and never has news.
    struct Impatient {
        asked: Mutex<Vec<Instant>>,
    }

    #[async_trait]
    impl Referee for Impatient {
        async fn current_round(
            &self,
            _after: Option<&Cursor>,
            _wait: Duration,
        ) -> Result<CurrentRound, RefereeError> {
            let mut asked = self.asked.lock().unwrap();
            asked.push(Instant::now());
            if asked.len() == 4 {
                return Err(RefereeError::Config("stop".to_owned()));
            }
            Ok(CurrentRound {
                cursor: Cursor("idle".to_owned()),
                side: Side::Blue,
                now: common::Timestamp::UNIX_EPOCH,
                status: None,
            })
        }

        async fn briefing(&self, _: RoundId) -> Result<RedBriefing, RefereeError> {
            unimplemented!()
        }

        async fn submit_attack(
            &self,
            _: RoundId,
            _: IdempotencyKey,
            _: &Attack,
        ) -> Result<AttackResponse, RefereeError> {
            unimplemented!()
        }

        async fn call_tool(
            &self,
            _: RoundId,
            _: IdempotencyKey,
            _: &ToolRequest,
        ) -> Result<ToolResponse, RefereeError> {
            unimplemented!()
        }

        async fn submit_diagnosis(
            &self,
            _: RoundId,
            _: IdempotencyKey,
            _: &Diagnosis,
        ) -> Result<ToolResponse, RefereeError> {
            unimplemented!()
        }

        async fn send_text(&self, _: RoundId, _: &TextChunk) -> Result<TextAck, RefereeError> {
            unimplemented!()
        }

        async fn report_usage(&self, _: IdempotencyKey, _: &LlmUsage) -> Result<(), RefereeError> {
            unimplemented!()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_referee_that_answers_early_is_not_asked_in_a_loop() {
        let referee = Impatient {
            asked: Mutex::new(Vec::new()),
        };

        let error = wait_for_turn(&referee, None, DEFAULT_POLL)
            .await
            .unwrap_err();

        let asked = referee.asked.lock().unwrap();
        let gaps: Vec<Duration> = asked.windows(2).map(|pair| pair[1] - pair[0]).collect();
        // The first answer is new to the caller; the following ones are not.
        assert_eq!(gaps, [Duration::ZERO, MIN_INTERVAL, MIN_INTERVAL]);
        assert!(matches!(error, RefereeError::Config(_)));
    }

    #[tokio::test(start_paused = true)]
    async fn errors_are_returned_to_the_caller() {
        let fake = FakeReferee::new();

        let error = wait_for_turn(&fake.client_with_unknown_key(), None, DEFAULT_POLL)
            .await
            .unwrap_err();

        assert!(matches!(error, RefereeError::Unauthorized { .. }));
    }
}
