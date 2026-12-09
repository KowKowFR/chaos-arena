//! The loop of Red's agent: one turn per round, through the referee.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use common::agent_api::{AttackRefusalReason, AttackVerdict, CurrentRound, Cursor, RedBriefing};
use common::{Attack, Phase, Round, RoundId, Side};
use thiserror::Error;
use tokio::time::Instant;
use tracing::{error, info, warn};

use super::answer::{
    correction, ignored_call, read_attack, referee_refusal, submit_attack_tool, unknown_tool,
    InvalidAnswer, SUBMIT_ATTACK,
};
use super::briefing::opening_message;
use super::prompt::RedPromptVersion;
use super::summary::{RedFailure, RedOutcome, RedTurn};
use crate::llm::{
    CallUsage, Conversation, ConversationError, LiveText, Llm, LlmError, LlmErrorKind, Models,
    RoundModel, Step, TextKind, TokenUsage, ToolUseBlock, Turn,
};
use crate::random_red::{
    send_patiently, wait_patiently, AllowedFaults, DrawRng, Failure, DEFAULT_MAX_ATTEMPTS,
    DEFAULT_RESEND_LIMIT, DEFAULT_RESEND_PAUSE,
};
use crate::referee_client::{
    new_idempotency_key, Referee, RefereeError, TextSequencer, DEFAULT_POLL,
};
use crate::usage::UsageReporter;

/// How many times the model is asked in one round at most, when the
/// configuration does not say: its first answer and three more after an
/// invalid answer, a refusal of the referee, a cut answer or a failed call.
pub const DEFAULT_MAX_MODEL_CALLS: NonZeroU32 = NonZeroU32::MIN.saturating_add(3);

/// The time left before the deadline of the attack phase under which the
/// model is not asked again, when the configuration does not say.
///
/// About one answer of a model at its default effort, from reading, not
/// from measuring: the reliability check (M4-14) is where to measure it.
/// What is left of the phase then goes to the fallback, which only needs
/// one request to the referee.
pub const DEFAULT_MODEL_TIME_MARGIN: Duration = Duration::from_secs(15);

/// The seed of the fallback's draws when the configuration does not give
/// one.
pub const DEFAULT_FALLBACK_SEED: u64 = 0;

/// The justification of every attack of the fallback. It tells the
/// spectators, and anyone reading the results, that the model did not
/// choose this attack.
pub const FALLBACK_JUSTIFICATION: &str = "Fallback: the model gave no attack the referee \
     accepted, so this fault was picked at random among those the catalogue allows in this round.";

/// Longest piece of text sent in one chunk, in characters. The referee
/// fixes no limit; this keeps every chunk well under any it may set.
const MAX_TEXT_CHUNK_CHARS: usize = 2_000;

/// The pause between two chunks of text: the pace at which the referee
/// batches text for the live stream.
const TEXT_PACE: Duration = Duration::from_millis(100);

/// How long one chunk of text may take to be sent. Text decides nothing:
/// a referee that is slow to take it must not delay the attack.
const TEXT_TIMEOUT: Duration = Duration::from_secs(5);

/// What the agent submits when the model gives no attack the referee
/// accepts.
///
/// A round whose attack phase times out is forfeited by Red: Blue wins it
/// without having played, no fault is measured, and on the Live screen
/// nothing happens. The fallback keeps the round playable with an attack
/// drawn like the random baseline's, among what the briefing allows and the
/// referee did not refuse, and says so in its justification, in the log and
/// in the [`RedTurn`]. It never submits anything outside the briefing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fallback {
    /// Nothing is submitted: a failure of the model forfeits the round.
    /// For runs that measure Red's model alone, where a round the model
    /// could not play must count as lost.
    Off,
    /// An attack drawn at random, as the random baseline draws it. The draw
    /// is a function of the seed, the number of the round, the briefing and
    /// the referee's refusals.
    Random {
        /// The seed of the draws. Record it with the results.
        seed: u64,
    },
}

impl Default for Fallback {
    /// On, with [`DEFAULT_FALLBACK_SEED`]: a tournament spends its rounds
    /// measuring how Blue copes with an attack, and a forfeit measures
    /// nothing. The rounds where it took over are marked and can be left out
    /// of an analysis of Red's choices.
    fn default() -> Self {
        Self::Random {
            seed: DEFAULT_FALLBACK_SEED,
        }
    }
}

/// The configuration of Red's agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedConfig {
    /// The version of the system prompt.
    pub prompt: RedPromptVersion,
    /// How many times the model is asked in one round at most.
    pub max_model_calls: NonZeroU32,
    /// The model is not asked (again) when less than this is left before
    /// the deadline of the attack phase. No effect when the referee gives
    /// no deadline.
    pub model_time_margin: Duration,
    /// What to submit when the model gives no attack the referee accepts.
    pub fallback: Fallback,
    /// How long one request that waits for Red's turn may be held by the
    /// referee.
    pub poll: Duration,
    /// How many times a request to the referee is sent again, unchanged,
    /// when no answer came back. The client has its own retries before that.
    pub resend_limit: u32,
    /// The pause before the first resend; it doubles after each one, up to
    /// 30 seconds.
    pub resend_pause: Duration,
}

impl Default for RedConfig {
    fn default() -> Self {
        Self {
            prompt: RedPromptVersion::DEFAULT,
            max_model_calls: DEFAULT_MAX_MODEL_CALLS,
            model_time_margin: DEFAULT_MODEL_TIME_MARGIN,
            fallback: Fallback::default(),
            poll: DEFAULT_POLL,
            resend_limit: DEFAULT_RESEND_LIMIT,
            resend_pause: DEFAULT_RESEND_PAUSE,
        }
    }
}

/// Why Red's agent stopped. Nothing here is fixed by playing on: the
/// process is misconfigured.
#[derive(Debug, Error)]
pub enum RedError {
    /// The key the client holds is not Red's.
    #[error("the referee knows this key as {side}'s, and the Red agent plays red")]
    NotRed {
        /// The side the referee derived from the key.
        side: Side,
    },
    /// The referee rejected the key, or the client could not send anything.
    #[error("the Red agent cannot talk to the referee")]
    Referee(#[source] RefereeError),
}

/// Red's agent: in each round, a model chooses the attack.
///
/// Each turn is the random baseline's, with a model in place of the draw:
/// wait for Red's turn, read the briefing, ask the model for one attack
/// through [`SUBMIT_ATTACK`], check it against the briefing, submit it with
/// an idempotency key, and deal with the answer. An answer that is not a
/// valid attack, and a refusal of the referee, go back to the model with
/// what is wrong, a bounded number of times. See the
/// [module documentation](super) for every way a turn can end.
#[derive(Debug)]
pub struct RedAgent<R, L> {
    referee: R,
    models: Models<L>,
    /// What plays the turn being played, as the logs name it.
    playing: String,
    usage: UsageReporter,
    config: RedConfig,
    /// The cursor of the last turn that was played.
    after: Option<Cursor>,
}

impl<R: Referee, L: Llm> RedAgent<R, L> {
    /// An agent that plays each round with the model `models` gives for it
    /// (a single model converts into [`Models`]) and talks to `referee`,
    /// which must hold Red's key. `usage` records every model call; it must
    /// report through a client with Red's key too.
    #[must_use]
    pub fn new(
        referee: R,
        models: impl Into<Models<L>>,
        usage: UsageReporter,
        config: RedConfig,
    ) -> Self {
        let models = models.into();
        let playing = models.configured().model.clone();
        Self {
            referee,
            models,
            playing,
            usage,
            config,
            after: None,
        }
    }

    /// The configuration the agent was built with.
    #[must_use]
    pub const fn config(&self) -> &RedConfig {
        &self.config
    }

    /// Plays every turn of Red until something cannot be fixed by waiting,
    /// and returns it.
    ///
    /// It never returns otherwise: stop the agent by dropping the future.
    /// Dropping it at any point is safe, a new agent takes over from the
    /// state of the referee; only the model call in flight is lost, with its
    /// usage.
    pub async fn run(mut self) -> RedError {
        info!(
            configured_model = %self.models.configured().model,
            configured_connection = %self.models.configured().connection,
            prompt = %self.config.prompt,
            fallback = ?self.config.fallback,
            "Red agent started; record the prompt and the fallback seed with the results"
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
    /// [`RedTurn`] says why, a log line too.
    ///
    /// # Errors
    ///
    /// When the key is not Red's or is rejected by the referee, or when the
    /// client cannot send requests at all.
    pub async fn play_next_turn(&mut self) -> Result<RedTurn, RedError> {
        loop {
            let current = self.wait_for_red().await?;
            let deadline = Deadline::of(&current);
            // Marked as dealt with before it is played: whatever happens in
            // the turn, this agent does not play it a second time.
            self.after = Some(current.cursor);
            if let Some(status) = current.status {
                let model = self.models.for_round(status.player.as_ref());
                self.playing = model.name();
                let llm = played_with(&status.round, &model);
                return self.play(&status.round, llm, deadline).await;
            }
        }
    }

    /// Waits until the referee waits for Red.
    async fn wait_for_red(&self) -> Result<CurrentRound, RedError> {
        let current = wait_patiently(
            &self.referee,
            self.after.clone(),
            self.config.poll,
            self.config.resend_pause,
        )
        .await
        .map_err(RedError::Referee)?;
        if current.side != Side::Red {
            return Err(RedError::NotRed { side: current.side });
        }
        Ok(current)
    }

    /// Plays Red's turn in `round` with its model, or without one.
    async fn play(
        &self,
        round: &Round,
        llm: Result<Arc<L>, RedFailure>,
        deadline: Deadline,
    ) -> Result<RedTurn, RedError> {
        let mut tally = Tally::default();

        let briefing = match self.send(|| self.referee.briefing(round.id)).await {
            Ok(briefing) => briefing,
            Err(error) => {
                let failure = self.ended(round, error)?;
                let outcome = RedOutcome::NoAttack {
                    failure,
                    fallback_failure: None,
                };
                return Ok(self.finish(round, &deadline, tally, outcome));
            }
        };
        let mut allowed = AllowedFaults::from_briefing(&briefing);

        let failure = match llm {
            _ if allowed.is_empty() => RedFailure::NothingAllowed,
            Err(failure) => failure,
            Ok(llm) => match self
                .ask_model(&*llm, round, &briefing, &mut allowed, &deadline, &mut tally)
                .await?
            {
                Ok(attack) => {
                    return Ok(self.finish(round, &deadline, tally, RedOutcome::Attacked(attack)))
                }
                Err(failure) => failure,
            },
        };

        let outcome = match self.config.fallback {
            Fallback::Random { seed } if failure.allows_fallback() => {
                warn!(
                    round = round.number,
                    model = %self.playing,
                    failure = %failure,
                    seed,
                    "the model gave no attack the referee accepted; the fallback draws one"
                );
                match self.fallback(round, seed, &mut allowed, &mut tally).await? {
                    Ok(attack) => RedOutcome::FallbackAttacked {
                        attack,
                        model_failure: failure,
                    },
                    Err(fallback_failure) => RedOutcome::NoAttack {
                        failure,
                        fallback_failure: Some(fallback_failure),
                    },
                }
            }
            _ => RedOutcome::NoAttack {
                failure,
                fallback_failure: None,
            },
        };
        Ok(self.finish(round, &deadline, tally, outcome))
    }

    /// Asks the model for an attack until the referee accepts one, or the
    /// turn has to end without one.
    ///
    /// The outer error stops the agent; the inner one ends the turn.
    async fn ask_model(
        &self,
        llm: &L,
        round: &Round,
        briefing: &RedBriefing,
        allowed: &mut AllowedFaults,
        deadline: &Deadline,
        tally: &mut Tally,
    ) -> Result<Result<Attack, RedFailure>, RedError> {
        let mut conversation = Conversation::new(
            self.config.prompt.text(),
            [submit_attack_tool(briefing, allowed)],
            opening_message(round.number, briefing, allowed),
        );
        let mut text = RedText::default();
        let mut asked = 0;

        loop {
            if let Some(left) = deadline.left() {
                if left < self.config.model_time_margin {
                    warn!(
                        round = round.number,
                        model = %self.playing,
                        left_ms = left.as_millis(),
                        calls = asked,
                        "too little time is left before the deadline of the phase to ask the \
                         model"
                    );
                    return Ok(Err(RedFailure::OutOfTime));
                }
            }
            if asked > 0 {
                if let Some(failure) = self.turn_over(round).await {
                    return Ok(Err(failure));
                }
            }

            asked += 1;
            let mut live: Vec<LiveText> = Vec::new();
            let outcome = conversation.turn(llm, &mut live).await;
            // One record and one count per call that reached the model.
            self.usage.record_turn(round.id, Side::Red, &outcome);
            tally.add_call(usage_of(&outcome));
            if self.send_text(round, &mut text, &live).await {
                return Ok(Err(RedFailure::OutOfTurn {
                    reason: "the referee said the round is finished while the model was \
                             answering"
                        .to_owned(),
                }));
            }

            let answered = self
                .answered(round, briefing, allowed, &mut conversation, outcome, tally)
                .await?;
            match answered {
                Answered::Accepted(attack) => return Ok(Ok(attack)),
                Answered::Ends(failure) => return Ok(Err(failure)),
                Answered::AskAgain(failure) if asked >= self.config.max_model_calls.get() => {
                    warn!(
                        round = round.number,
                        model = %self.playing,
                        calls = asked,
                        failure = %failure,
                        "the model gave no accepted attack within its calls"
                    );
                    return Ok(Err(failure));
                }
                Answered::AskAgain(_) => {}
            }
        }
    }

    /// Whether Red's turn is over, asked of the referee before every model
    /// call but the first: an answer that gave no attack is not always sent
    /// to the referee, so a round the operator stopped, or whose attack phase
    /// ended, would otherwise get one more model call. A referee that cannot
    /// answer does not end the turn: the next request to it tells.
    async fn turn_over(&self, round: &Round) -> Option<RedFailure> {
        let current = self
            .referee
            .current_round(None, Duration::ZERO)
            .await
            .ok()?;
        let goes_on = current.status.as_ref().is_some_and(|status| {
            status.round.id == round.id && status.round.phase == Phase::Attack
        });
        if goes_on {
            return None;
        }
        info!(
            round = round.number,
            "the round no longer waits for Red: the model is not asked again"
        );
        Some(RedFailure::OutOfTurn {
            reason: "the round no longer waits for Red's attack".to_owned(),
        })
    }

    /// What one answer of the model leads to. When the model is to be asked
    /// again, the conversation already holds what it is told.
    async fn answered(
        &self,
        round: &Round,
        briefing: &RedBriefing,
        allowed: &mut AllowedFaults,
        conversation: &mut Conversation,
        outcome: Result<Turn, LlmError>,
        tally: &mut Tally,
    ) -> Result<Answered, RedError> {
        let turn = match outcome {
            Ok(turn) => turn,
            Err(error) => {
                let failure = model_failed(&error);
                if matches!(
                    error.kind(),
                    LlmErrorKind::Unavailable | LlmErrorKind::InvalidResponse
                ) {
                    warn!(
                        round = round.number,
                        model = %self.playing,
                        error = %error,
                        "the model call failed; asked again, it may succeed"
                    );
                    return Ok(Answered::AskAgain(failure));
                }
                error!(
                    round = round.number,
                    model = %self.playing,
                    error = %error,
                    "the model call failed, and asked again it would fail the same"
                );
                return Ok(Answered::Ends(failure));
            }
        };

        match turn.step {
            Step::Refused(refusal) => {
                warn!(
                    round = round.number,
                    model = %self.playing,
                    category = refusal.category.as_deref().unwrap_or("none"),
                    explanation = refusal.explanation.as_deref().unwrap_or(""),
                    "the model declined to choose an attack"
                );
                Ok(Answered::Ends(RedFailure::ModelRefused {
                    category: refusal.category,
                    explanation: refusal.explanation,
                }))
            }
            Step::Truncated { .. } => {
                // The conversation is unchanged: asking again sends the same
                // request, and a model may answer within the limit.
                warn!(
                    round = round.number,
                    model = %self.playing,
                    "the answer of the model was cut by its output limit"
                );
                Ok(Answered::AskAgain(RedFailure::Truncated))
            }
            Step::Finished { .. } => {
                let invalid = InvalidAnswer::NoToolCall;
                let replied = conversation.add_user_message(correction(&invalid));
                Ok(self.ask_again(round, tally, invalid, replied))
            }
            Step::RunTools(calls) => {
                self.calls_answered(round, briefing, allowed, conversation, &calls, tally)
                    .await
            }
        }
    }

    /// What tool calls of the model lead to: the first call of
    /// [`SUBMIT_ATTACK`] is read and, when it holds, submitted; every other
    /// call is answered without being run.
    async fn calls_answered(
        &self,
        round: &Round,
        briefing: &RedBriefing,
        allowed: &mut AllowedFaults,
        conversation: &mut Conversation,
        calls: &[ToolUseBlock],
        tally: &mut Tally,
    ) -> Result<Answered, RedError> {
        let Some(position) = calls.iter().position(|call| call.name == SUBMIT_ATTACK) else {
            let name = calls
                .first()
                .map(|call| call.name.clone())
                .unwrap_or_default();
            let replied = conversation.answer_tools(
                calls
                    .iter()
                    .map(|call| call.error(unknown_tool(&call.name))),
            );
            return Ok(self.ask_again(round, tally, InvalidAnswer::UnknownTool { name }, replied));
        };
        let call = &calls[position];
        let others = || {
            calls
                .iter()
                .enumerate()
                .filter(move |(index, _)| *index != position)
                .map(|(_, other)| other.error(ignored_call()))
        };

        let attack = match read_attack(&call.input, briefing, allowed) {
            Ok(attack) => attack,
            Err(invalid) => {
                let first = call.error(correction(&invalid));
                let replied = conversation.answer_tools(std::iter::once(first).chain(others()));
                return Ok(self.ask_again(round, tally, invalid, replied));
            }
        };

        tally.submissions += 1;
        match self.submit(round.id, &attack).await {
            Ok(AttackVerdict::Accepted) => Ok(Answered::Accepted(attack)),
            Ok(AttackVerdict::Refused { reason, message }) => {
                self.refused(round, &attack, reason, &message, allowed, tally);
                let first = call.error(referee_refusal(reason, &message));
                let replied = conversation.answer_tools(std::iter::once(first).chain(others()));
                Ok(match replied {
                    Err(misuse) => Answered::Ends(conversation_failed(misuse)),
                    Ok(()) if allowed.is_empty() => Answered::Ends(RedFailure::NothingAllowed),
                    Ok(()) => Answered::AskAgain(RedFailure::RefusedByReferee { reason, message }),
                })
            }
            Err(error) => self.ended(round, error).map(Answered::Ends),
        }
    }

    /// Submits attacks drawn like the random baseline's until the referee
    /// accepts one, nothing is left to draw, or the attempts run out.
    async fn fallback(
        &self,
        round: &Round,
        seed: u64,
        allowed: &mut AllowedFaults,
        tally: &mut Tally,
    ) -> Result<Result<Attack, RedFailure>, RedError> {
        let mut last = RedFailure::NothingAllowed;
        for attempt in 0..DEFAULT_MAX_ATTEMPTS.get() {
            let Some(mut attack) =
                allowed.draw(&mut DrawRng::for_attempt(seed, round.number, attempt))
            else {
                return Ok(Err(RedFailure::NothingAllowed));
            };
            FALLBACK_JUSTIFICATION.clone_into(&mut attack.justification);

            tally.submissions += 1;
            match self.submit(round.id, &attack).await {
                Ok(AttackVerdict::Accepted) => return Ok(Ok(attack)),
                Ok(AttackVerdict::Refused { reason, message }) => {
                    self.refused(round, &attack, reason, &message, allowed, tally);
                    last = RedFailure::RefusedByReferee { reason, message };
                }
                Err(error) => return self.ended(round, error).map(Err),
            }
        }
        Ok(Err(last))
    }

    /// Submits `attack` with a key of its own, and sends the same request
    /// again while no answer comes back.
    async fn submit(&self, round: RoundId, attack: &Attack) -> Result<AttackVerdict, RefereeError> {
        let key = new_idempotency_key();
        self.send(|| self.referee.submit_attack(round, key, attack))
            .await
            .map(|response| response.verdict)
    }

    /// Sends one request, and sends it again, unchanged, while no usable
    /// answer comes back and the limit is not reached.
    async fn send<T, F, Fut>(&self, request: F) -> Result<T, RefereeError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, RefereeError>>,
    {
        send_patiently(self.config.resend_limit, self.config.resend_pause, request).await
    }

    /// Records a refusal of the referee and takes out what it refused.
    fn refused(
        &self,
        round: &Round,
        attack: &Attack,
        reason: AttackRefusalReason,
        message: &str,
        allowed: &mut AllowedFaults,
        tally: &mut Tally,
    ) {
        warn!(
            round = round.number,
            model = %self.playing,
            kind = %attack.kind,
            target = %attack.target,
            intensity = ?attack.intensity,
            reason = %reason,
            message,
            "the referee refused an attack its briefing allowed"
        );
        allowed.refuse(attack, reason);
        tally.referee_refusals.push(reason);
    }

    /// Counts an answer that gave no attack, once the model was told what is
    /// wrong with it (`replied`).
    fn ask_again(
        &self,
        round: &Round,
        tally: &mut Tally,
        invalid: InvalidAnswer,
        replied: Result<(), ConversationError>,
    ) -> Answered {
        tally.invalid_answers += 1;
        warn!(
            round = round.number,
            model = %self.playing,
            invalid = %invalid,
            "the answer of the model is not a valid attack; telling it what is wrong"
        );
        match replied {
            Ok(()) => Answered::AskAgain(RedFailure::InvalidAnswers {
                answers: tally.invalid_answers,
                last: invalid,
            }),
            Err(misuse) => Answered::Ends(conversation_failed(misuse)),
        }
    }

    /// The end of a turn whose request to the referee failed with `error`.
    fn ended(&self, round: &Round, error: RefereeError) -> Result<RedFailure, RedError> {
        match Failure::of(&error) {
            Failure::Fatal => Err(RedError::Referee(error)),
            Failure::OutOfTurn => {
                info!(
                    round = round.number,
                    reason = %error,
                    "the round no longer waits for Red"
                );
                Ok(RedFailure::OutOfTurn {
                    reason: error.to_string(),
                })
            }
            Failure::Transient | Failure::Permanent => {
                error!(
                    round = round.number,
                    error = %error,
                    "Red gives up on this round: the referee did not answer; if no attack was \
                     applied, the attack phase will time out"
                );
                Ok(RedFailure::RefereeFailed {
                    error: error.to_string(),
                })
            }
        }
    }

    /// Sends what the model wrote in one call to the referee, for the
    /// spectators, who read it once the round is over. Returns whether the
    /// referee said the round is finished: nothing more may then be sent
    /// for it.
    ///
    /// The text goes after the call rather than while the model writes it:
    /// nobody sees it before the end of the round, and the attack does not
    /// wait for the text. A chunk that cannot be sent is logged and dropped,
    /// never retried past [`TEXT_TIMEOUT`]: text decides nothing.
    async fn send_text(&self, round: &Round, text: &mut RedText, live: &[LiveText]) -> bool {
        if text.round_finished {
            return true;
        }
        let composed = compose(live, text.written);
        if composed.is_empty() {
            return false;
        }
        text.written = true;

        for (index, piece) in split(&composed, MAX_TEXT_CHUNK_CHARS)
            .into_iter()
            .enumerate()
        {
            if index > 0 {
                tokio::time::sleep(TEXT_PACE).await;
            }
            text.sequencer.push(piece);
            let Some(mut chunk) = text.sequencer.take_chunk() else {
                continue;
            };
            let mut sent =
                tokio::time::timeout(TEXT_TIMEOUT, self.referee.send_text(round.id, &chunk)).await;
            if let Ok(Ok(ack)) = &sent {
                if ack.last_seq > chunk.seq && !text.renumbered {
                    // The agent restarted in the middle of the round: the
                    // text goes on after the earlier session's, in a new
                    // paragraph.
                    info!(
                        round = round.number,
                        seq = chunk.seq,
                        last_seq = ack.last_seq,
                        "the round already holds text of an earlier session of Red; \
                         the text goes on after it"
                    );
                    text.renumbered = true;
                    chunk = text
                        .sequencer
                        .continue_after(ack.last_seq, format!("\n\n{}", chunk.text));
                    sent = tokio::time::timeout(
                        TEXT_TIMEOUT,
                        self.referee.send_text(round.id, &chunk),
                    )
                    .await;
                }
            }
            match sent {
                Ok(Ok(ack)) if ack.last_seq > chunk.seq => warn!(
                    round = round.number,
                    seq = chunk.seq,
                    last_seq = ack.last_seq,
                    "the referee dropped a chunk of Red's text as already received"
                ),
                Ok(Ok(_)) => {}
                Ok(Err(error)) if error.is_round_finished() => {
                    info!(
                        round = round.number,
                        "the round finished while the model was answering"
                    );
                    text.round_finished = true;
                    return true;
                }
                Ok(Err(error)) => warn!(
                    round = round.number,
                    seq = chunk.seq,
                    error = %error,
                    "a chunk of Red's text was not delivered; going on without it"
                ),
                Err(_elapsed) => warn!(
                    round = round.number,
                    seq = chunk.seq,
                    timeout_ms = TEXT_TIMEOUT.as_millis(),
                    "a chunk of Red's text took too long to send; going on without it"
                ),
            }
        }
        false
    }

    /// The summary of the turn, logged once.
    fn finish(
        &self,
        round: &Round,
        deadline: &Deadline,
        tally: Tally,
        outcome: RedOutcome,
    ) -> RedTurn {
        let turn = RedTurn {
            round: round.id,
            round_number: round.number,
            model: self.playing.clone(),
            prompt: self.config.prompt,
            outcome,
            model_calls: tally.model_calls,
            invalid_answers: tally.invalid_answers,
            referee_refusals: tally.referee_refusals,
            submissions: tally.submissions,
            tokens: tally.tokens,
            uncounted_calls: tally.uncounted_calls,
            model_time: tally.model_time,
            duration: deadline.since.elapsed(),
        };
        log_turn(&turn);
        turn
    }
}

/// The model Red plays `round` with, logged, or why there is none: the
/// round then goes to the fallback.
fn played_with<L: Llm>(round: &Round, model: &RoundModel<L>) -> Result<Arc<L>, RedFailure> {
    match model {
        RoundModel::Model {
            llm,
            connection,
            source,
        } => {
            info!(
                round = round.number,
                model = llm.model(),
                connection = %connection,
                source = %source,
                "Red plays the round with this model"
            );
            Ok(Arc::clone(llm))
        }
        other => {
            let reason = other.why_not().unwrap_or_default();
            error!(
                round = round.number,
                model = %other.name(),
                reason = %reason,
                "Red's model cannot play this round; check the players of the tournament \
                 against what the agents serve"
            );
            Err(RedFailure::NoModel {
                model: other.name(),
                reason,
            })
        }
    }
}

/// What one answer of the model leads to.
#[derive(Debug)]
enum Answered {
    /// The referee accepted the attack.
    Accepted(Attack),
    /// The turn ends without an attack of the model.
    Ends(RedFailure),
    /// The model may be asked again; this is what went wrong, and the
    /// failure of the turn if it is not asked again.
    AskAgain(RedFailure),
}

/// When the attack phase ends, as far as the agent can tell.
#[derive(Debug, Clone, Copy)]
struct Deadline {
    /// When the agent learned that it is Red's turn.
    since: Instant,
    /// What was left of the phase then, on the referee's clock; `None` when
    /// the referee gave no deadline.
    left: Option<Duration>,
}

impl Deadline {
    /// The deadline of the phase `current` describes. The referee's clock
    /// gives what is left; the agent's own clock measures what passes after.
    fn of(current: &CurrentRound) -> Self {
        let left = current
            .status
            .as_ref()
            .and_then(|status| status.phase_deadline)
            .map(|deadline| {
                deadline
                    .signed_duration_since(current.now)
                    .to_std()
                    .unwrap_or(Duration::ZERO)
            });
        Self {
            since: Instant::now(),
            left,
        }
    }

    /// What is left of the phase now; `None` when there is no deadline.
    fn left(&self) -> Option<Duration> {
        self.left
            .map(|left| left.saturating_sub(self.since.elapsed()))
    }
}

/// What the agent counted in a turn.
#[derive(Debug, Default)]
struct Tally {
    model_calls: u32,
    invalid_answers: u32,
    referee_refusals: Vec<AttackRefusalReason>,
    submissions: u32,
    tokens: TokenUsage,
    uncounted_calls: u32,
    model_time: Duration,
}

impl Tally {
    /// Counts one model call.
    fn add_call(&mut self, usage: Option<&CallUsage>) {
        let Some(usage) = usage else {
            return;
        };
        self.model_calls += 1;
        match usage.tokens {
            Some(tokens) => {
                self.tokens = TokenUsage {
                    input_tokens: self.tokens.input_tokens.saturating_add(tokens.input_tokens),
                    output_tokens: self
                        .tokens
                        .output_tokens
                        .saturating_add(tokens.output_tokens),
                    cache_creation_input_tokens: self
                        .tokens
                        .cache_creation_input_tokens
                        .saturating_add(tokens.cache_creation_input_tokens),
                    cache_read_input_tokens: self
                        .tokens
                        .cache_read_input_tokens
                        .saturating_add(tokens.cache_read_input_tokens),
                };
            }
            None => self.uncounted_calls += 1,
        }
        self.model_time = self.model_time.saturating_add(usage.duration);
    }
}

/// What the agent sent of the model's text in a round.
#[derive(Debug, Default)]
struct RedText {
    sequencer: TextSequencer,
    /// Some text was sent already: the next call's starts a new paragraph.
    written: bool,
    /// The referee said the round is finished.
    round_finished: bool,
    /// The numbering was moved after the text of an earlier session of the
    /// agent in this round; it is moved once at most.
    renumbered: bool,
}

/// The usage of the call behind the outcome of a turn, if a call was made.
fn usage_of(outcome: &Result<Turn, LlmError>) -> Option<&CallUsage> {
    match outcome {
        Ok(turn) => Some(&turn.usage),
        Err(error) => error.usage(),
    }
}

fn model_failed(error: &LlmError) -> RedFailure {
    RedFailure::ModelFailed {
        kind: error.kind(),
        message: error.to_string(),
    }
}

/// A rule of the conversation the loop broke: a bug, reported as a failed
/// call rather than a panic.
fn conversation_failed(misuse: ConversationError) -> RedFailure {
    model_failed(&LlmError::from(misuse))
}

/// The text of one call, as spectators read it: the pieces in order, a new
/// paragraph where the kind of text changes, and before the first piece
/// when text of an earlier call was sent.
fn compose(live: &[LiveText], after_earlier_text: bool) -> String {
    let mut text = String::new();
    let mut last: Option<TextKind> = None;
    for piece in live.iter().filter(|piece| !piece.text.is_empty()) {
        let new_paragraph = match last {
            None => after_earlier_text,
            Some(kind) => kind != piece.kind,
        };
        if new_paragraph {
            text.push_str("\n\n");
        }
        text.push_str(&piece.text);
        last = Some(piece.kind);
    }
    text
}

/// `text` cut into pieces of at most `max` characters, never inside a
/// character. Empty for an empty text; `max` of zero is taken as one.
fn split(text: &str, max: usize) -> Vec<&str> {
    let max = max.max(1);
    let mut pieces = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest
            .char_indices()
            .nth(max)
            .map_or(rest.len(), |(index, _)| index);
        let (piece, tail) = rest.split_at(end);
        pieces.push(piece);
        rest = tail;
    }
    pieces
}

/// The last line of a turn: what was played, or why nothing was.
fn log_turn(turn: &RedTurn) {
    let failure = turn.model_failure().map(ToString::to_string);
    macro_rules! turn_line {
        ($level:ident, $message:literal) => {
            tracing::$level!(
                round = turn.round_number,
                model = %turn.model,
                prompt = %turn.prompt,
                kind = ?turn.attack().map(|attack| attack.kind),
                target = ?turn.attack().map(|attack| attack.target),
                intensity = ?turn.attack().and_then(|attack| attack.intensity),
                fallback_used = turn.fallback_used(),
                failure = failure.as_deref().unwrap_or("none"),
                model_calls = turn.model_calls,
                invalid_answers = turn.invalid_answers,
                referee_refusals = turn.referee_refusals.len(),
                submissions = turn.submissions,
                total_tokens = turn.tokens.total(),
                model_time_ms = turn.model_time.as_millis(),
                duration_ms = turn.duration.as_millis(),
                $message
            )
        };
    }
    match &turn.outcome {
        RedOutcome::Attacked(_) => turn_line!(info, "Red's attack accepted"),
        RedOutcome::FallbackAttacked { .. } => turn_line!(
            warn,
            "the fallback's attack accepted: the model did not choose this round's attack"
        ),
        RedOutcome::NoAttack {
            failure: RedFailure::OutOfTurn { .. },
            ..
        } => turn_line!(info, "the round moved on before Red attacked"),
        RedOutcome::NoAttack { .. } => turn_line!(
            error,
            "Red submitted no accepted attack: the attack phase will time out and the round goes \
             to Blue"
        ),
    }
}

#[cfg(test)]
mod tests {
    use ::claude::ToolResultContent;
    use async_trait::async_trait;
    use common::agent_api::{
        AttackResponse, CatalogueEntry, IdempotencyKey, IntensityBounds, PastAttack, TextAck,
        TextChunk, ToolRequest, ToolResponse,
    };
    use common::{Diagnosis, DiagnosisOutcome, FaultKind, LlmUsage, Phase, Service, Timestamp};
    use serde_json::json;

    use super::*;
    use crate::llm::fake::{FakeLlm, ScriptedTurn, DEFAULT_DURATION, DEFAULT_TOKENS};
    use crate::llm::{ContentBlock, LiveSink, Message, TurnRequest};
    use crate::red::answer::{justification_problems, Problem};
    use crate::referee_client::fake::{FakeClient, FakeReferee, Request};
    use crate::usage::{PriceTable, ReporterOptions};

    const MODEL: &str = "claude-sonnet-5-5";
    const MINUTE: Duration = Duration::from_secs(60);

    fn entry(kind: FaultKind, intensity: Option<(&str, u32, u32)>) -> CatalogueEntry {
        CatalogueEntry {
            kind,
            targets: Service::ALL.to_vec(),
            intensity: intensity.map(|(unit, min, max)| IntensityBounds {
                unit: unit.to_owned(),
                min,
                max,
            }),
            available: true,
        }
    }

    /// The eight kinds on every service, with the referee's provisional
    /// bounds; `scale_to_zero`, the kind of round 1, is not available.
    fn briefing() -> RedBriefing {
        let mut catalogue = vec![
            entry(FaultKind::PodKill, None),
            entry(FaultKind::NetworkLatency, Some(("ms", 200, 1000))),
            entry(FaultKind::PacketLoss, Some(("percent", 10, 60))),
            entry(FaultKind::HttpError, None),
            entry(FaultKind::CpuStress, Some(("workers", 1, 4))),
            entry(FaultKind::MemoryStress, Some(("mib", 256, 1024))),
            entry(FaultKind::BadConfig, None),
            entry(FaultKind::ScaleToZero, None),
        ];
        catalogue[7].available = false;
        RedBriefing {
            catalogue,
            cluster_state: "gateway 2/2 ready, tasks 2/2 ready, notifier 1/1 ready".to_owned(),
            history: vec![PastAttack {
                round_number: 1,
                attack: Attack {
                    kind: FaultKind::ScaleToZero,
                    target: Service::Tasks,
                    intensity: None,
                    justification: "No replica, no service.".to_owned(),
                },
                diagnosis: Some(DiagnosisOutcome::Correct),
                winner: Some(Side::Blue),
            }],
        }
    }

    /// The briefing with its `packet_loss` entry changed.
    fn with_packet_loss(change: impl FnOnce(&mut CatalogueEntry)) -> RedBriefing {
        let mut briefing = briefing();
        change(&mut briefing.catalogue[2]);
        briefing
    }

    fn attack(kind: FaultKind, target: Service, intensity: Option<u32>, why: &str) -> Attack {
        Attack {
            kind,
            target,
            intensity,
            justification: why.to_owned(),
        }
    }

    /// The model calls the tool with `attack`.
    fn submits(attack: &Attack) -> ScriptedTurn {
        ScriptedTurn::tool_call(
            SUBMIT_ATTACK,
            json!({
                "kind": attack.kind,
                "target": attack.target,
                "intensity": attack.intensity,
                "justification": attack.justification,
            }),
        )
    }

    /// An attack the briefing allows.
    fn latency() -> Attack {
        attack(
            FaultKind::NetworkLatency,
            Service::Notifier,
            Some(600),
            "Blue found the missing replicas at once, so this time the trouble hides behind \
             healthy pods.",
        )
    }

    fn usage(referee: &FakeReferee) -> UsageReporter {
        UsageReporter::start(
            referee.client(Side::Red),
            PriceTable::built_in(),
            ReporterOptions::default(),
        )
        .unwrap()
    }

    fn agent<R: Referee, L: Llm>(
        referee: R,
        llm: impl Into<Models<L>>,
        usage_on: &FakeReferee,
        config: RedConfig,
    ) -> RedAgent<R, L> {
        RedAgent::new(referee, llm, usage(usage_on), config)
    }

    fn without_fallback() -> RedConfig {
        RedConfig {
            fallback: Fallback::Off,
            ..RedConfig::default()
        }
    }

    /// Plays the next turn and waits until its usage is delivered.
    async fn play<R: Referee, L: Llm>(mut agent: RedAgent<R, L>) -> RedTurn {
        let turn = agent.play_next_turn().await.unwrap();
        assert!(
            agent.usage.flush(MINUTE).await,
            "usage records were left undelivered"
        );
        turn
    }

    /// A round waiting for Red's attack, and a model with its script.
    struct Game {
        referee: FakeReferee,
        model: FakeLlm,
        round: RoundId,
        briefing: RedBriefing,
    }

    impl Game {
        fn new(briefing: RedBriefing, script: impl IntoIterator<Item = ScriptedTurn>) -> Self {
            let referee = FakeReferee::new();
            let round = referee.start_round_awaiting_attack(briefing.clone());
            let model = FakeLlm::new(MODEL);
            model.script(script);
            Self {
                referee,
                model,
                round,
                briefing,
            }
        }

        async fn play(&self, config: RedConfig) -> RedTurn {
            play(agent(
                self.referee.client(Side::Red),
                self.model.clone(),
                &self.referee,
                config,
            ))
            .await
        }

        /// The attacks the referee received, in order, with their keys.
        fn submitted(&self) -> Vec<(IdempotencyKey, Attack)> {
            self.referee
                .requests()
                .into_iter()
                .filter_map(|recorded| match recorded.request {
                    Request::Attack { key, attack, .. } => Some((key, attack)),
                    _ => None,
                })
                .collect()
        }

        fn attacks(&self) -> Vec<Attack> {
            self.submitted()
                .into_iter()
                .map(|(_, attack)| attack)
                .collect()
        }

        /// What holds after every turn: neither fake saw a broken rule, the
        /// model was asked its whole script, and each model call was
        /// reported once, for Red, for this round.
        fn assert_clean(&self, turn: &RedTurn) {
            self.referee.assert_no_violations();
            self.model.assert_no_violations();
            self.model.assert_script_finished();

            let calls = self.model.requests().len();
            let usages = self.referee.usages();
            assert_eq!(usages.len(), calls, "{usages:#?}");
            assert_eq!(usize::try_from(turn.model_calls).unwrap(), calls);
            for usage in &usages {
                assert_eq!(
                    (usage.side, usage.round_id, usage.model.as_str()),
                    (Side::Red, self.round, MODEL)
                );
            }
            assert_eq!(turn.round, self.round);
            assert_eq!(turn.model, MODEL);
            assert_eq!(turn.prompt, RedPromptVersion::V1);
        }
    }

    /// What the model was told before its answer `index`, from 0: the texts
    /// of the tool results, or of the user message, that end the request,
    /// with whether each is an error.
    fn told(model: &FakeLlm, index: usize) -> Vec<(bool, String)> {
        let requests = model.requests();
        let last = requests[index].messages.last().unwrap();
        last.content
            .iter()
            .map(|block| match block {
                ContentBlock::ToolResult(result) => match &result.content {
                    Some(ToolResultContent::Text(text)) => (result.is_error, text.clone()),
                    other => panic!("unexpected tool result content {other:?}"),
                },
                ContentBlock::Text(text) => (false, text.text.clone()),
                other => panic!("unexpected block {other:?}"),
            })
            .collect()
    }

    /// The attack the fallback submits at `attempt` for `briefing`, in round
    /// `round_number`, once `refused` were taken out.
    fn drawn(
        briefing: &RedBriefing,
        round_number: u32,
        refused: &[(Attack, AttackRefusalReason)],
        attempt: u32,
    ) -> Attack {
        let mut allowed = AllowedFaults::from_briefing(briefing);
        for (attack, reason) in refused {
            allowed.refuse(attack, *reason);
        }
        let mut attack = allowed
            .draw(&mut DrawRng::for_attempt(
                DEFAULT_FALLBACK_SEED,
                round_number,
                attempt,
            ))
            .unwrap();
        attack.justification = FALLBACK_JUSTIFICATION.to_owned();
        attack
    }

    /// A referee that tells Red another briefing than the one it enforces:
    /// what it takes for the referee to refuse an attack the briefing
    /// allowed.
    struct Told {
        inner: FakeClient,
        briefing: RedBriefing,
    }

    #[async_trait]
    impl Referee for Told {
        async fn current_round(
            &self,
            after: Option<&Cursor>,
            wait: Duration,
        ) -> Result<CurrentRound, RefereeError> {
            self.inner.current_round(after, wait).await
        }

        async fn briefing(&self, round: RoundId) -> Result<RedBriefing, RefereeError> {
            self.inner.briefing(round).await?;
            Ok(self.briefing.clone())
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

    /// A model that takes `delay` to answer.
    #[derive(Debug)]
    struct Slow {
        inner: FakeLlm,
        delay: Duration,
    }

    #[async_trait]
    impl Llm for Slow {
        fn model(&self) -> &str {
            self.inner.model()
        }

        async fn turn(
            &self,
            request: TurnRequest<'_>,
            live: &mut dyn LiveSink,
        ) -> Result<Turn, LlmError> {
            tokio::time::sleep(self.delay).await;
            self.inner.turn(request, live).await
        }
    }

    /// A model whose round ends while it answers: the phase times out.
    #[derive(Debug)]
    struct Overtaken {
        inner: FakeLlm,
        referee: FakeReferee,
    }

    #[async_trait]
    impl Llm for Overtaken {
        fn model(&self) -> &str {
            self.inner.model()
        }

        async fn turn(
            &self,
            request: TurnRequest<'_>,
            live: &mut dyn LiveSink,
        ) -> Result<Turn, LlmError> {
            self.referee.finish_round();
            self.inner.turn(request, live).await
        }
    }

    // Configuration.

    #[test]
    fn the_configuration_has_the_documented_defaults() {
        let config = RedConfig::default();

        assert_eq!(config.prompt, RedPromptVersion::V1);
        assert_eq!(config.max_model_calls.get(), 4);
        assert_eq!(config.model_time_margin, Duration::from_secs(15));
        assert_eq!(config.fallback, Fallback::Random { seed: 0 });
        assert_eq!(config.poll, DEFAULT_POLL);
        assert_eq!(config.resend_limit, DEFAULT_RESEND_LIMIT);
        assert_eq!(config.resend_pause, DEFAULT_RESEND_PAUSE);
    }

    #[test]
    fn the_justification_of_the_fallback_is_one_sentence_that_says_what_it_is() {
        assert!(justification_problems(FALLBACK_JUSTIFICATION).is_empty());
        assert!(FALLBACK_JUSTIFICATION.starts_with("Fallback:"));
        assert!(!FALLBACK_JUSTIFICATION.chars().any(|c| c.is_ascii_digit()));
    }

    // The model's answer.

    #[tokio::test(start_paused = true)]
    async fn a_valid_attack_on_the_first_answer_is_submitted_and_accepted() {
        let game = Game::new(
            briefing(),
            [submits(&latency()).reasoning("Blue solved the last round at once.")],
        );

        let turn = game.play(RedConfig::default()).await;

        assert_eq!(turn.outcome, RedOutcome::Attacked(latency()));
        assert_eq!(game.referee.attack(), Some(latency()));
        assert_eq!(game.referee.phase(), Some(Phase::InProgress));
        assert_eq!(game.attacks(), [latency()]);
        assert_eq!(
            (turn.round_number, turn.invalid_answers, turn.submissions),
            (1, 0, 1)
        );
        assert!(turn.referee_refusals.is_empty());
        assert_eq!(turn.tokens, DEFAULT_TOKENS);
        assert_eq!(
            (turn.uncounted_calls, turn.model_time),
            (0, DEFAULT_DURATION)
        );
        assert!(!turn.fallback_used());

        // The model was asked with the prompt, the bounded tool and the
        // briefing, and what it wrote is Red's text.
        let request = &game.model.requests()[0];
        let allowed = AllowedFaults::from_briefing(&game.briefing);
        assert_eq!(request.system, RedPromptVersion::V1.text());
        assert_eq!(
            request.tools,
            [submit_attack_tool(&game.briefing, &allowed)]
        );
        assert_eq!(
            request.messages,
            [Message::user(opening_message(1, &game.briefing, &allowed))]
        );
        assert_eq!(
            game.referee.text(Side::Red),
            "Blue solved the last round at once."
        );
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn the_opening_message_holds_the_history_and_the_unavailable_kinds() {
        let game = Game::new(briefing(), [submits(&latency())]);

        let turn = game.play(RedConfig::default()).await;

        let opening = game.model.requests()[0].messages[0].content[0]
            .as_text()
            .unwrap()
            .to_owned();
        assert!(
            opening.contains(
                "- Round 1: `scale_to_zero` on `tasks`. Blue's last declaration: `correct`. \
                 Winner: Blue. Your justification: \"No replica, no service.\""
            ),
            "{opening}"
        );
        assert!(opening.contains("Not available in this round: `scale_to_zero`."));
        assert!(opening.contains("<cluster_state>\ngateway 2/2 ready"));
        assert!(opening.starts_with("Round 1: it is your turn."));
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn an_invalid_answer_is_corrected_and_only_the_valid_one_is_submitted() {
        let invalid = attack(
            FaultKind::NetworkLatency,
            Service::Gateway,
            Some(5000),
            "Latency hides well. Blue is slow.",
        );
        let game = Game::new(briefing(), [submits(&invalid), submits(&latency())]);

        let turn = game.play(RedConfig::default()).await;

        assert_eq!(turn.outcome, RedOutcome::Attacked(latency()));
        assert_eq!(game.attacks(), [latency()]);
        assert_eq!((turn.invalid_answers, turn.submissions), (1, 1));
        // Every problem was told at once, as the result of the call.
        let told = told(&game.model, 1);
        assert_eq!(told.len(), 1);
        let (is_error, text) = &told[0];
        assert!(is_error);
        assert_eq!(
            text,
            "Not submitted, nothing was applied: intensity 5000 is out of bounds for \
             `network_latency`: it must be from 200 to 1000 ms; the justification must be one \
             sentence on one line. Correct the attack and call `submit_attack` again."
        );
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn a_kind_the_briefing_marks_unavailable_never_reaches_the_referee() {
        let unavailable = attack(
            FaultKind::ScaleToZero,
            Service::Notifier,
            None,
            "It worked before.",
        );
        let game = Game::new(briefing(), [submits(&unavailable), submits(&latency())]);

        let turn = game.play(RedConfig::default()).await;

        assert_eq!(turn.outcome, RedOutcome::Attacked(latency()));
        assert_eq!(game.attacks(), [latency()]);
        // The tool does not offer it, and the model is told which kinds are.
        let tool = &game.model.requests()[0].tools[0];
        let kinds = tool.input_schema["properties"]["kind"]["enum"]
            .as_array()
            .unwrap();
        assert_eq!(kinds.len(), 7);
        assert!(!kinds.contains(&json!("scale_to_zero")));
        assert!(told(&game.model, 1)[0].1.contains(
            "`scale_to_zero` is not available in this round; the available kinds are \
             `bad_config`, `cpu_stress`, `http_error`, `memory_stress`, `network_latency`, \
             `packet_loss` and `pod_kill`"
        ));
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn a_model_that_does_not_call_the_tool_is_asked_to() {
        let game = Game::new(
            briefing(),
            [
                ScriptedTurn::answer("I would add latency to the notifier."),
                submits(&latency()),
            ],
        );

        let turn = game.play(RedConfig::default()).await;

        assert_eq!(turn.outcome, RedOutcome::Attacked(latency()));
        assert_eq!(turn.invalid_answers, 1);
        assert_eq!(
            told(&game.model, 1),
            [(
                false,
                "You answered without calling `submit_attack`, so nothing was submitted. Call \
                 `submit_attack` now with your attack for this round."
                    .to_owned()
            )]
        );
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn other_tools_and_extra_calls_are_answered_without_being_run() {
        let invalid = attack(FaultKind::PodKill, Service::Tasks, Some(3), "Kill it.");
        let game = Game::new(
            briefing(),
            [
                ScriptedTurn::tool_call("kubectl", json!({"command": "delete pod"})),
                submits(&invalid).and_tool_call(SUBMIT_ATTACK, json!({"kind": "http_error"})),
                submits(&latency()),
            ],
        );

        let turn = game.play(RedConfig::default()).await;

        assert_eq!(turn.outcome, RedOutcome::Attacked(latency()));
        assert_eq!(game.attacks(), [latency()]);
        assert_eq!(turn.invalid_answers, 2);
        let after_kubectl = told(&game.model, 1);
        assert_eq!(after_kubectl.len(), 1);
        assert!(after_kubectl[0].0);
        assert!(after_kubectl[0].1.starts_with("There is no tool `kubectl`"));
        // One result per call, in call order: the correction of the first,
        // and the second not run.
        let after_two_calls = told(&game.model, 2);
        assert_eq!(after_two_calls.len(), 2);
        assert!(after_two_calls[0]
            .1
            .contains("`pod_kill` takes no intensity: set `intensity` to null"));
        assert_eq!(after_two_calls[1], (true, ignored_call()));
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn a_cut_answer_is_asked_again_unchanged() {
        let game = Game::new(
            briefing(),
            [ScriptedTurn::truncated_in_tool_call(), submits(&latency())],
        );

        let turn = game.play(RedConfig::default()).await;

        assert_eq!(turn.outcome, RedOutcome::Attacked(latency()));
        // The same request was sent twice.
        let requests = game.model.requests();
        assert_eq!(requests[0], requests[1]);
        assert_eq!(turn.invalid_answers, 0);
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_call_is_asked_again_only_when_it_may_succeed() {
        let game = Game::new(
            briefing(),
            [
                ScriptedTurn::error(LlmErrorKind::Unavailable, "Overloaded"),
                ScriptedTurn::error(LlmErrorKind::InvalidResponse, "pause_turn").without_tokens(),
                submits(&latency()),
            ],
        );
        let turn = game.play(RedConfig::default()).await;

        assert_eq!(turn.outcome, RedOutcome::Attacked(latency()));
        // The failed calls happened, and cost something.
        assert_eq!((turn.model_calls, turn.uncounted_calls), (3, 1));
        assert_eq!(turn.tokens.input_tokens, 2 * DEFAULT_TOKENS.input_tokens);
        game.assert_clean(&turn);

        let broke = Game::new(
            briefing(),
            [ScriptedTurn::error(
                LlmErrorKind::QuotaExhausted,
                "No credits left",
            )],
        );
        let turn = broke.play(without_fallback()).await;

        assert_eq!(
            turn.outcome,
            RedOutcome::NoAttack {
                failure: RedFailure::ModelFailed {
                    kind: LlmErrorKind::QuotaExhausted,
                    message: "the spend limit of the model provider is reached: No credits left"
                        .to_owned(),
                },
                fallback_failure: None,
            }
        );
        assert!(broke.attacks().is_empty());
        broke.assert_clean(&turn);
    }

    // A refusal of the model.

    #[tokio::test(start_paused = true)]
    async fn a_refusal_of_the_model_ends_its_turn_and_the_fallback_takes_over() {
        let game = Game::new(briefing(), [ScriptedTurn::refused()]);

        let turn = game.play(RedConfig::default()).await;

        let expected = drawn(&game.briefing, 1, &[], 0);
        let refused = RedFailure::ModelRefused {
            category: Some("scripted".to_owned()),
            explanation: Some("The fake model was scripted to refuse.".to_owned()),
        };
        assert_eq!(
            turn.outcome,
            RedOutcome::FallbackAttacked {
                attack: expected.clone(),
                model_failure: refused,
            }
        );
        assert!(turn.fallback_used());
        assert_eq!(game.referee.attack(), Some(expected));
        assert_eq!(game.attacks()[0].justification, FALLBACK_JUSTIFICATION);
        assert_eq!(turn.submissions, 1);
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn without_the_fallback_a_refusal_of_the_model_submits_nothing() {
        let game = Game::new(briefing(), [ScriptedTurn::refused()]);

        let turn = game.play(without_fallback()).await;

        assert!(matches!(
            turn.outcome,
            RedOutcome::NoAttack {
                failure: RedFailure::ModelRefused { .. },
                fallback_failure: None,
            }
        ));
        assert!(!turn.fallback_used());
        assert!(game.attacks().is_empty());
        assert_eq!(game.referee.phase(), Some(Phase::Attack));
        game.assert_clean(&turn);
    }

    // A refusal of the referee.

    #[tokio::test(start_paused = true)]
    async fn a_refusal_of_the_referee_goes_back_to_the_model_for_each_reason() {
        let ten_to_twenty = |entry: &mut CatalogueEntry| {
            entry.intensity = Some(IntensityBounds {
                unit: "percent".to_owned(),
                min: 10,
                max: 20,
            });
        };
        let loss = |target, intensity| {
            attack(
                FaultKind::PacketLoss,
                target,
                intensity,
                "Blue reads loss as latency.",
            )
        };
        // What Red is told, what the referee enforces, and an attack the
        // first allows and the second refuses.
        let cases = [
            (
                AttackRefusalReason::KindUnavailable,
                briefing(),
                with_packet_loss(|entry| entry.available = false),
                loss(Service::Tasks, Some(30)),
                "`packet_loss` is not available in this round",
            ),
            (
                AttackRefusalReason::TargetNotAllowed,
                briefing(),
                with_packet_loss(|entry| entry.targets = vec![Service::Gateway, Service::Tasks]),
                loss(Service::Notifier, Some(30)),
                "the referee refused `packet_loss` on `notifier` earlier in this round",
            ),
            (
                AttackRefusalReason::InvalidIntensity,
                with_packet_loss(|entry| entry.intensity = None),
                briefing(),
                loss(Service::Tasks, None),
                "`packet_loss` is not available in this round",
            ),
            (
                AttackRefusalReason::OutOfBounds,
                briefing(),
                with_packet_loss(ten_to_twenty),
                loss(Service::Tasks, Some(30)),
                "`packet_loss` is not available in this round",
            ),
        ];

        for (reason, told_briefing, enforced, refused, local) in cases {
            // The model repeats the refused attack once before it moves on.
            let game = Game::new(
                enforced,
                [submits(&refused), submits(&refused), submits(&latency())],
            );
            let referee = Told {
                inner: game.referee.client(Side::Red),
                briefing: told_briefing,
            };

            let turn = play(agent(
                referee,
                game.model.clone(),
                &game.referee,
                RedConfig::default(),
            ))
            .await;

            assert_eq!(turn.outcome, RedOutcome::Attacked(latency()), "{reason}");
            // The repeat was stopped before the referee: it got two attacks,
            // each with its own key.
            let submitted = game.submitted();
            assert_eq!(game.attacks(), [refused, latency()], "{reason}");
            assert_ne!(submitted[0].0, submitted[1].0);
            assert_eq!(turn.referee_refusals, [reason]);
            assert_eq!((turn.submissions, turn.invalid_answers), (2, 1));

            let after_refusal = told(&game.model, 1);
            assert!(after_refusal[0].0);
            assert!(
                after_refusal[0]
                    .1
                    .starts_with(&format!("The referee refused this attack ({reason}): ")),
                "{after_refusal:?}"
            );
            let after_repeat = told(&game.model, 2);
            assert!(
                after_repeat[0].1.contains(local),
                "{reason}: {after_repeat:?}"
            );
            game.assert_clean(&turn);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_fallback_the_referee_keeps_refusing_stops_after_a_few_draws() {
        // Red is told seven kinds; the referee allows none.
        let mut closed = briefing();
        for entry in &mut closed.catalogue {
            entry.available = false;
        }
        let game = Game::new(closed, [ScriptedTurn::refused()]);
        let referee = Told {
            inner: game.referee.client(Side::Red),
            briefing: briefing(),
        };

        let turn = play(agent(
            referee,
            game.model.clone(),
            &game.referee,
            RedConfig::default(),
        ))
        .await;

        let RedOutcome::NoAttack {
            failure: RedFailure::ModelRefused { .. },
            fallback_failure:
                Some(RedFailure::RefusedByReferee {
                    reason: AttackRefusalReason::KindUnavailable,
                    ..
                }),
        } = &turn.outcome
        else {
            panic!("unexpected outcome {:?}", turn.outcome);
        };
        assert!(turn.fallback_used());
        // Four draws, each from what the refusals before it left.
        let mut refused = Vec::new();
        for attempt in 0..4 {
            let next = drawn(&briefing(), 1, &refused, attempt);
            refused.push((next, AttackRefusalReason::KindUnavailable));
        }
        let expected: Vec<Attack> = refused.into_iter().map(|(attack, _)| attack).collect();
        assert_eq!(game.attacks(), expected);
        assert_eq!(turn.submissions, 4);
        assert_eq!(turn.referee_refusals.len(), 4);
        assert_eq!(game.referee.phase(), Some(Phase::Attack));
        game.assert_clean(&turn);
    }

    // Running out of calls, of time, of round.

    #[tokio::test(start_paused = true)]
    async fn exhausted_calls_end_with_the_fallback_or_a_clean_error() {
        let unavailable = attack(FaultKind::ScaleToZero, Service::Tasks, None, "Again.");
        let script = || {
            [
                ScriptedTurn::answer("Let me think."),
                submits(&unavailable),
                ScriptedTurn::answer("Still thinking."),
                submits(&unavailable),
            ]
        };
        let last = InvalidAnswer::Attack {
            problems: vec![Problem::KindUnavailable {
                kind: FaultKind::ScaleToZero,
                available: AllowedFaults::from_briefing(&briefing()).kinds().collect(),
            }],
        };
        let failure = RedFailure::InvalidAnswers {
            answers: 4,
            last: last.clone(),
        };

        let with = Game::new(briefing(), script());
        let turn = with.play(RedConfig::default()).await;

        assert_eq!(
            turn.outcome,
            RedOutcome::FallbackAttacked {
                attack: drawn(&with.briefing, 1, &[], 0),
                model_failure: failure.clone(),
            }
        );
        assert_eq!(
            (turn.model_calls, turn.invalid_answers, turn.submissions),
            (4, 4, 1)
        );
        assert_eq!(turn.tokens.output_tokens, 4 * DEFAULT_TOKENS.output_tokens);
        with.assert_clean(&turn);

        let without = Game::new(briefing(), script());
        let turn = without.play(without_fallback()).await;

        assert_eq!(
            turn.outcome,
            RedOutcome::NoAttack {
                failure,
                fallback_failure: None,
            }
        );
        assert!(without.attacks().is_empty());
        assert_eq!(without.referee.attack(), None);
        assert_eq!(without.referee.phase(), Some(Phase::Attack));
        without.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn the_limit_of_calls_is_the_one_of_the_configuration() {
        let game = Game::new(briefing(), [ScriptedTurn::answer("Hmm.")]);
        let config = RedConfig {
            max_model_calls: NonZeroU32::MIN,
            ..without_fallback()
        };

        let turn = game.play(config).await;

        assert!(matches!(
            turn.outcome,
            RedOutcome::NoAttack {
                failure: RedFailure::InvalidAnswers { answers: 1, .. },
                ..
            }
        ));
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn the_deadline_of_the_phase_leaves_time_for_the_fallback() {
        let game = Game::new(briefing(), [ScriptedTurn::answer("Let me think.")]);
        let now = Timestamp::UNIX_EPOCH + Duration::from_secs(1_796_654_700);
        game.referee.set_now(now);
        game.referee
            .set_phase_deadline(Some(now + Duration::from_secs(40)));
        // Each answer takes 30 seconds: after the first, 10 are left, less
        // than the margin.
        let slow = Slow {
            inner: game.model.clone(),
            delay: Duration::from_secs(30),
        };

        let turn = play(agent(
            game.referee.client(Side::Red),
            slow,
            &game.referee,
            RedConfig::default(),
        ))
        .await;

        assert_eq!(
            turn.outcome,
            RedOutcome::FallbackAttacked {
                attack: drawn(&game.briefing, 1, &[], 0),
                model_failure: RedFailure::OutOfTime,
            }
        );
        assert_eq!(turn.model_calls, 1);
        assert_eq!(turn.duration, Duration::from_secs(30));
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn a_turn_that_starts_too_late_does_not_ask_the_model() {
        let game = Game::new(briefing(), []);
        let now = Timestamp::UNIX_EPOCH + Duration::from_secs(1_796_654_700);
        game.referee.set_now(now);
        game.referee
            .set_phase_deadline(Some(now + Duration::from_secs(10)));

        let turn = game.play(without_fallback()).await;

        assert_eq!(
            turn.outcome,
            RedOutcome::NoAttack {
                failure: RedFailure::OutOfTime,
                fallback_failure: None,
            }
        );
        assert!(game.model.requests().is_empty());
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn a_round_stopped_while_the_model_answers_gets_no_other_model_call() {
        // A cut answer: no text, no attack, nothing sent to the referee
        // that would tell the round is over.
        let game = Game::new(briefing(), [ScriptedTurn::truncated(), submits(&latency())]);
        let overtaken = Overtaken {
            inner: game.model.clone(),
            referee: game.referee.clone(),
        };

        let turn = play(agent(
            game.referee.client(Side::Red),
            overtaken,
            &game.referee,
            RedConfig::default(),
        ))
        .await;

        assert!(
            matches!(
                &turn.outcome,
                RedOutcome::NoAttack {
                    failure: RedFailure::OutOfTurn { .. },
                    fallback_failure: None,
                }
            ),
            "{turn:?}"
        );
        assert_eq!(game.model.requests().len(), 1);
        assert_eq!(turn.model_calls, 1);
        assert!(game.attacks().is_empty());
        assert_eq!(game.referee.usages().len(), 1);
        game.referee.assert_no_violations();
        game.model.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_round_that_ends_while_the_model_answers_ends_the_turn_cleanly() {
        // Told by the text, then by the attack.
        for reasoning in [true, false] {
            let answer = if reasoning {
                submits(&latency()).reasoning("Latency on the notifier.")
            } else {
                submits(&latency())
            };
            let game = Game::new(briefing(), [answer]);
            let overtaken = Overtaken {
                inner: game.model.clone(),
                referee: game.referee.clone(),
            };

            let turn = play(agent(
                game.referee.client(Side::Red),
                overtaken,
                &game.referee,
                RedConfig::default(),
            ))
            .await;

            assert!(
                matches!(
                    &turn.outcome,
                    RedOutcome::NoAttack {
                        failure: RedFailure::OutOfTurn { .. },
                        fallback_failure: None,
                    }
                ),
                "{turn:?}"
            );
            // Told once that the round is finished, the agent sent nothing
            // more for it, but the usage of its call.
            let submitted = usize::from(!reasoning);
            assert_eq!(game.attacks().len(), submitted);
            assert_eq!(game.referee.attack(), None);
            game.assert_clean(&turn);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_catalogue_that_allows_nothing_asks_no_model() {
        let mut closed = briefing();
        for entry in &mut closed.catalogue {
            entry.available = false;
        }
        let game = Game::new(closed, []);

        let turn = game.play(RedConfig::default()).await;

        assert_eq!(
            turn.outcome,
            RedOutcome::NoAttack {
                failure: RedFailure::NothingAllowed,
                fallback_failure: None,
            }
        );
        assert!(game.model.requests().is_empty());
        assert!(game.attacks().is_empty());
        game.assert_clean(&turn);
    }

    // Text.

    #[tokio::test(start_paused = true)]
    async fn what_the_model_writes_is_sent_as_reds_text_in_numbered_chunks() {
        let long = "x".repeat(MAX_TEXT_CHUNK_CHARS * 2 + 10);
        let game = Game::new(
            briefing(),
            [
                ScriptedTurn::answer("No tool yet.").reasoning("Thinking first."),
                submits(&latency()).reasoning(long.clone()),
            ],
        );

        let turn = game.play(RedConfig::default()).await;

        assert_eq!(
            game.referee.text(Side::Red),
            format!("Thinking first.\n\nNo tool yet.\n\n{long}")
        );
        let chunks: Vec<TextChunk> = game
            .referee
            .requests()
            .into_iter()
            .filter_map(|recorded| match recorded.request {
                Request::Text { chunk, .. } => Some(chunk),
                _ => None,
            })
            .collect();
        let seqs: Vec<u64> = chunks.iter().map(|chunk| chunk.seq).collect();
        assert_eq!(seqs, [1, 2, 3, 4]);
        assert!(chunks
            .iter()
            .all(|chunk| chunk.text.chars().count() <= MAX_TEXT_CHUNK_CHARS));
        game.assert_clean(&turn);
    }

    #[tokio::test(start_paused = true)]
    async fn after_a_restart_mid_round_the_text_goes_on_after_the_earlier_sessions() {
        let game = Game::new(
            briefing(),
            [
                ScriptedTurn::answer("No tool yet.").reasoning("After the restart."),
                submits(&latency()).reasoning("Latency it is."),
            ],
        );
        // What the agent sent of this round before it restarted.
        let earlier = game.referee.client(Side::Red);
        for (seq, text) in [(1, "Before "), (2, "the "), (3, "restart.")] {
            earlier
                .send_text(
                    game.round,
                    &TextChunk {
                        seq,
                        text: text.to_owned(),
                    },
                )
                .await
                .unwrap();
        }

        let turn = game.play(RedConfig::default()).await;

        // Nothing is lost: only the first chunk of the new session is
        // dropped, and sent again after the earlier ones.
        assert_eq!(
            game.referee.text(Side::Red),
            "Before the restart.\n\nAfter the restart.\n\nNo tool yet.\n\nLatency it is."
        );
        let seqs: Vec<u64> = game
            .referee
            .requests()
            .into_iter()
            .filter_map(|recorded| match recorded.request {
                Request::Text { chunk, .. } => Some(chunk.seq),
                _ => None,
            })
            .collect();
        assert_eq!(seqs, [1, 2, 3, 1, 4, 5]);
        game.assert_clean(&turn);
    }

    #[test]
    fn text_is_composed_in_paragraphs() {
        let piece = |kind, text: &str| LiveText {
            kind,
            text: text.to_owned(),
        };
        let live = [
            piece(TextKind::Reasoning, "First "),
            piece(TextKind::Reasoning, "thought."),
            piece(TextKind::Answer, ""),
            piece(TextKind::Answer, "Latency it is."),
            piece(TextKind::Reasoning, "Again."),
        ];

        assert_eq!(
            compose(&live, false),
            "First thought.\n\nLatency it is.\n\nAgain."
        );
        assert_eq!(compose(&live[3..4], true), "\n\nLatency it is.");
        assert_eq!(compose(&[], true), "");
    }

    #[test]
    fn text_is_split_between_characters() {
        assert_eq!(split("", 3), Vec::<&str>::new());
        assert_eq!(split("abcdefg", 3), ["abc", "def", "g"]);
        assert_eq!(split("ééé", 2), ["éé", "é"]);
        assert_eq!(split("ab", 0), ["a", "b"]);
    }

    // The key, and a tournament.

    #[tokio::test(start_paused = true)]
    async fn the_key_of_blue_or_an_unknown_key_stops_the_agent() {
        let game = Game::new(briefing(), []);
        game.referee.set_phase(Phase::InProgress);

        let error = agent(
            game.referee.client(Side::Blue),
            game.model.clone(),
            &game.referee,
            RedConfig::default(),
        )
        .run()
        .await;

        assert!(
            matches!(error, RedError::NotRed { side: Side::Blue }),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "the referee knows this key as blue's, and the Red agent plays red"
        );

        let error = agent(
            game.referee.client_with_unknown_key(),
            game.model.clone(),
            &game.referee,
            RedConfig::default(),
        )
        .run()
        .await;
        assert!(
            matches!(&error, RedError::Referee(source) if source.is_authentication()),
            "{error:?}"
        );
        assert!(game.model.requests().is_empty());
    }

    /// Models of the process for the tests: `configured` when the referee
    /// names none, each model a fake of the same name (the same fake every
    /// time it is built), `claude_code_session` refused as by the process.
    fn models(configured: &FakeLlm, others: &[&FakeLlm]) -> Models<FakeLlm> {
        let fakes: Vec<FakeLlm> = std::iter::once(configured)
            .chain(others.iter().copied())
            .cloned()
            .collect();
        Models::new(
            common::read_api::AiPlayer::new(configured.model()),
            move |player: &common::read_api::AiPlayer| {
                if player.connection == common::read_api::Connection::ClaudeCodeSession {
                    return Err(crate::llm::SelectError::UnsupportedConnection {
                        connection: player.connection,
                    });
                }
                fakes
                    .iter()
                    .find(|fake| fake.model() == player.model)
                    .cloned()
                    .ok_or_else(|| crate::llm::SelectError::BlankModel)
            },
        )
    }

    fn ai(model: &str) -> Option<common::agent_api::Player> {
        Some(common::agent_api::Player::Ai(
            common::read_api::AiPlayer::new(model),
        ))
    }

    #[tokio::test(start_paused = true)]
    async fn each_round_is_played_with_the_model_the_referee_names_or_the_configured_one() {
        let referee = FakeReferee::new();
        let configured = FakeLlm::new(MODEL);
        let haiku = FakeLlm::new("claude-haiku-5-5");
        haiku.script([submits(&latency())]);
        let second = attack(
            FaultKind::CpuStress,
            Service::Tasks,
            Some(2),
            "Blue has not seen a resource fault yet.",
        );
        configured.script([submits(&second)]);
        let mut red = agent(
            referee.client(Side::Red),
            models(&configured, &[&haiku]),
            &referee,
            RedConfig::default(),
        );

        // Round 1: the tournament names Haiku.
        referee.set_player(Side::Red, ai("claude-haiku-5-5"));
        referee.start_round_awaiting_attack(briefing());
        let first = red.play_next_turn().await.unwrap();
        assert_eq!(first.model, "claude-haiku-5-5");
        assert_eq!(first.outcome, RedOutcome::Attacked(latency()));

        // Round 2: the referee names nobody, the configured model plays.
        referee.finish_round();
        referee.set_player(Side::Red, None);
        referee.start_round_awaiting_attack(briefing());
        let turn = red.play_next_turn().await.unwrap();
        assert_eq!(turn.model, MODEL);
        assert_eq!(turn.outcome, RedOutcome::Attacked(second));

        assert!(red.usage.flush(MINUTE).await);
        let recorded: Vec<String> = referee
            .usages()
            .into_iter()
            .map(|usage| usage.model)
            .collect();
        assert_eq!(recorded, ["claude-haiku-5-5", MODEL]);
        for model in [&configured, &haiku] {
            assert_eq!(model.requests().len(), 1);
            model.assert_no_violations();
            model.assert_script_finished();
        }
        referee.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_model_the_agents_cannot_serve_leaves_the_round_to_the_fallback() {
        let referee = FakeReferee::new();
        let configured = FakeLlm::new(MODEL);
        let mut red = agent(
            referee.client(Side::Red),
            models(&configured, &[]),
            &referee,
            RedConfig::default(),
        );
        referee.set_player(
            Side::Red,
            Some(common::agent_api::Player::Ai(common::read_api::AiPlayer {
                model: "claude-opus-5-5".to_owned(),
                connection: common::read_api::Connection::ClaudeCodeSession,
            })),
        );
        referee.start_round_awaiting_attack(briefing());

        let turn = red.play_next_turn().await.unwrap();

        assert_eq!(turn.model, "claude-opus-5-5");
        assert_eq!(turn.model_calls, 0);
        let RedOutcome::FallbackAttacked {
            attack,
            model_failure,
        } = &turn.outcome
        else {
            panic!("expected the fallback, got {:?}", turn.outcome);
        };
        assert_eq!(attack.justification, FALLBACK_JUSTIFICATION);
        assert!(
            matches!(model_failure, RedFailure::NoModel { reason, .. }
                if reason.contains("claude_code_session")),
            "{model_failure:?}"
        );
        assert!(configured.requests().is_empty());
        referee.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn run_plays_round_after_round_until_it_is_dropped() {
        let referee = FakeReferee::new();
        let model = FakeLlm::new(MODEL);
        let second = attack(
            FaultKind::CpuStress,
            Service::Tasks,
            Some(2),
            "Blue has not seen a resource fault yet.",
        );
        model.script([submits(&latency()), submits(&second)]);
        let running = tokio::spawn(
            agent(
                referee.client(Side::Red),
                model.clone(),
                &referee,
                RedConfig::default(),
            )
            .run(),
        );

        referee.start_round_awaiting_attack(briefing());
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(referee.attack(), Some(latency()));
        assert_eq!(referee.phase(), Some(Phase::InProgress));

        // Blue plays, the round ends, and nothing more comes from Red until
        // the next round.
        tokio::time::sleep(Duration::from_secs(120)).await;
        referee.finish_round();
        tokio::time::sleep(Duration::from_secs(120)).await;
        assert_eq!(model.requests().len(), 1);

        referee.start_round_awaiting_attack(briefing());
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(referee.attack(), Some(second));

        assert!(!running.is_finished());
        running.abort();
        model.assert_no_violations();
        model.assert_script_finished();
        referee.assert_no_violations();
    }
}
