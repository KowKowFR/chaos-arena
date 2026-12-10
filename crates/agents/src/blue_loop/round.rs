//! One round of Blue: the conversation with the model, its tool calls run
//! through the referee, and the end of the round.

use std::future::Future;
use std::time::Duration;

use common::agent_api::{Budget, RoundStatus, ToolRequest, ToolResponse};
use common::{
    DiagnosisOutcome, GradedDiagnosis, Phase, RefusalReason, RoundId, Side, Timestamp, ToolKind,
    ToolName, ToolVerdict, ANOTHER_FAULT_ACTIVE, REPAIR_REQUIRED,
};
use serde_json::{Map, Value};
use tokio::time::Instant;
use tracing::{debug, error, info, warn};

use super::live::{Live, RoundSink, Stop, TextStats};
use super::messages::{self, NotRun, Over, Ruled};
use super::summary::{CallStats, RefusedCall, RoundEnd, RoundSummary};
use super::{BlueAgent, BlueError};
use crate::llm::{
    CallUsage, Conversation, ConversationError, Llm, LlmError, LlmErrorKind, Step, TokenUsage,
    ToolResultBlock, ToolUseBlock, Turn,
};
use crate::referee_client::{new_idempotency_key, Referee, RefereeError};
use crate::usage::Receipt;

/// The pause before a model call that failed is asked again. It doubles
/// with each retry of the round.
const MODEL_RETRY_PAUSE: Duration = Duration::from_secs(1);

/// The pause before a tool call that got no answer is sent again. It
/// doubles with each resend of the call, up to [`MAX_RESEND_PAUSE`].
const RESEND_PAUSE: Duration = Duration::from_secs(1);

/// The longest pause before a tool call is sent again.
const MAX_RESEND_PAUSE: Duration = Duration::from_secs(8);

/// The longest a round lasts for the agent, whatever its deadline says: a
/// deadline further away than this is a clock gone wrong.
const MAX_ROUND_TIME: Duration = Duration::from_secs(24 * 60 * 60);

/// When Blue's work on a round must be over, on the agent's clock.
///
/// The referee gives the deadline of the phase on its own clock, and `now`
/// on the same clock: what is left between the two is counted from
/// `started`, the moment the agent received them. A round without a
/// deadline gets `fallback`.
pub(super) fn deadline(
    status: &RoundStatus,
    now: Timestamp,
    fallback: Duration,
    started: Instant,
) -> Instant {
    let left = match status.phase_deadline {
        Some(deadline) => deadline
            .signed_duration_since(now)
            .to_std()
            .unwrap_or(Duration::ZERO),
        None => fallback,
    };
    started + left.min(MAX_ROUND_TIME)
}

/// What a failed request to the referee means for the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    /// The round moved on without the request.
    OutOfTurn,
    /// The key or the client is wrong: nothing will work.
    Fatal,
    /// No usable answer came back; the same request may get one later.
    Transient,
    /// The referee answered, and would answer the same again.
    Permanent,
}

impl Failure {
    pub(super) fn of(error: &RefereeError) -> Self {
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

/// What a failed model call means for the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModelFailure {
    /// Another attempt can succeed: the provider was overloaded or
    /// unreachable, the stream was cut, the answer could not be read.
    Transient,
    /// The model cannot be used until someone acts: the client is
    /// misconfigured, the key or the model is rejected, the credits are
    /// spent. Every round would fail the same way.
    Fatal,
    /// This round cannot go on: the provider refused this request.
    Final,
}

impl ModelFailure {
    fn of(error: &LlmError) -> Self {
        match error.kind() {
            LlmErrorKind::Unavailable | LlmErrorKind::InvalidResponse => Self::Transient,
            LlmErrorKind::Config | LlmErrorKind::QuotaExhausted => Self::Fatal,
            LlmErrorKind::Rejected if matches!(error.status(), Some(401 | 403 | 404)) => {
                Self::Fatal
            }
            _ => Self::Final,
        }
    }
}

/// What asking the model for a turn gave.
enum Asked {
    /// The turn, appended to the conversation when it goes on.
    Answered(Turn),
    /// The call failed.
    Failed(LlmError),
    /// The round ended while the model was answering: the call was
    /// cancelled.
    Interrupted(RoundEnd),
}

/// What sending a tool call to the referee gave.
enum Sent {
    /// The referee ruled on it.
    Ruled(ToolResponse),
    /// No ruling came back, and the round is over for Blue.
    Ended(RoundEnd),
}

/// A round being played: the agent, the round's live text, and what
/// happened so far.
pub(super) struct Play<'a, L, R> {
    agent: &'a BlueAgent<L, R>,
    /// The model of the round.
    llm: &'a L,
    live: &'a Live,
    round: RoundId,
    round_number: u32,
    started: Instant,
    deadline: Instant,
    budget: Budget,
    turns: u32,
    reminders: u32,
    /// Every fault is named and the referee left them in place: Blue repairs
    /// the service until the SLOs are healthy or the round ends.
    repairing: bool,
    calls: CallStats,
    refusals: Vec<RefusedCall>,
    diagnoses: Vec<GradedDiagnosis>,
    tokens: TokenUsage,
    uncounted_turns: u32,
    cost_micro_usd: u64,
    model_time: Duration,
    time_to_solve: Option<Duration>,
}

impl<'a, L: Llm, R: Referee> Play<'a, L, R> {
    pub(super) fn new(
        agent: &'a BlueAgent<L, R>,
        llm: &'a L,
        live: &'a Live,
        status: &RoundStatus,
        started: Instant,
        deadline: Instant,
    ) -> Self {
        Self {
            agent,
            llm,
            live,
            round: status.round.id,
            round_number: status.round.number,
            started,
            deadline,
            budget: status.budget,
            turns: 0,
            reminders: 0,
            repairing: false,
            calls: CallStats::default(),
            refusals: Vec::new(),
            diagnoses: Vec::new(),
            tokens: TokenUsage::default(),
            uncounted_turns: 0,
            cost_micro_usd: 0,
            model_time: Duration::ZERO,
            time_to_solve: None,
        }
    }

    fn time_left(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// Plays the round until it is over for Blue, and says why it is.
    ///
    /// # Errors
    ///
    /// When the agent cannot play any round: the referee rejects its key,
    /// or the model is unusable (see [`BlueError`]).
    pub(super) async fn play(&mut self, status: &RoundStatus) -> Result<RoundEnd, BlueError> {
        let agent = self.agent;
        let config = &agent.config;
        if let Some(end) = self.spent() {
            return Ok(end);
        }
        if self.time_left().is_zero() {
            self.live.stop(Stop::Deadline);
            return Ok(RoundEnd::TimedOut);
        }

        let mut opening = messages::opening(
            &status.round,
            &self.budget,
            self.time_left(),
            status.rules.as_ref(),
        );
        if let Some(brief) = status.defences.and_then(|defences| defences.blue_brief()) {
            opening.push_str("\n\n");
            opening.push_str(&brief);
        }
        let mut conversation =
            Conversation::new(agent.system.clone(), agent.tools.clone(), opening);
        let mut retries_left = config.model_retries;
        let mut retry_pause = MODEL_RETRY_PAUSE;

        loop {
            if self.turns >= config.max_turns {
                return Ok(RoundEnd::TurnLimit);
            }
            let turn = match self.ask(&mut conversation).await {
                Asked::Answered(turn) => turn,
                Asked::Interrupted(end) => return Ok(end),
                Asked::Failed(error) => match ModelFailure::of(&error) {
                    ModelFailure::Fatal => return Err(BlueError::Model(error)),
                    ModelFailure::Transient if retries_left > 0 => {
                        retries_left -= 1;
                        warn!(
                            round = %self.round,
                            error = %error,
                            retry_in_ms = u64::try_from(retry_pause.as_millis()).unwrap_or(u64::MAX),
                            "a call to Blue's model failed; asking it again"
                        );
                        if error.live_text_emitted() {
                            self.live.notice(messages::RETRY_NOTICE);
                        }
                        if let Err(end) = self.pause(retry_pause).await {
                            return Ok(end);
                        }
                        retry_pause = retry_pause.saturating_mul(2);
                        continue;
                    }
                    ModelFailure::Transient | ModelFailure::Final => {
                        error!(
                            round = %self.round,
                            error = %error,
                            "Blue's model failed; Blue gives up the round"
                        );
                        return Ok(RoundEnd::ModelFailed {
                            kind: error.kind(),
                            message: error.to_string(),
                        });
                    }
                },
            };

            match turn.step {
                Step::RunTools(calls) if calls.is_empty() => {
                    return Ok(RoundEnd::ModelFailed {
                        kind: LlmErrorKind::InvalidResponse,
                        message: "the model waits for tools without calling any".to_owned(),
                    });
                }
                Step::RunTools(calls) => {
                    let (results, end) = self.run_calls(&calls).await?;
                    if let Err(error) = conversation.answer_tools(results) {
                        return Ok(misuse(&error));
                    }
                    if let Some(end) = end {
                        if end.invites_closing_words() {
                            self.closing_words(&mut conversation).await;
                        }
                        return Ok(end);
                    }
                }
                // Blue said it is done repairing: the referee ends the round
                // once the SLOs hold green.
                Step::Finished { .. } if self.repairing => return Ok(RoundEnd::Solved),
                Step::Finished { .. } if self.reminders == 0 => {
                    self.reminders += 1;
                    let reminder = messages::reminder(&self.budget, self.time_left());
                    if let Err(error) = conversation.add_user_message(reminder) {
                        return Ok(misuse(&error));
                    }
                }
                Step::Finished { .. } => return Ok(RoundEnd::GaveUp),
                Step::Truncated {
                    limit,
                    in_tool_call,
                } => {
                    return Ok(RoundEnd::Truncated {
                        limit,
                        in_tool_call,
                    })
                }
                Step::Refused(refusal) => {
                    return Ok(RoundEnd::Refused {
                        category: refusal.category,
                    })
                }
            }
        }
    }

    /// The end of the round when the budget the referee gave leaves
    /// nothing to do: an agent restarted after its calls or its
    /// declarations were spent.
    fn spent(&self) -> Option<RoundEnd> {
        if self.budget.calls.is_exhausted() {
            Some(RoundEnd::CallsExhausted)
        } else if self.budget.diagnoses.is_exhausted() {
            Some(RoundEnd::AttemptsExhausted)
        } else {
            None
        }
    }

    /// Runs `future` until it is done, the deadline passes or the round
    /// stops; in the last two cases the future is dropped.
    async fn guard<F: Future>(&self, future: F) -> Result<F::Output, RoundEnd> {
        tokio::select! {
            biased;
            output = future => Ok(output),
            () = tokio::time::sleep_until(self.deadline) => {
                self.live.stop(Stop::Deadline);
                Err(RoundEnd::TimedOut)
            }
            stop = self.live.wait_stopped() => Err(end_of(stop)),
        }
    }

    /// Waits `pause`, unless the round ends first.
    async fn pause(&self, pause: Duration) -> Result<(), RoundEnd> {
        self.guard(tokio::time::sleep(pause)).await
    }

    /// Asks the model for its next turn, its text going live as it comes,
    /// and records the usage of the call. Every call but the first of the
    /// round waits until the referee says the round goes on.
    async fn ask(&mut self, conversation: &mut Conversation) -> Asked {
        if self.turns > 0 {
            if let Some(end) = self.round_over().await {
                return Asked::Interrupted(end);
            }
        }
        let agent = self.agent;
        let live = self.live;
        live.start_turn();
        self.turns += 1;
        let asked = Instant::now();

        let mut sink = RoundSink(live);
        let outcome = self.guard(conversation.turn(self.llm, &mut sink)).await;
        match outcome {
            Ok(result) => {
                if let Some(receipt) = agent.usage.record_turn(self.round, Side::Blue, &result) {
                    self.account(&receipt);
                }
                match result {
                    Ok(turn) => Asked::Answered(turn),
                    Err(error) => Asked::Failed(error),
                }
            }
            Err(end) => {
                // The call was cancelled: its tokens were spent, and the
                // provider never said how many.
                let usage = CallUsage {
                    model: self.llm.model().to_owned(),
                    tokens: None,
                    duration: asked.elapsed(),
                };
                let receipt = agent.usage.record(self.round, Side::Blue, &usage);
                self.account(&receipt);
                Asked::Interrupted(end)
            }
        }
    }

    /// Whether the round is over for Blue, asked of the referee before every
    /// model call but the first of the round. The other ways the loop learns
    /// of the end (an answer `round_finished` to a call or to its text, the
    /// deadline) come after a model call: a round the operator stopped, or
    /// that ended while a tool ran, would otherwise get one more. A referee
    /// that cannot answer does not end the round: its next request tells.
    async fn round_over(&mut self) -> Option<RoundEnd> {
        if let Some(stop) = self.live.stopped() {
            return Some(end_of(stop));
        }
        let asked = self
            .guard(self.agent.referee.current_round(None, Duration::ZERO))
            .await;
        let current = match asked {
            Err(end) => return Some(end),
            Ok(Err(error)) => {
                debug!(
                    round = %self.round,
                    error = %error,
                    "the status of the round could not be read before a model call; going on"
                );
                return None;
            }
            Ok(Ok(current)) => current,
        };
        let goes_on = current.status.as_ref().is_some_and(|status| {
            status.round.id == self.round && status.round.phase != Phase::Finished
        });
        if goes_on {
            // Blue repairs in `recovering`, whose deadline is not the one of
            // `in_progress`: the round's time is the referee's.
            if let Some(status) = current
                .status
                .as_ref()
                .filter(|status| self.repairing && status.round.phase == Phase::Recovering)
            {
                self.deadline = deadline(status, current.now, Duration::ZERO, Instant::now());
            }
            return None;
        }
        info!(round = %self.round, "the round is over: the model is not asked again");
        self.live.stop(Stop::RoundFinished);
        Some(RoundEnd::RoundFinished)
    }

    fn account(&mut self, receipt: &Receipt) {
        let usage = &receipt.call.usage;
        if receipt.call.counted {
            let tokens = &mut self.tokens;
            tokens.input_tokens = tokens.input_tokens.saturating_add(usage.input_tokens);
            tokens.output_tokens = tokens.output_tokens.saturating_add(usage.output_tokens);
            tokens.cache_creation_input_tokens = tokens
                .cache_creation_input_tokens
                .saturating_add(usage.cache_creation_input_tokens);
            tokens.cache_read_input_tokens = tokens
                .cache_read_input_tokens
                .saturating_add(usage.cache_read_input_tokens);
        } else {
            self.uncounted_turns += 1;
        }
        self.cost_micro_usd = self.cost_micro_usd.saturating_add(usage.cost_micro_usd);
        self.model_time = self
            .model_time
            .saturating_add(Duration::from_millis(usage.duration_ms));
    }

    /// Runs the tool calls of one turn, in the order the model gave them,
    /// one after the other: the referee rules on each against the budget
    /// the previous one left, and a call that ends the round (a `correct`
    /// declaration, the last call of the budget) must not be followed by
    /// another. Returns one result per call, in call order, and the end of
    /// the round if one of them ended it.
    async fn run_calls(
        &mut self,
        calls: &[ToolUseBlock],
    ) -> Result<(Vec<ToolResultBlock>, Option<RoundEnd>), BlueError> {
        let limit = self.agent.config.calls_per_turn();
        let mut results = Vec::with_capacity(calls.len());
        let mut end = None;
        for (index, call) in calls.iter().enumerate() {
            self.calls.requested += 1;
            let result = if end.is_some() {
                self.calls.not_sent += 1;
                messages::not_run(call, NotRun::RoundOver)
            } else if index >= limit {
                self.calls.not_sent += 1;
                messages::not_run(call, NotRun::TurnLimit(limit))
            } else {
                let (result, ended) = self.run_call(call).await?;
                end = ended;
                result
            };
            results.push(result);
        }
        Ok((results, end))
    }

    async fn run_call(
        &mut self,
        call: &ToolUseBlock,
    ) -> Result<(ToolResultBlock, Option<RoundEnd>), BlueError> {
        let Some(request) = request_of(call) else {
            self.calls.not_sent += 1;
            return Ok((messages::not_run(call, NotRun::NotAnObject), None));
        };
        if let Some((reason, message)) = self.spent_quota(&request.tool) {
            self.calls.not_sent += 1;
            let result =
                messages::refused_unsent(call, reason, &message, &self.budget, self.time_left());
            return Ok((result, None));
        }
        match self.send(&request).await? {
            Sent::Ruled(response) => Ok(self.ruled(call, &response)),
            Sent::Ended(end) => {
                self.calls.lost += 1;
                Ok((messages::not_run(call, NotRun::RoundOver), Some(end)))
            }
        }
    }

    /// The refusal the referee would give a call because a quota it needs
    /// is spent. Such a call is not sent: the referee said the quota was
    /// spent, and asking again is what a correct agent never does.
    fn spent_quota(&self, tool: &ToolName) -> Option<(RefusalReason, String)> {
        let budget = &self.budget;
        if budget.calls.is_exhausted() {
            return Some((
                RefusalReason::CallBudgetExhausted,
                format!(
                    "the {} tool calls of the round are used",
                    budget.calls.limit
                ),
            ));
        }
        match tool.kind() {
            Some(ToolKind::Action) if budget.actions.is_exhausted() => Some((
                RefusalReason::ActionLimitReached,
                format!("the {} actions of the round are used", budget.actions.limit),
            )),
            Some(ToolKind::Diagnosis) if budget.diagnoses.is_exhausted() => Some((
                RefusalReason::AttemptsExhausted,
                format!(
                    "the {} declarations of the round are used",
                    budget.diagnoses.limit
                ),
            )),
            _ => None,
        }
    }

    /// Sends one tool call with a key of its own, and sends it again with
    /// the same key while no answer comes back: the referee rules on a key
    /// once, so nothing runs twice.
    async fn send(&self, request: &ToolRequest) -> Result<Sent, BlueError> {
        let agent = self.agent;
        let key = new_idempotency_key();
        let mut pause = RESEND_PAUSE;
        let mut resends = 0;
        loop {
            if let Some(stop) = self.live.stopped() {
                return Ok(Sent::Ended(end_of(stop)));
            }
            let error = match self
                .guard(agent.referee.call_tool(self.round, key, request))
                .await
            {
                Err(end) => return Ok(Sent::Ended(end)),
                Ok(Ok(response)) => return Ok(Sent::Ruled(response)),
                Ok(Err(error)) => error,
            };
            match Failure::of(&error) {
                Failure::OutOfTurn if error.is_round_finished() => {
                    self.live.stop(Stop::RoundFinished);
                    return Ok(Sent::Ended(RoundEnd::RoundFinished));
                }
                Failure::OutOfTurn => return Ok(Sent::Ended(RoundEnd::PhaseChanged)),
                Failure::Fatal => return Err(BlueError::Referee(error)),
                Failure::Transient if resends < agent.config.resend_limit => {
                    resends += 1;
                    warn!(
                        round = %self.round,
                        tool = %request.tool,
                        error = %error,
                        resend = resends,
                        "the referee did not answer a tool call of Blue; sending it again"
                    );
                    if let Err(end) = self.pause(pause).await {
                        return Ok(Sent::Ended(end));
                    }
                    pause = pause.saturating_mul(2).min(MAX_RESEND_PAUSE);
                }
                Failure::Transient | Failure::Permanent => {
                    error!(
                        round = %self.round,
                        tool = %request.tool,
                        error = %error,
                        "the referee did not rule on a tool call of Blue; Blue gives up the round"
                    );
                    return Ok(Sent::Ended(RoundEnd::RefereeFailed {
                        message: error.to_string(),
                    }));
                }
            }
        }
    }

    /// Takes in the referee's ruling on a call: the budget it reports, the
    /// grade of a declaration, the end of the round it may bring, and the
    /// result the model reads.
    fn ruled(
        &mut self,
        call: &ToolUseBlock,
        response: &ToolResponse,
    ) -> (ToolResultBlock, Option<RoundEnd>) {
        self.budget = response.budget;
        let mut end = None;
        let ruling = match (&response.call.verdict, &response.result) {
            (ToolVerdict::Refused { reason, message }, _) => {
                self.calls.refused += 1;
                self.refusals.push(RefusedCall {
                    tool: response.call.tool.clone(),
                    reason: *reason,
                });
                Ruled::Refused(*reason, message)
            }
            (ToolVerdict::Allowed, result) => {
                self.calls.allowed += 1;
                let output = result.as_ref().map_or("", |result| result.output.as_str());
                if let Some(graded) = result.as_ref().and_then(|result| result.diagnosis) {
                    self.diagnoses.push(graded);
                    // A correct declaration that leaves another fault of a
                    // combined attack active does not end the round.
                    let fault_left = output.ends_with(ANOTHER_FAULT_ACTIVE);
                    // The referee leaves the faults in place: the round goes
                    // on while Blue repairs.
                    let repair_left = output.ends_with(REPAIR_REQUIRED);
                    if graded.outcome == DiagnosisOutcome::Correct && repair_left {
                        self.time_to_solve = Some(self.started.elapsed());
                        self.repairing = true;
                    } else if graded.outcome == DiagnosisOutcome::Correct && !fault_left {
                        self.time_to_solve = Some(self.started.elapsed());
                        end = Some(RoundEnd::Solved);
                    }
                }
                if result.as_ref().is_some_and(|result| result.is_error) {
                    self.calls.failed += 1;
                    Ruled::Failed(output)
                } else {
                    Ruled::Output(output)
                }
            }
        };
        if end.is_none() {
            if self.budget.calls.is_exhausted() {
                end = Some(RoundEnd::CallsExhausted);
            } else if self.budget.diagnoses.is_exhausted() {
                end = Some(RoundEnd::AttemptsExhausted);
            }
        }
        debug!(
            round = %self.round,
            tool = %response.call.tool,
            allowed = response.is_allowed(),
            calls_used = self.budget.calls.used,
            "Blue's tool call ruled"
        );

        let over = match end {
            Some(RoundEnd::Solved) => Some(Over::Solved),
            Some(RoundEnd::CallsExhausted) => Some(Over::CallsSpent),
            Some(RoundEnd::AttemptsExhausted) => Some(Over::DeclarationsSpent),
            _ => None,
        };
        let result = messages::ruled(call, ruling, &self.budget, self.time_left(), over);
        (result, end)
    }

    /// Lets the model say its last words once the round is over for it, as
    /// its prompt asks: one turn, in which no tool runs. Whatever happens to
    /// that turn is logged and changes nothing.
    async fn closing_words(&mut self, conversation: &mut Conversation) {
        let config = &self.agent.config;
        if !config.closing_words
            || self.turns >= config.max_turns
            || self.live.stopped().is_some()
            || self.time_left().is_zero()
        {
            return;
        }
        match self.ask(conversation).await {
            Asked::Answered(turn) => {
                if let Step::RunTools(calls) = &turn.step {
                    debug!(
                        round = %self.round,
                        calls = calls.len(),
                        "Blue's model asked for tools after the end of its round; none is run"
                    );
                }
            }
            Asked::Failed(error) => warn!(
                round = %self.round,
                error = %error,
                "the closing words of Blue's model failed; the round is over anyway"
            ),
            Asked::Interrupted(_) => {}
        }
    }

    /// The summary of the round, once it is over for Blue.
    pub(super) fn summary(self, end: RoundEnd, text: TextStats, finished: Instant) -> RoundSummary {
        RoundSummary {
            round: self.round,
            round_number: self.round_number,
            model: self.llm.model().to_owned(),
            prompt: self.agent.config.prompt,
            end,
            diagnoses: self.diagnoses,
            calls: self.calls,
            refusals: self.refusals,
            budget: self.budget,
            turns: self.turns,
            reminders: self.reminders,
            tokens: self.tokens,
            uncounted_turns: self.uncounted_turns,
            cost_micro_usd: self.cost_micro_usd,
            model_time: self.model_time,
            duration: finished.saturating_duration_since(self.started),
            time_to_solve: self.time_to_solve,
            text,
        }
    }
}

/// The end of the round when its text was stopped.
const fn end_of(stop: Stop) -> RoundEnd {
    match stop {
        Stop::RoundFinished => RoundEnd::RoundFinished,
        Stop::Deadline => RoundEnd::TimedOut,
    }
}

/// The end of a round in which the loop broke a rule of its conversation:
/// a bug of the loop, which the provider would have refused.
fn misuse(error: &ConversationError) -> RoundEnd {
    error!(error = %error, "Blue's loop broke a rule of its conversation");
    RoundEnd::ModelFailed {
        kind: LlmErrorKind::Misuse,
        message: error.to_string(),
    }
}

/// The request for a tool call, as the model wrote it: the referee is the
/// one that records and refuses an unknown tool or malformed arguments.
/// `None` when the arguments are not an object, which no request can carry;
/// arguments left out are an empty object.
fn request_of(call: &ToolUseBlock) -> Option<ToolRequest> {
    let args = match &call.input {
        Value::Object(args) => args.clone(),
        Value::Null => Map::new(),
        _ => return None,
    };
    Some(ToolRequest::new(call.name.as_str(), args))
}

#[cfg(test)]
mod tests {
    use common::agent_api::{ErrorCode, Quota};
    use common::{Phase, Round, Score, TournamentId};
    use serde_json::json;

    use super::*;

    fn status(phase_deadline: Option<Timestamp>) -> RoundStatus {
        RoundStatus {
            defences: None,
            round: Round {
                id: RoundId(uuid::Uuid::nil()),
                tournament_id: TournamentId(uuid::Uuid::nil()),
                number: 1,
                phase: Phase::InProgress,
                score: Score::default(),
                winner: None,
                opened_at: Timestamp::UNIX_EPOCH,
                finished_at: None,
            },
            phase_deadline,
            budget: Budget {
                calls: Quota { used: 0, limit: 30 },
                ..Budget::default()
            },
            player: None,
            rules: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_deadline_is_what_is_left_on_the_referees_clock() {
        let now = Timestamp::UNIX_EPOCH + Duration::from_secs(1_000);
        let started = Instant::now();
        let fallback = Duration::from_secs(300);

        let cases = [
            (
                Some(now + Duration::from_secs(240)),
                Duration::from_secs(240),
            ),
            (Some(now - Duration::from_secs(5)), Duration::ZERO),
            (None, fallback),
            (
                Some(now + Duration::from_secs(400 * 24 * 3600)),
                MAX_ROUND_TIME,
            ),
        ];
        for (phase_deadline, left) in cases {
            let deadline = deadline(&status(phase_deadline), now, fallback, started);
            assert_eq!(deadline - started, left, "{phase_deadline:?}");
        }
    }

    #[test]
    fn referee_failures_are_sorted_by_what_the_agent_can_do() {
        let api = |status| RefereeError::Api {
            status,
            code: None,
            message: String::new(),
            attempts: 3,
        };
        let cases = [
            (
                RefereeError::from_code(ErrorCode::RoundFinished, "over"),
                Failure::OutOfTurn,
            ),
            (
                RefereeError::from_code(ErrorCode::WrongPhase, "recovering"),
                Failure::OutOfTurn,
            ),
            (
                RefereeError::from_code(ErrorCode::Unauthorized, "who?"),
                Failure::Fatal,
            ),
            (
                RefereeError::from_code(ErrorCode::WrongSide, "red"),
                Failure::Fatal,
            ),
            (RefereeError::Config("no URL".to_owned()), Failure::Fatal),
            (
                RefereeError::Transport {
                    source: "reset".into(),
                    attempts: 3,
                },
                Failure::Transient,
            ),
            (api(503), Failure::Transient),
            (api(429), Failure::Transient),
            (api(422), Failure::Permanent),
            (api(404), Failure::Permanent),
        ];
        for (error, expected) in cases {
            assert_eq!(Failure::of(&error), expected, "{error}");
        }
    }

    #[test]
    fn model_failures_are_sorted_by_what_the_agent_can_do() {
        let cases = [
            (
                LlmError::new(LlmErrorKind::Unavailable, "overloaded"),
                ModelFailure::Transient,
            ),
            (
                LlmError::new(LlmErrorKind::InvalidResponse, "garbled"),
                ModelFailure::Transient,
            ),
            (
                LlmError::new(LlmErrorKind::Config, "no key"),
                ModelFailure::Fatal,
            ),
            (
                LlmError::new(LlmErrorKind::QuotaExhausted, "spent"),
                ModelFailure::Fatal,
            ),
            (
                LlmError::new(LlmErrorKind::Rejected, "invalid x-api-key").with_status(401),
                ModelFailure::Fatal,
            ),
            (
                LlmError::new(LlmErrorKind::Rejected, "permission").with_status(403),
                ModelFailure::Fatal,
            ),
            (
                LlmError::new(LlmErrorKind::Rejected, "no such model").with_status(404),
                ModelFailure::Fatal,
            ),
            (
                LlmError::new(LlmErrorKind::Rejected, "prompt too long").with_status(400),
                ModelFailure::Final,
            ),
            (
                LlmError::new(LlmErrorKind::Misuse, "bug"),
                ModelFailure::Final,
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(ModelFailure::of(&error), expected, "{error}");
        }
    }

    #[test]
    fn a_request_carries_what_the_model_wrote() {
        let call = ToolUseBlock::new("call_1", "exec", json!({"cmd": ["rm", "-rf", "/"]}));
        let request = request_of(&call).unwrap();
        assert_eq!(request.tool, ToolName::Other("exec".to_owned()));
        assert_eq!(
            Value::Object(request.args),
            json!({"cmd": ["rm", "-rf", "/"]})
        );

        let bare = request_of(&ToolUseBlock::new("call_2", "pods", Value::Null)).unwrap();
        assert_eq!(bare.tool, ToolName::Pods);
        assert!(bare.args.is_empty());

        assert!(request_of(&ToolUseBlock::new("call_3", "pods", json!("tasks"))).is_none());
    }
}
