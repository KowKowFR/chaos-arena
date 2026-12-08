//! The player of the random Red baseline: the loop over the referee.

use std::future::Future;
use std::num::NonZeroU32;
use std::time::Duration;

use common::agent_api::{AttackVerdict, CurrentRound, Cursor};
use common::{Attack, Round, RoundId, Side};
use thiserror::Error;
use tracing::{error, info, warn};

use super::choice::AllowedFaults;
use super::rng::DrawRng;
use crate::referee_client::{
    new_idempotency_key, wait_for_turn, Referee, RefereeError, DEFAULT_POLL,
};

/// How many attacks the baseline submits in one round at most, when its
/// configuration does not say: the first one and three more after refusals.
///
/// A referee that follows the contract refuses none, so every refusal is a
/// disagreement between the briefing and the referee; a few are tried, not
/// many.
pub const DEFAULT_MAX_ATTEMPTS: NonZeroU32 = NonZeroU32::MIN.saturating_add(3);

/// How many times one request is sent again after the referee client gave up
/// on it, when the configuration does not say.
pub const DEFAULT_RESEND_LIMIT: u32 = 4;

/// The pause before the first of those resends, when the configuration does
/// not say. It doubles after each one.
pub const DEFAULT_RESEND_PAUSE: Duration = Duration::from_secs(2);

/// The longest pause between two requests that failed.
const MAX_PAUSE: Duration = Duration::from_secs(30);

/// The configuration of the random Red baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomRedConfig {
    /// The seed of the draws. It comes from the configuration of the
    /// tournament and must be stored with its results: it is what makes them
    /// reproducible.
    pub seed: u64,
    /// How many attacks are submitted in one round at most. Each refusal
    /// uses one.
    pub max_attempts: NonZeroU32,
    /// How long one request that waits for Red's turn may be held by the
    /// referee.
    pub poll: Duration,
    /// How many times a request is sent again, unchanged, when the referee
    /// client could not get an answer to it. The client has its own retries
    /// before that.
    pub resend_limit: u32,
    /// The pause before the first resend; it doubles after each one, up to
    /// 30 seconds.
    pub resend_pause: Duration,
}

impl RandomRedConfig {
    /// The configuration for `seed`, with the defaults for everything else.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self {
            seed,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            poll: DEFAULT_POLL,
            resend_limit: DEFAULT_RESEND_LIMIT,
            resend_pause: DEFAULT_RESEND_PAUSE,
        }
    }
}

/// Why the random Red baseline stopped. Nothing here is fixed by trying
/// again: the process is misconfigured.
#[derive(Debug, Error)]
pub enum RandomRedError {
    /// The key the client holds is not Red's.
    #[error("the referee knows this key as {side}'s, and the random Red baseline plays red")]
    NotRed {
        /// The side the referee derived from the key.
        side: Side,
    },
    /// The referee rejected the key, or the client could not send anything.
    #[error("the random Red baseline cannot talk to the referee")]
    Referee(#[source] RefereeError),
}

/// How one of Red's turns ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnOutcome {
    /// The referee accepted this attack: the fault is applied.
    Accepted(Attack),
    /// Nothing could be drawn: the catalogue allowed nothing, or the referee
    /// refused everything it listed. Nothing more is sent, and the attack
    /// phase times out.
    NothingAllowed,
    /// Every attack submitted was refused and the limit of the round was
    /// reached. Nothing more is sent, and the attack phase times out.
    AttemptsExhausted,
    /// The referee said the round is over or no longer waits for Red
    /// (`round_finished` or `wrong_phase`): the normal end of a turn that
    /// was overtaken.
    OutOfTurn,
    /// The referee could not be reached, or answered with an error. Whether
    /// an attack was applied is not known here; the round goes on or times
    /// out without this player.
    RefereeFailed,
}

/// One turn of Red, as the baseline played it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// The round.
    pub round: RoundId,
    /// Its number in the tournament: with the seed, what the draws of the
    /// turn were derived from.
    pub round_number: u32,
    /// How many different attacks were submitted. A request sent again
    /// after a lost answer is the same attack and counts once.
    pub submissions: u32,
    /// How the turn ended.
    pub outcome: TurnOutcome,
}

/// What a failed request means for a Red player. Shared with the
/// model-driven Red agent, which talks to the referee the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The round moved on without the request.
    OutOfTurn,
    /// The key or the client is wrong.
    Fatal,
    /// No usable answer came back; the same request may get one later.
    Transient,
    /// The referee answered, and would answer the same again.
    Permanent,
}

impl Failure {
    pub(crate) fn of(error: &RefereeError) -> Self {
        match error {
            RefereeError::OutOfTurn { .. } => Self::OutOfTurn,
            RefereeError::Unauthorized { .. }
            | RefereeError::WrongSide { .. }
            | RefereeError::Config(_)
            | RefereeError::Encode(_) => Self::Fatal,
            RefereeError::Transport { .. } => Self::Transient,
            RefereeError::Api { status, .. } if *status >= 500 || *status == 429 => Self::Transient,
            _ => Self::Permanent,
        }
    }
}

/// The pause that follows `pause`.
fn next_pause(pause: Duration) -> Duration {
    pause.saturating_mul(2).min(MAX_PAUSE)
}

/// Waits until the referee waits for the side of `referee`, and returns
/// that state (see [`wait_for_turn`] for `after` and `poll`).
///
/// A referee that cannot be reached is asked again, after a pause that
/// starts at `first_pause` and doubles up to 30 seconds, for as long as it
/// takes. Only an error that waiting cannot fix is returned: a key the
/// referee rejects, or a client that cannot send anything.
pub(crate) async fn wait_patiently<R>(
    referee: &R,
    after: Option<Cursor>,
    poll: Duration,
    first_pause: Duration,
) -> Result<CurrentRound, RefereeError>
where
    R: Referee + ?Sized,
{
    let mut pause = first_pause;
    loop {
        match wait_for_turn(referee, after.clone(), poll).await {
            Ok(current) => return Ok(current),
            Err(error) if Failure::of(&error) == Failure::Fatal => return Err(error),
            Err(error) => {
                warn!(
                    error = %error,
                    pause_ms = pause.as_millis(),
                    "could not ask the referee whose turn it is; asking again"
                );
                tokio::time::sleep(pause).await;
                pause = next_pause(pause);
            }
        }
    }
}

/// Sends one request, and sends it again, unchanged, while no usable answer
/// comes back and `resend_limit` resends are not used up. The pause before
/// the first resend is `first_pause`; it doubles after each one, up to 30
/// seconds.
///
/// `request` must build the same request every time, idempotency key
/// included: the referee then answers it once whatever the number of copies.
pub(crate) async fn send_patiently<T, F, Fut>(
    resend_limit: u32,
    first_pause: Duration,
    mut request: F,
) -> Result<T, RefereeError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, RefereeError>>,
{
    let mut pause = first_pause;
    let mut resends = 0;
    loop {
        match request().await {
            Err(error) if Failure::of(&error) == Failure::Transient && resends < resend_limit => {
                resends += 1;
                warn!(
                    error = %error,
                    resend = resends,
                    pause_ms = pause.as_millis(),
                    "no answer from the referee; sending the same request again"
                );
                tokio::time::sleep(pause).await;
                pause = next_pause(pause);
            }
            answer => return answer,
        }
    }
}

/// The random Red baseline: a Red player that submits, in each round, a
/// fault drawn at random among those the briefing allows.
///
/// It is the control the model-driven Red is compared with. It uses no
/// model, sends no reasoning text and reports no usage.
///
/// The player depends on the [`Referee`] trait only. Each turn is: wait for
/// Red's turn, read the briefing, draw ([`AllowedFaults`]), submit with an
/// idempotency key, and deal with the answer. See the
/// [module documentation](super) for what the seed guarantees.
#[derive(Debug)]
pub struct RandomRed<R> {
    referee: R,
    config: RandomRedConfig,
    /// The cursor of the last turn that was played.
    after: Option<Cursor>,
}

impl<R: Referee> RandomRed<R> {
    /// A player that talks to `referee`, which must hold Red's key.
    ///
    /// A new player has no memory of earlier rounds and needs none: what it
    /// draws in a round depends on the seed, the number of the round and the
    /// briefing.
    #[must_use]
    pub const fn new(referee: R, config: RandomRedConfig) -> Self {
        Self {
            referee,
            config,
            after: None,
        }
    }

    /// The configuration the player was built with.
    #[must_use]
    pub const fn config(&self) -> &RandomRedConfig {
        &self.config
    }

    /// Plays every turn of Red until something cannot be fixed by waiting,
    /// and returns it.
    ///
    /// It never returns otherwise: stop the player by dropping the future.
    /// Dropping it at any point is safe, a new player takes over from the
    /// state of the referee.
    pub async fn run(mut self) -> RandomRedError {
        info!(
            seed = self.config.seed,
            "random Red baseline started; record the seed with the results"
        );
        loop {
            if let Err(error) = self.play_next_turn().await {
                return error;
            }
        }
    }

    /// Waits for the next turn of Red and plays it.
    ///
    /// A turn that ends without an accepted attack is not an error: the
    /// outcome says why, a log line too, and the referee lets the phase time
    /// out.
    ///
    /// # Errors
    ///
    /// When the key is not Red's or is rejected by the referee, or when the
    /// client cannot send requests at all.
    pub async fn play_next_turn(&mut self) -> Result<Turn, RandomRedError> {
        loop {
            let current = self.wait_for_red().await?;
            // Marked as dealt with before it is played: whatever happens in
            // the turn, this player does not play it a second time.
            self.after = Some(current.cursor);
            if let Some(status) = current.status {
                return self.play(&status.round).await;
            }
        }
    }

    /// Waits until the referee waits for Red. A referee that cannot be
    /// reached is asked again, with a pause, for as long as it takes.
    async fn wait_for_red(&self) -> Result<CurrentRound, RandomRedError> {
        let current = wait_patiently(
            &self.referee,
            self.after.clone(),
            self.config.poll,
            self.config.resend_pause,
        )
        .await
        .map_err(RandomRedError::Referee)?;
        if current.side != Side::Red {
            return Err(RandomRedError::NotRed { side: current.side });
        }
        Ok(current)
    }

    /// Plays Red's turn in `round`.
    async fn play(&self, round: &Round) -> Result<Turn, RandomRedError> {
        let seed = self.config.seed;
        let number = round.number;
        let mut submissions = 0;
        let turn = |submissions, outcome| Turn {
            round: round.id,
            round_number: number,
            submissions,
            outcome,
        };

        let briefing = match self.send(|| self.referee.briefing(round.id)).await {
            Ok(briefing) => briefing,
            Err(error) => return Ok(turn(0, self.ended(number, error)?)),
        };
        let mut allowed = AllowedFaults::from_briefing(&briefing);

        for attempt in 0..self.config.max_attempts.get() {
            let mut rng = DrawRng::for_attempt(seed, number, attempt);
            let Some(attack) = allowed.draw(&mut rng) else {
                warn!(
                    round = number,
                    seed,
                    refused = submissions,
                    "random Red has nothing it may submit in this round; \
                     the attack phase will time out"
                );
                return Ok(turn(submissions, TurnOutcome::NothingAllowed));
            };

            // One key per attack: a resend of this request carries the same
            // key and the same attack, and the referee answers it once.
            let key = new_idempotency_key();
            let sent = self
                .send(|| self.referee.submit_attack(round.id, key, &attack))
                .await;
            submissions += 1;

            match sent.map(|response| response.verdict) {
                Ok(AttackVerdict::Accepted) => {
                    info!(
                        round = number,
                        seed,
                        attempt,
                        kind = %attack.kind,
                        target = %attack.target,
                        intensity = ?attack.intensity,
                        "random Red attack accepted"
                    );
                    return Ok(turn(submissions, TurnOutcome::Accepted(attack)));
                }
                Ok(AttackVerdict::Refused { reason, message }) => {
                    warn!(
                        round = number,
                        seed,
                        attempt,
                        kind = %attack.kind,
                        target = %attack.target,
                        intensity = ?attack.intensity,
                        reason = %reason,
                        message = %message,
                        "the referee refused an attack its briefing allowed"
                    );
                    allowed.refuse(&attack, reason);
                }
                Err(error) => return Ok(turn(submissions, self.ended(number, error)?)),
            }
        }

        warn!(
            round = number,
            seed,
            refused = submissions,
            "random Red stops submitting in this round after too many refusals; \
             the attack phase will time out"
        );
        Ok(turn(submissions, TurnOutcome::AttemptsExhausted))
    }

    /// Sends one request, and sends it again, unchanged, while no usable
    /// answer comes back and the limit is not reached.
    async fn send<T, F, Fut>(&self, request: F) -> Result<T, RefereeError>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, RefereeError>>,
    {
        send_patiently(self.config.resend_limit, self.config.resend_pause, request).await
    }

    /// The end of a turn whose request failed with `error`.
    fn ended(&self, round_number: u32, error: RefereeError) -> Result<TurnOutcome, RandomRedError> {
        match Failure::of(&error) {
            Failure::Fatal => Err(RandomRedError::Referee(error)),
            Failure::OutOfTurn => {
                info!(
                    round = round_number,
                    reason = %error,
                    "the round no longer waits for random Red"
                );
                Ok(TurnOutcome::OutOfTurn)
            }
            Failure::Transient | Failure::Permanent => {
                error!(
                    round = round_number,
                    seed = self.config.seed,
                    error = %error,
                    "random Red gives up on this round: the referee did not answer; \
                     if no attack was applied, the attack phase will time out"
                );
                Ok(TurnOutcome::RefereeFailed)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    use async_trait::async_trait;
    use common::agent_api::{
        AttackRefusalReason, AttackResponse, ErrorCode, IdempotencyKey, PastAttack, RedBriefing,
        TextAck, TextChunk, ToolRequest, ToolResponse,
    };
    use common::{Diagnosis, FaultKind, LlmUsage, Phase, Service};

    use super::*;
    use crate::random_red::choice::testing::{briefing, entry, full_briefing_without, GOLDEN_GAME};
    use crate::random_red::choice::{attack_for_round, JUSTIFICATION};
    use crate::referee_client::fake::{FakeClient, FakeReferee, Recorded, Request};

    const SEED: u64 = 0x5EED;

    fn player(fake: &FakeReferee, seed: u64) -> RandomRed<FakeClient> {
        RandomRed::new(fake.client(Side::Red), RandomRedConfig::new(seed))
    }

    /// The briefing a referee gives after `played`: the kind of the previous
    /// round is not available, and the history lists the earlier attacks.
    fn next_briefing(played: &[Attack]) -> RedBriefing {
        let mut briefing = full_briefing_without(played.last().map(|attack| attack.kind));
        briefing.history = played
            .iter()
            .zip(1..)
            .map(|(attack, round_number)| PastAttack {
                round_number,
                attack: attack.clone(),
                diagnosis: None,
                winner: Some(Side::Red),
            })
            .collect();
        briefing
    }

    /// Opens the next round of a game on `fake`, as the referee would after
    /// the attacks in `played`.
    fn open_next_round(fake: &FakeReferee, played: &[Attack]) -> RoundId {
        if fake.round().is_some() {
            fake.finish_round();
        }
        fake.start_round_awaiting_attack(next_briefing(played))
    }

    /// Plays `rounds` rounds on `fake` with `player`, appending to `played`.
    async fn play_rounds(
        fake: &FakeReferee,
        player: &mut RandomRed<FakeClient>,
        played: &mut Vec<Attack>,
        rounds: usize,
    ) {
        for _ in 0..rounds {
            let round = open_next_round(fake, played);
            let turn = player.play_next_turn().await.unwrap();

            let TurnOutcome::Accepted(attack) = turn.outcome else {
                panic!("no attack accepted: {turn:?}");
            };
            assert_eq!(turn.round, round);
            assert_eq!(turn.submissions, 1);
            assert_eq!(fake.attack(), Some(attack.clone()));
            assert_eq!(fake.phase(), Some(Phase::InProgress));
            played.push(attack);
        }
    }

    /// A whole game of `rounds` rounds for `seed`, on a referee of its own.
    async fn game(seed: u64, rounds: usize) -> Vec<Attack> {
        let fake = FakeReferee::new();
        let mut played = Vec::new();
        play_rounds(&fake, &mut player(&fake, seed), &mut played, rounds).await;
        fake.assert_no_violations();
        played
    }

    /// The attacks the fake received, with their keys, in order.
    fn submitted(fake: &FakeReferee) -> Vec<(IdempotencyKey, Attack)> {
        fake.requests()
            .into_iter()
            .filter_map(|recorded| match recorded.request {
                Request::Attack { key, attack, .. } => Some((key, attack)),
                _ => None,
            })
            .collect()
    }

    fn count(fake: &FakeReferee, matches: impl Fn(&Request) -> bool) -> usize {
        fake.requests()
            .iter()
            .filter(|recorded| matches(&recorded.request))
            .count()
    }

    /// A referee client that stands between the player and the fake, to
    /// script what the fake cannot: a briefing that promises more than the
    /// referee accepts, a failure placed on one precise request, a process
    /// that dies in the middle of a turn.
    struct Scripted {
        inner: FakeClient,
        /// What Red reads instead of the briefing the fake enforces.
        told: Option<RedBriefing>,
        /// Run when the briefing has been served: the next request is the
        /// first attack.
        after_briefing: Option<Box<dyn Fn() + Send + Sync>>,
        /// The attack submission (from 1) that never returns.
        hang_on_submission: Option<u32>,
        /// The error every attack submission gets instead of an answer.
        attack_error: Option<Box<dyn Fn() -> RefereeError + Send + Sync>>,
        submissions: AtomicU32,
    }

    impl Scripted {
        fn new(fake: &FakeReferee) -> Self {
            Self {
                inner: fake.client(Side::Red),
                told: None,
                after_briefing: None,
                hang_on_submission: None,
                attack_error: None,
                submissions: AtomicU32::new(0),
            }
        }

        fn failing_attacks(
            fake: &FakeReferee,
            error: impl Fn() -> RefereeError + Send + Sync + 'static,
        ) -> Self {
            Self {
                attack_error: Some(Box::new(error)),
                ..Self::new(fake)
            }
        }
    }

    #[async_trait]
    impl Referee for Scripted {
        async fn current_round(
            &self,
            after: Option<&Cursor>,
            wait: Duration,
        ) -> Result<CurrentRound, RefereeError> {
            self.inner.current_round(after, wait).await
        }

        async fn briefing(&self, round: RoundId) -> Result<RedBriefing, RefereeError> {
            let briefing = self.inner.briefing(round).await?;
            if let Some(hook) = &self.after_briefing {
                hook();
            }
            Ok(self.told.clone().unwrap_or(briefing))
        }

        async fn submit_attack(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            attack: &Attack,
        ) -> Result<AttackResponse, RefereeError> {
            let submission = self.submissions.fetch_add(1, Ordering::SeqCst) + 1;
            if self.hang_on_submission == Some(submission) {
                std::future::pending::<()>().await;
            }
            if let Some(error) = &self.attack_error {
                return Err(error());
            }
            self.inner.submit_attack(round, key, attack).await
        }

        async fn call_tool(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            request: &ToolRequest,
        ) -> Result<ToolResponse, RefereeError> {
            self.inner.call_tool(round, key, request).await
        }

        async fn submit_diagnosis(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            diagnosis: &Diagnosis,
        ) -> Result<ToolResponse, RefereeError> {
            self.inner.submit_diagnosis(round, key, diagnosis).await
        }

        async fn send_text(
            &self,
            round: RoundId,
            chunk: &TextChunk,
        ) -> Result<TextAck, RefereeError> {
            self.inner.send_text(round, chunk).await
        }

        async fn report_usage(
            &self,
            key: IdempotencyKey,
            usage: &LlmUsage,
        ) -> Result<(), RefereeError> {
            self.inner.report_usage(key, usage).await
        }
    }

    /// A briefing whose three kinds are all listed as available, and the
    /// same catalogue as the referee enforces it, with `refused` not
    /// available.
    fn promised_and_enforced(refused: &[FaultKind]) -> (RedBriefing, RedBriefing) {
        let promised = briefing(vec![
            entry(FaultKind::PodKill, &Service::ALL, None),
            entry(FaultKind::BadConfig, &Service::ALL, None),
            entry(
                FaultKind::PacketLoss,
                &Service::ALL,
                Some(("percent", 5, 50)),
            ),
        ]);
        let mut enforced = promised.clone();
        for entry in &mut enforced.catalogue {
            entry.available = !refused.contains(&entry.kind);
        }
        (promised, enforced)
    }

    // Configuration.

    #[test]
    fn the_configuration_has_the_documented_defaults() {
        let config = RandomRedConfig::new(7);

        assert_eq!(config.seed, 7);
        assert_eq!(config.max_attempts.get(), 4);
        assert_eq!(config.poll, DEFAULT_POLL);
        assert_eq!(config.resend_limit, 4);
        assert_eq!(config.resend_pause, Duration::from_secs(2));
    }

    #[test]
    fn a_new_player_keeps_its_configuration() {
        let fake = FakeReferee::new();
        let config = RandomRedConfig {
            max_attempts: NonZeroU32::MIN,
            ..RandomRedConfig::new(9)
        };

        let player = RandomRed::new(fake.client(Side::Red), config.clone());

        assert_eq!(player.config(), &config);
        assert!(fake.requests().is_empty());
    }

    #[test]
    fn pauses_double_up_to_thirty_seconds() {
        let mut pause = DEFAULT_RESEND_PAUSE;
        let mut pauses = Vec::new();
        for _ in 0..6 {
            pauses.push(pause.as_secs());
            pause = next_pause(pause);
        }

        assert_eq!(pauses, [2, 4, 8, 16, 30, 30]);
    }

    #[test]
    fn failures_are_sorted_by_what_the_player_can_do() {
        let api = |status, code: &str| RefereeError::Api {
            status,
            code: Some(ErrorCode::from(code)),
            message: String::new(),
            attempts: 1,
        };
        let transport = RefereeError::Transport {
            source: "connection reset".into(),
            attempts: 3,
        };

        for code in [ErrorCode::WrongPhase, ErrorCode::RoundFinished] {
            let error = RefereeError::from_code(code, "not now");
            assert_eq!(Failure::of(&error), Failure::OutOfTurn);
        }
        for code in [ErrorCode::Unauthorized, ErrorCode::WrongSide] {
            let error = RefereeError::from_code(code, "no");
            assert_eq!(Failure::of(&error), Failure::Fatal);
        }
        assert_eq!(
            Failure::of(&RefereeError::Config("no base URL".to_owned())),
            Failure::Fatal
        );
        assert_eq!(Failure::of(&transport), Failure::Transient);
        assert_eq!(Failure::of(&api(500, "internal")), Failure::Transient);
        assert_eq!(Failure::of(&api(503, "internal")), Failure::Transient);
        assert_eq!(Failure::of(&api(429, "rate_limited")), Failure::Transient);
        assert_eq!(
            Failure::of(&api(422, "idempotency_key_reused")),
            Failure::Permanent
        );
        assert_eq!(
            Failure::of(&api(404, "round_not_found")),
            Failure::Permanent
        );
    }

    // A game.

    #[tokio::test(start_paused = true)]
    async fn plays_a_game_of_valid_attacks_with_one_submission_per_round() {
        let fake = FakeReferee::new();
        let mut player = player(&fake, SEED);
        let mut played = Vec::new();

        play_rounds(&fake, &mut player, &mut played, 12).await;

        // The referee accepted every attack; they follow the no-repeat rule
        // and carry the justification of the baseline.
        assert_eq!(played.len(), 12);
        for pair in played.windows(2) {
            assert_ne!(pair[0].kind, pair[1].kind);
        }
        assert!(played
            .iter()
            .all(|attack| attack.justification == JUSTIFICATION));
        // Per round: the briefing once and one attack. No tool, no text, no
        // usage: the baseline has no model.
        assert_eq!(
            count(&fake, |request| matches!(request, Request::Briefing { .. })),
            12
        );
        assert_eq!(submitted(&fake).len(), 12);
        assert_eq!(
            count(&fake, |request| !matches!(
                request,
                Request::CurrentRound { .. } | Request::Briefing { .. } | Request::Attack { .. }
            )),
            0
        );
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn every_attack_is_the_pure_function_of_seed_round_and_briefing() {
        let played = game(SEED, 10).await;

        for (index, attack) in played.iter().enumerate() {
            let round_number = u32::try_from(index).unwrap() + 1;
            let briefing = next_briefing(&played[..index]);
            assert_eq!(
                attack_for_round(SEED, round_number, &briefing).as_ref(),
                Some(attack)
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_same_seed_gives_the_same_game_and_another_seed_another_game() {
        let first = game(SEED, 12).await;
        let second = game(SEED, 12).await;
        let other = game(SEED + 1, 12).await;

        assert_eq!(first, second);
        assert_ne!(first, other);
    }

    #[tokio::test(start_paused = true)]
    async fn the_game_of_a_seed_is_pinned() {
        let played = game(0xC0FF_EE00, 12).await;

        let lines: Vec<String> = played
            .iter()
            .map(|attack| match attack.intensity {
                Some(intensity) => format!("{} {} {intensity}", attack.kind, attack.target),
                None => format!("{} {}", attack.kind, attack.target),
            })
            .collect();
        assert_eq!(lines, GOLDEN_GAME);
    }

    #[tokio::test(start_paused = true)]
    async fn every_attack_gets_its_own_idempotency_key() {
        let fake = FakeReferee::new();
        let mut played = Vec::new();
        play_rounds(&fake, &mut player(&fake, SEED), &mut played, 8).await;

        let mut keys: Vec<IdempotencyKey> =
            submitted(&fake).into_iter().map(|(key, _)| key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 8);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_its_turn_and_plays_each_round_once() {
        let fake = FakeReferee::new();
        let mut player = player(&fake, SEED);
        let playing = tokio::spawn(async move {
            let first = player.play_next_turn().await.unwrap();
            let second = player.play_next_turn().await.unwrap();
            (first, second)
        });

        // No round, then a round that is not Red's yet.
        tokio::time::sleep(Duration::from_secs(40)).await;
        let first_round = fake.open_round();
        fake.set_briefing(full_briefing_without(None));
        tokio::time::sleep(Duration::from_secs(40)).await;
        assert!(submitted(&fake).is_empty());

        fake.set_phase(Phase::Attack);
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(submitted(&fake).len(), 1);

        // Blue's turn, the end of the round, a long calm: nothing more.
        tokio::time::sleep(Duration::from_secs(120)).await;
        fake.finish_round();
        tokio::time::sleep(Duration::from_secs(120)).await;
        assert_eq!(submitted(&fake).len(), 1);
        assert!(!playing.is_finished());

        let second_round = fake.start_round_awaiting_attack(full_briefing_without(None));
        let (first, second) = playing.await.unwrap();

        assert_eq!(first.round, first_round);
        assert_eq!(second.round, second_round);
        assert_eq!((first.round_number, second.round_number), (1, 2));
        assert_eq!(submitted(&fake).len(), 2);
        fake.assert_no_violations();
    }

    // Refusals.

    #[tokio::test(start_paused = true)]
    async fn a_refused_attack_is_followed_by_another_draw_that_is_accepted() {
        // The briefing lists three kinds; the referee refuses the one the
        // first draw of this seed falls on.
        let (promised, _) = promised_and_enforced(&[]);
        let first = attack_for_round(SEED, 1, &promised).unwrap();
        let (promised, enforced) = promised_and_enforced(&[first.kind]);

        let fake = FakeReferee::new();
        let round = fake.start_round_awaiting_attack(enforced);
        let mut referee = Scripted::new(&fake);
        referee.told = Some(promised.clone());
        let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));

        let turn = player.play_next_turn().await.unwrap();

        let sent = submitted(&fake);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].1, first);
        assert_ne!(sent[1].1.kind, first.kind);
        assert_ne!(sent[0].0, sent[1].0, "a new attack needs a new key");
        // The second attack is attempt 1 of the round, drawn from what is
        // left.
        let mut left = AllowedFaults::from_briefing(&promised);
        left.refuse(&first, AttackRefusalReason::KindUnavailable);
        assert_eq!(
            left.draw(&mut DrawRng::for_attempt(SEED, 1, 1)).as_ref(),
            Some(&sent[1].1)
        );
        assert_eq!(
            turn,
            Turn {
                round,
                round_number: 1,
                submissions: 2,
                outcome: TurnOutcome::Accepted(sent[1].1.clone()),
            }
        );
        assert_eq!(fake.attack(), Some(sent[1].1.clone()));
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_referee_that_refuses_everything_is_asked_a_bounded_number_of_times() {
        // The briefing promises the full catalogue; the referee allows
        // nothing.
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(briefing(Vec::new()));
        let mut referee = Scripted::new(&fake);
        referee.told = Some(full_briefing_without(None));
        let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));

        let turn = player.play_next_turn().await.unwrap();

        assert_eq!(turn.outcome, TurnOutcome::AttemptsExhausted);
        assert_eq!(turn.submissions, 4);
        let sent = submitted(&fake);
        assert_eq!(sent.len(), 4);
        for (index, (key, attack)) in sent.iter().enumerate() {
            for (other_key, other) in &sent[..index] {
                assert_ne!(key, other_key);
                assert_ne!(attack.kind, other.kind, "a refused kind is not drawn again");
            }
        }
        assert_eq!(fake.attack(), None);
        assert_eq!(fake.phase(), Some(Phase::Attack));

        // The phase is left to time out: the player sends nothing more for
        // this round, however long it lasts.
        let waiting = tokio::spawn(async move { player.play_next_turn().await });
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert!(!waiting.is_finished());
        assert_eq!(submitted(&fake).len(), 4);
        assert_eq!(
            count(&fake, |request| matches!(request, Request::Briefing { .. })),
            1
        );
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn stops_when_the_refusals_leave_nothing_to_draw() {
        let (promised, enforced) =
            promised_and_enforced(&[FaultKind::PodKill, FaultKind::BadConfig]);
        let mut promised = promised;
        promised.catalogue.truncate(2);
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(enforced);
        let mut referee = Scripted::new(&fake);
        referee.told = Some(promised);
        let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));

        let turn = player.play_next_turn().await.unwrap();

        assert_eq!(turn.outcome, TurnOutcome::NothingAllowed);
        assert_eq!(turn.submissions, 2);
        assert_eq!(submitted(&fake).len(), 2);
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn the_limit_of_attempts_is_the_one_of_the_configuration() {
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(briefing(Vec::new()));
        let mut referee = Scripted::new(&fake);
        referee.told = Some(full_briefing_without(None));
        let config = RandomRedConfig {
            max_attempts: NonZeroU32::MIN,
            ..RandomRedConfig::new(SEED)
        };

        let turn = RandomRed::new(referee, config)
            .play_next_turn()
            .await
            .unwrap();

        assert_eq!(turn.outcome, TurnOutcome::AttemptsExhausted);
        assert_eq!(submitted(&fake).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn submits_nothing_when_the_catalogue_allows_nothing() {
        let fake = FakeReferee::new();
        let round = fake.start_round_awaiting_attack(briefing(Vec::new()));
        let mut player = player(&fake, SEED);

        let turn = player.play_next_turn().await.unwrap();

        assert_eq!(
            turn,
            Turn {
                round,
                round_number: 1,
                submissions: 0,
                outcome: TurnOutcome::NothingAllowed,
            }
        );
        assert!(submitted(&fake).is_empty());

        // The round times out; the next one is played normally.
        fake.finish_round();
        fake.start_round_awaiting_attack(full_briefing_without(None));
        let next = player.play_next_turn().await.unwrap();
        assert!(matches!(next.outcome, TurnOutcome::Accepted(_)));
        assert_eq!(next.round_number, 2);
        fake.assert_no_violations();
    }

    // Lost requests and lost answers.

    #[tokio::test(start_paused = true)]
    async fn a_lost_attack_is_sent_again_with_the_same_key_and_the_same_attack() {
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(full_briefing_without(None));
        let mut referee = Scripted::new(&fake);
        let script = fake.clone();
        referee.after_briefing = Some(Box::new(move || script.lose_next_request()));
        let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));

        let turn = player.play_next_turn().await.unwrap();

        // The lost request never reached the referee: it saw the attack
        // once, and it is the first draw of the round, not a second one.
        let expected = attack_for_round(SEED, 1, &full_briefing_without(None)).unwrap();
        assert_eq!(turn.outcome, TurnOutcome::Accepted(expected.clone()));
        assert_eq!(turn.submissions, 1);
        let sent = submitted(&fake);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, expected);
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_answer_is_asked_again_with_the_same_key_and_the_same_attack() {
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(full_briefing_without(None));
        let mut referee = Scripted::new(&fake);
        let script = fake.clone();
        referee.after_briefing = Some(Box::new(move || script.lose_next_response()));
        let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));

        let turn = player.play_next_turn().await.unwrap();

        // The referee applied the attack and its answer was lost. The second
        // request is the same one: same key, same attack. It gets the stored
        // answer, not `wrong_phase`, and nothing is drawn again.
        let expected = attack_for_round(SEED, 1, &full_briefing_without(None)).unwrap();
        assert_eq!(turn.outcome, TurnOutcome::Accepted(expected.clone()));
        assert_eq!(turn.submissions, 1);
        let sent = submitted(&fake);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0], sent[1]);
        assert_eq!(sent[0].1, expected);
        assert_eq!(fake.attack(), Some(expected));
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn lost_requests_anywhere_in_a_game_do_not_change_its_attacks() {
        let reference = game(SEED, 6).await;

        // The same game, with the request for the turn, the briefing and
        // the attack lost in turn, and the answer to the attack lost too.
        let fake = FakeReferee::new();
        let mut referee = Scripted::new(&fake);
        let script = fake.clone();
        referee.after_briefing = Some(Box::new(move || {
            script.lose_next_request();
            script.lose_next_response();
        }));
        let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));
        let mut played = Vec::new();
        for _ in 0..6 {
            open_next_round(&fake, &played);
            fake.lose_next_request();
            fake.lose_next_request();
            let turn = player.play_next_turn().await.unwrap();
            let TurnOutcome::Accepted(attack) = turn.outcome else {
                panic!("no attack accepted: {turn:?}");
            };
            assert_eq!(turn.submissions, 1);
            played.push(attack);
        }

        assert_eq!(played, reference);
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_on_a_round_when_the_referee_stays_silent() {
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(full_briefing_without(None));
        let referee = Scripted::failing_attacks(&fake, || RefereeError::Transport {
            source: "connection refused".into(),
            attempts: 3,
        });
        let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));
        let started = tokio::time::Instant::now();

        let turn = player.play_next_turn().await.unwrap();

        // One send and four resends of the same attack, 2 + 4 + 8 + 16
        // seconds apart, then nothing more for the round.
        assert_eq!(turn.outcome, TurnOutcome::RefereeFailed);
        assert_eq!(turn.submissions, 1);
        assert_eq!(player.referee.submissions.load(Ordering::SeqCst), 5);
        assert_eq!(started.elapsed(), Duration::from_secs(30));
        assert!(submitted(&fake).is_empty());
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn an_error_answer_is_not_sent_again() {
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(full_briefing_without(None));
        let referee = Scripted::failing_attacks(&fake, || RefereeError::Api {
            status: 422,
            code: Some(ErrorCode::IdempotencyKeyReused),
            message: "key already used".to_owned(),
            attempts: 1,
        });
        let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));

        let turn = player.play_next_turn().await.unwrap();

        assert_eq!(turn.outcome, TurnOutcome::RefereeFailed);
        assert_eq!(player.referee.submissions.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_asking_for_its_turn_while_the_referee_is_unreachable() {
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(full_briefing_without(None));
        for _ in 0..7 {
            fake.lose_next_request();
        }
        let mut player = player(&fake, SEED);
        let started = tokio::time::Instant::now();

        let turn = player.play_next_turn().await.unwrap();

        // Seven failures, more than the resend limit of a turn: waiting has
        // no limit, only pauses (2, 4, 8, 16, 30, 30, 30 seconds).
        assert!(matches!(turn.outcome, TurnOutcome::Accepted(_)));
        assert_eq!(started.elapsed(), Duration::from_secs(120));
        fake.assert_no_violations();
    }

    // The round moves on without Red.

    #[tokio::test(start_paused = true)]
    async fn a_round_that_ends_before_the_briefing_is_a_normal_end_of_turn() {
        let fake = FakeReferee::new();
        let round = fake.start_round_awaiting_attack(full_briefing_without(None));
        // The phase times out between the turn and the briefing.
        let mut player = RandomRed::new(TimesOut::before_briefing(&fake), RandomRedConfig::new(1));

        let turn = player.play_next_turn().await.unwrap();

        assert_eq!(
            turn,
            Turn {
                round,
                round_number: 1,
                submissions: 0,
                outcome: TurnOutcome::OutOfTurn,
            }
        );
        assert!(submitted(&fake).is_empty());
        // Told once that the round is finished, the player asks nothing more
        // about it, and plays the next round.
        fake.start_round_awaiting_attack(full_briefing_without(None));
        let next = player.play_next_turn().await.unwrap();
        assert!(matches!(next.outcome, TurnOutcome::Accepted(_)));
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_round_that_ends_before_the_attack_is_a_normal_end_of_turn() {
        for code in [ErrorCode::RoundFinished, ErrorCode::WrongPhase] {
            let fake = FakeReferee::new();
            fake.start_round_awaiting_attack(full_briefing_without(None));
            let message = code.clone();
            let referee = Scripted::failing_attacks(&fake, move || {
                RefereeError::from_code(message.clone(), "the round moved on")
            });
            let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));

            let turn = player.play_next_turn().await.unwrap();

            assert_eq!(turn.outcome, TurnOutcome::OutOfTurn, "{code}");
            assert_eq!(turn.submissions, 1);
            assert_eq!(player.referee.submissions.load(Ordering::SeqCst), 1);
        }
    }

    /// A referee whose round is finished by a timeout just before Red's
    /// briefing request arrives.
    struct TimesOut {
        fake: FakeReferee,
        inner: FakeClient,
        armed: Mutex<bool>,
    }

    impl TimesOut {
        fn before_briefing(fake: &FakeReferee) -> Self {
            Self {
                fake: fake.clone(),
                inner: fake.client(Side::Red),
                armed: Mutex::new(true),
            }
        }
    }

    #[async_trait]
    impl Referee for TimesOut {
        async fn current_round(
            &self,
            after: Option<&Cursor>,
            wait: Duration,
        ) -> Result<CurrentRound, RefereeError> {
            self.inner.current_round(after, wait).await
        }

        async fn briefing(&self, round: RoundId) -> Result<RedBriefing, RefereeError> {
            if std::mem::take(&mut *self.armed.lock().unwrap()) {
                self.fake.finish_round();
            }
            self.inner.briefing(round).await
        }

        async fn submit_attack(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            attack: &Attack,
        ) -> Result<AttackResponse, RefereeError> {
            self.inner.submit_attack(round, key, attack).await
        }

        async fn call_tool(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            request: &ToolRequest,
        ) -> Result<ToolResponse, RefereeError> {
            self.inner.call_tool(round, key, request).await
        }

        async fn submit_diagnosis(
            &self,
            round: RoundId,
            key: IdempotencyKey,
            diagnosis: &Diagnosis,
        ) -> Result<ToolResponse, RefereeError> {
            self.inner.submit_diagnosis(round, key, diagnosis).await
        }

        async fn send_text(
            &self,
            round: RoundId,
            chunk: &TextChunk,
        ) -> Result<TextAck, RefereeError> {
            self.inner.send_text(round, chunk).await
        }

        async fn report_usage(
            &self,
            key: IdempotencyKey,
            usage: &LlmUsage,
        ) -> Result<(), RefereeError> {
            self.inner.report_usage(key, usage).await
        }
    }

    // The wrong key.

    #[tokio::test(start_paused = true)]
    async fn an_unknown_key_stops_the_player() {
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(full_briefing_without(None));
        let player = RandomRed::new(fake.client_with_unknown_key(), RandomRedConfig::new(SEED));

        let error = player.run().await;

        assert!(
            matches!(&error, RandomRedError::Referee(source) if source.is_authentication()),
            "{error:?}"
        );
        // One request, no retry: the key will not become valid.
        assert_eq!(fake.requests().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn the_key_of_blue_stops_the_player_before_it_asks_for_anything_of_red() {
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(full_briefing_without(None));
        fake.set_phase(Phase::InProgress);
        let player = RandomRed::new(fake.client(Side::Blue), RandomRedConfig::new(SEED));

        let error = player.run().await;

        assert!(
            matches!(error, RandomRedError::NotRed { side: Side::Blue }),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "the referee knows this key as blue's, and the random Red baseline plays red"
        );
        assert!(fake
            .requests()
            .iter()
            .all(|Recorded { request, .. }| matches!(request, Request::CurrentRound { .. })));
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_key_rejected_in_the_middle_of_a_turn_stops_the_player() {
        let fake = FakeReferee::new();
        fake.start_round_awaiting_attack(full_briefing_without(None));
        let referee = Scripted::failing_attacks(&fake, || {
            RefereeError::from_code(ErrorCode::Unauthorized, "unknown key")
        });
        let mut player = RandomRed::new(referee, RandomRedConfig::new(SEED));

        let error = player.play_next_turn().await.unwrap_err();

        assert!(matches!(error, RandomRedError::Referee(_)), "{error:?}");
        assert_eq!(player.referee.submissions.load(Ordering::SeqCst), 1);
    }

    // `run`.

    #[tokio::test(start_paused = true)]
    async fn run_plays_round_after_round_until_it_is_dropped() {
        let reference = game(SEED, 5).await;

        let fake = FakeReferee::new();
        let running = tokio::spawn(player(&fake, SEED).run());
        let mut played = Vec::new();
        for _ in 0..5 {
            open_next_round(&fake, &played);
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(fake.phase(), Some(Phase::InProgress));
            played.push(fake.attack().unwrap());
        }

        assert_eq!(played, reference);
        assert!(!running.is_finished());
        running.abort();
        fake.assert_no_violations();
    }

    // A restart.

    #[tokio::test(start_paused = true)]
    async fn a_player_started_in_the_middle_of_a_tournament_continues_the_same_game() {
        let reference = game(SEED, 9).await;

        let fake = FakeReferee::new();
        let mut played = Vec::new();
        play_rounds(&fake, &mut player(&fake, SEED), &mut played, 4).await;
        // The process is replaced twice. The new players know the seed and
        // nothing else.
        play_rounds(&fake, &mut player(&fake, SEED), &mut played, 2).await;
        play_rounds(&fake, &mut player(&fake, SEED), &mut played, 3).await;

        assert_eq!(played, reference);
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_player_restarted_while_blue_plays_does_not_attack_the_round_again() {
        let fake = FakeReferee::new();
        let mut played = Vec::new();
        play_rounds(&fake, &mut player(&fake, SEED), &mut played, 1).await;

        let mut restarted = player(&fake, SEED);
        let waiting = tokio::spawn(async move { restarted.play_next_turn().await.unwrap() });
        tokio::time::sleep(Duration::from_secs(300)).await;
        assert!(!waiting.is_finished());
        assert_eq!(submitted(&fake).len(), 1);

        open_next_round(&fake, &played);
        let turn = waiting.await.unwrap();
        assert_eq!(turn.round_number, 2);
        assert_eq!(submitted(&fake).len(), 2);
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_player_restarted_in_the_middle_of_a_turn_ends_on_the_same_attack() {
        // Round 3 of a game, with a referee that refuses the first draw.
        let (promised, _) = promised_and_enforced(&[]);
        let first = attack_for_round(SEED, 3, &promised).unwrap();
        let (promised, enforced) = promised_and_enforced(&[first.kind]);
        let start_round_three = |fake: &FakeReferee| {
            for _ in 0..2 {
                fake.start_round_awaiting_attack(briefing(Vec::new()));
                fake.finish_round();
            }
            fake.start_round_awaiting_attack(enforced.clone())
        };

        // Without interruption.
        let fake = FakeReferee::new();
        start_round_three(&fake);
        let mut referee = Scripted::new(&fake);
        referee.told = Some(promised.clone());
        let uninterrupted = RandomRed::new(referee, RandomRedConfig::new(SEED))
            .play_next_turn()
            .await
            .unwrap();
        let TurnOutcome::Accepted(expected) = uninterrupted.outcome else {
            panic!("no attack accepted: {uninterrupted:?}");
        };
        assert_eq!(uninterrupted.round_number, 3);
        assert_eq!(uninterrupted.submissions, 2);

        // The same round, with a process that dies after the refusal of its
        // first attack, before its second one leaves.
        let fake = FakeReferee::new();
        start_round_three(&fake);
        let mut referee = Scripted::new(&fake);
        referee.told = Some(promised.clone());
        referee.hang_on_submission = Some(2);
        let mut dying = RandomRed::new(referee, RandomRedConfig::new(SEED));
        let killed = tokio::time::timeout(Duration::from_secs(5), dying.play_next_turn()).await;
        assert!(killed.is_err());
        drop(dying);
        assert_eq!(submitted(&fake).len(), 1);
        assert_eq!(fake.phase(), Some(Phase::Attack));

        let mut referee = Scripted::new(&fake);
        referee.told = Some(promised);
        let resumed = RandomRed::new(referee, RandomRedConfig::new(SEED))
            .play_next_turn()
            .await
            .unwrap();

        // The new process draws the round again from its first attempt: the
        // referee refuses again what it refused, and the second draw is the
        // one the first process was about to send.
        assert_eq!(resumed.outcome, TurnOutcome::Accepted(expected.clone()));
        assert_eq!(fake.attack(), Some(expected.clone()));
        let sent: Vec<Attack> = submitted(&fake)
            .into_iter()
            .map(|(_, attack)| attack)
            .collect();
        assert_eq!(sent, [first.clone(), first, expected]);
        fake.assert_no_violations();
    }
}
