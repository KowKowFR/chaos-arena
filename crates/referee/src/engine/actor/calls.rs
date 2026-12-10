//! The tool calls other than `declare`: ruled on by the engine, run outside
//! it.
//!
//! A call goes through the engine twice, and runs in between on a task of
//! its own, so that a cluster or a Prometheus that is slow to answer holds
//! up no other request, no reading of the SLOs and no deadline:
//!
//! 1. [`Actor::rule_tool`] rules on it like on any request of an agent: the
//!    round, the idempotency key, the turn, then the guardrails
//!    ([`rule_tool`]). A refusal is recorded, published (`tool.call`) and
//!    answered at once. An allowed call is counted against the budget and
//!    recorded as allowed **before it runs**, like a fault is stored before
//!    it is applied, with the answer its key gives if its result is lost
//!    ([`rules::lost_result`]): a call recorded as allowed never runs twice.
//! 2. The engine starts it on a task of its own ([`Actor::start`]), which
//!    executes it with [`tools::execute`] for [`TOOL_TIMEOUT`] at most, with
//!    the instant it was allowed as its `now`, and hands back what it gave
//!    ([`Returned`]). The engine starts it, not the request: a client that
//!    goes away cannot leave a call recorded as allowed that never runs.
//! 3. [`Actor::complete_tool`] records its result (or its refusal by the
//!    tool, for a pod that does not exist) and the answer of its key in one
//!    change, publishes `tool.call` then `tool.result`, both dated when the
//!    call returned, and answers every request waiting for it.
//!
//! After each call it publishes, the engine scores the round again, as it
//! does after a diagnosis: a refused call or a useless action counts at
//! once, not at the next SLO sample. The scoring judges whether an action
//! was useless from the events; the engine records that flag with the end
//! of the round.
//!
//! A request waits for the answer of its call ([`Ruled::Waiting`]); so does
//! the same request sent again while the call runs: two requests with one
//! key are answered one after the other, and the tool runs once.
//!
//! **The deadline.** A call is ruled on with the referee's clock when the
//! engine takes it: from the deadline of the phase on it gets
//! `round_finished`. A call allowed before the deadline runs to its end and
//! keeps its answer, even when the round ends while it runs (the contract:
//! a request the referee ruled on before the round ended keeps its answer).
//! The round still ends at its deadline, and the cleanup of the round waits
//! until none of its calls runs before it removes the fault, so that the
//! removal is the last change the round makes to the cluster.

use std::sync::Arc;

use common::agent_api::{Budget, IdempotencyKey, ToolArgs, ToolRequest, ToolResponse};
use common::{
    EventPayload, RefusalReason, RoundId, Side, Timestamp, ToolCall, ToolCallId, ToolKind,
    ToolVerdict,
};
use sqlx::types::Uuid;
use tokio::sync::watch;

use super::{after, index, internal, keyed, Actor, Run, Stage};
use crate::cluster::Cluster;
use crate::engine::guardrails::{rule_tool, ToolRuling};
use crate::engine::rules::{self, Fingerprint};
use crate::engine::settings::TOOL_TIMEOUT;
use crate::engine::store::{CompletedCall, RecordedCall};
use crate::engine::{Engine, RequestError};
use crate::tools::prometheus::Prometheus;
use crate::tools::{self, ToolContext, ToolOutcome, ToolOutput};

/// The answer of a call that runs, once it is known: the response, or the
/// cause of an internal error.
pub(in crate::engine) type Answer = watch::Receiver<Option<Result<ToolResponse, String>>>;

/// What the engine makes of a tool call it is asked to rule on.
pub(in crate::engine) enum Ruled {
    /// The answer: a refusal, or the answer stored for a key used before.
    Answered(ToolResponse),
    /// The call runs, this request's or the same one sent before: its
    /// answer comes on this channel.
    Waiting(Answer),
}

/// An allowed call, as it runs outside the engine.
#[derive(Debug)]
struct Ticket {
    side: Side,
    key: IdempotencyKey,
    round: RoundId,
    args: ToolArgs,
    /// When the engine allowed it: the `now` of its [`ToolContext`].
    now: Timestamp,
}

/// What a call gave once it ran, handed back to the engine.
#[derive(Debug)]
pub(super) struct Returned {
    ticket: Ticket,
    outcome: ToolOutcome,
}

/// How many returned calls may wait for the engine; past that, the tasks
/// that ran them wait their turn.
pub(super) const RETURNED_QUEUE: usize = 64;

/// A call that runs, as the engine keeps it until it returns.
pub(super) struct Running {
    round: RoundId,
    /// The call as recorded: allowed.
    call: ToolCall,
    request: Fingerprint,
    /// The budget of the side after the call.
    budget: Budget,
    /// When it was allowed.
    since: Timestamp,
    answer: watch::Sender<Option<Result<ToolResponse, String>>>,
}

impl Actor {
    /// Rules on a call of `side` to a tool other than `declare`; see the
    /// [module documentation](self).
    pub(super) async fn rule_tool(
        &mut self,
        side: Side,
        round: RoundId,
        key: IdempotencyKey,
        request: ToolRequest,
        now: Timestamp,
    ) -> Result<Ruled, RequestError> {
        let fingerprint = Engine::tools_fingerprint(round, &request);
        let located = self.locate(round).await?;
        if let Some(running) = self.calls.get(&(side, key)) {
            if running.request != fingerprint {
                return Err(RequestError::KeyReused(key));
            }
            return Ok(Ruled::Waiting(running.answer.subscribe()));
        }
        if let Some(answer) = self.replay(side, key, &fingerprint).await? {
            return Ok(Ruled::Answered(answer));
        }
        self.check_turn(&located, side, now)?;
        let (Some(run), Some(live)) = (&self.run, self.live()) else {
            return Err(internal("no round is played"));
        };

        let limits = rules::limits(side, &run.tournament.config, &self.deps.settings);
        let diagnoses = match side {
            Side::Blue => live.diagnoses,
            Side::Red => 0,
        };
        let mut used = live.used[index(side)];
        let context = ToolContext {
            cluster: self.deps.cluster.as_ref(),
            prometheus: self.deps.prometheus.as_ref(),
            round,
            side,
            now,
        };
        let ruling = rule_tool(
            side,
            rules::budget(limits, used, diagnoses),
            &request,
            |args| tools::check(&context, args),
        );
        // Recorded, answered and published as sent, but for U+0000, which
        // the database refuses.
        let call = ToolCall {
            id: ToolCallId(Uuid::new_v4()),
            side,
            tool: tools::storable_tool(&request.tool),
            args: tools::storable_args(&request.args),
            verdict: ToolVerdict::Allowed,
        };

        match ruling {
            ToolRuling::Refuse { reason, message } => {
                if reason != RefusalReason::CallBudgetExhausted {
                    used.calls += 1;
                }
                let call = ToolCall {
                    verdict: ToolVerdict::Refused { reason, message },
                    ..call
                };
                let response = ToolResponse {
                    call: call.clone(),
                    result: None,
                    budget: rules::budget(limits, used, diagnoses),
                };
                let recorded = RecordedCall {
                    round,
                    call: call.clone(),
                    result: None,
                    recovering_since: None,
                    answer: keyed(side, key, round, &fingerprint, &response)?,
                    lifted: None,
                    keeps_faults: false,
                };
                self.deps
                    .store
                    .record_call(&recorded)
                    .await
                    .map_err(internal)?;
                if let Some(live) = self.live_mut() {
                    live.used[index(side)] = used;
                }
                tracing::info!(
                    round_id = %round,
                    %side,
                    tool = catalogue_name(&call),
                    %reason,
                    "tool call refused"
                );
                self.publish(round, now, EventPayload::ToolCall(call)).await;
                self.rescore(now).await;
                self.show_play();
                Ok(Ruled::Answered(response))
            }
            ToolRuling::Run(args) => {
                used.calls += 1;
                if args.tool().kind() == Some(ToolKind::Action) {
                    used.actions += 1;
                }
                let budget = rules::budget(limits, used, diagnoses);
                let lost = ToolResponse {
                    call: call.clone(),
                    result: Some(rules::lost_result(&call)),
                    budget,
                };
                let recorded = RecordedCall {
                    round,
                    call: call.clone(),
                    result: None,
                    recovering_since: None,
                    answer: keyed(side, key, round, &fingerprint, &lost)?,
                    lifted: None,
                    keeps_faults: false,
                };
                self.deps
                    .store
                    .record_call(&recorded)
                    .await
                    .map_err(internal)?;
                if let Some(live) = self.live_mut() {
                    live.used[index(side)] = used;
                }
                self.show_play();

                let (answer, waiting) = watch::channel(None);
                self.calls.insert(
                    (side, key),
                    Running {
                        round,
                        call,
                        request: fingerprint,
                        budget,
                        since: now,
                        answer,
                    },
                );
                self.start(Ticket {
                    side,
                    key,
                    round,
                    args,
                    now,
                });
                Ok(Ruled::Waiting(waiting))
            }
        }
    }

    /// Runs an allowed call on a task of its own, which hands back what it
    /// gave on the queue of returned calls.
    fn start(&self, ticket: Ticket) {
        let cluster = Arc::clone(&self.deps.cluster);
        let prometheus = Arc::clone(&self.deps.prometheus);
        let returned = self.returned_tx.clone();
        tokio::spawn(async move {
            let outcome = execute(&ticket, cluster, prometheus).await;
            // An engine that stopped records nothing more: the call stays
            // allowed without a result, and its key answers that the result
            // was lost.
            let _ = returned.send(Returned { ticket, outcome }).await;
        });
    }

    /// Records what an allowed call gave, publishes it and answers whoever
    /// waits for it; see the [module documentation](self).
    pub(super) async fn complete_tool(&mut self, returned: Returned, now: Timestamp) {
        let Returned { ticket, outcome } = returned;
        let Some(running) = self.calls.remove(&(ticket.side, ticket.key)) else {
            tracing::warn!(round_id = %ticket.round, "a tool call returned that the engine was not waiting for");
            return;
        };
        let Running {
            round,
            call,
            request,
            mut budget,
            answer,
            ..
        } = running;
        let side = call.side;

        let (call, result) = match outcome {
            ToolOutcome::Ran(output) => {
                let result = output.result(call.id);
                (call, Some(result))
            }
            ToolOutcome::Refused(refusal) => {
                // A refused action uses no action. The actions are refused
                // from their arguments only, which were checked before they
                // ran, so this does not happen; the count stays right if it
                // ever does.
                if call.tool.kind() == Some(ToolKind::Action) {
                    budget.actions.used = budget.actions.used.saturating_sub(1);
                    self.give_back_action(round, side);
                }
                let verdict = ToolVerdict::Refused {
                    reason: refusal.reason(),
                    message: refusal.message().to_owned(),
                };
                (ToolCall { verdict, ..call }, None)
            }
        };
        let response = ToolResponse {
            call: call.clone(),
            result: result.clone(),
            budget,
        };
        let ended = match keyed(side, ticket.key, round, &request, &response) {
            Ok(answer) => {
                let completed = CompletedCall {
                    round,
                    call: call.clone(),
                    result: result.clone(),
                    answer,
                };
                self.deps
                    .store
                    .complete_call(&completed)
                    .await
                    .map_err(|error| error.to_string())
            }
            Err(error) => Err(cause(error)),
        };

        match ended {
            Ok(()) => {
                self.publish(round, now, EventPayload::ToolCall(call)).await;
                if let Some(result) = result {
                    self.publish(round, now, EventPayload::ToolResult(result))
                        .await;
                }
                // Counted in the score at once, while the round is played;
                // nothing is scored after its end.
                if self.live().is_some_and(|live| live.round.id == round) {
                    self.rescore(now).await;
                }
                answer.send_replace(Some(Ok(response)));
            }
            Err(error) => {
                tracing::error!(%error, round_id = %round, "the end of a tool call could not be recorded: its key answers that its result was lost");
                answer.send_replace(Some(Err(error)));
            }
        }
        self.resume_cleanup(round, now);
    }

    /// Whether the cleanup must wait for calls of its round that still run,
    /// which it does by trying again later. A call runs for
    /// [`TOOL_TIMEOUT`] at most: one older than that and the retry delay is
    /// not waited for.
    pub(super) fn postpone_cleanup(&mut self, now: Timestamp) -> bool {
        let retry_delay = self.deps.settings.retry_delay;
        let Some(Run {
            stage: Stage::Cleaning(cleaning),
            ..
        }) = &mut self.run
        else {
            return false;
        };
        let round = cleaning.round.id;
        let running = self.calls.values().any(|running| {
            running.round == round && now < after(running.since, TOOL_TIMEOUT + retry_delay)
        });
        if running {
            cleaning.next_attempt = after(now, retry_delay);
        }
        running
    }

    /// Lets a cleanup that waits for the calls of `round` go on once the
    /// last one returned.
    fn resume_cleanup(&mut self, round: RoundId, now: Timestamp) {
        if self.calls.values().any(|running| running.round == round) {
            return;
        }
        if let Some(Run {
            stage: Stage::Cleaning(cleaning),
            ..
        }) = &mut self.run
        {
            if cleaning.round.id == round {
                cleaning.next_attempt = cleaning.next_attempt.min(now);
            }
        }
    }

    /// Gives back to `side` an action of `round`, while the round is played.
    fn give_back_action(&mut self, round: RoundId, side: Side) {
        let Some(live) = self.live_mut() else {
            return;
        };
        if live.round.id != round {
            return;
        }
        let used = &mut live.used[index(side)];
        used.actions = used.actions.saturating_sub(1);
        self.show_play();
    }
}

/// Waits for the answer of a call that runs.
pub(in crate::engine) async fn wait(mut answer: Answer) -> Result<ToolResponse, RequestError> {
    let known = answer
        .wait_for(Option::is_some)
        .await
        .map(|known| known.clone())
        .map_err(|_| internal("the round engine stopped while the tool call ran"))?;
    match known {
        Some(Ok(response)) => Ok(response),
        Some(Err(error)) => Err(internal(error)),
        None => Err(internal("the tool call ended without an answer")),
    }
}

/// [`tools::execute`] on a task of its own, for [`TOOL_TIMEOUT`] at most. A
/// call that does not return in time, or whose task stops, failed.
async fn execute(
    ticket: &Ticket,
    cluster: Arc<dyn Cluster>,
    prometheus: Arc<dyn Prometheus>,
) -> ToolOutcome {
    let tool = ticket.args.tool();
    let (round, side, now) = (ticket.round, ticket.side, ticket.now);
    let args = ticket.args.clone();
    let mut task = tokio::spawn(async move {
        let context = ToolContext {
            cluster: cluster.as_ref(),
            prometheus: prometheus.as_ref(),
            round,
            side,
            now,
        };
        tools::execute(&context, &args).await
    });

    match tokio::time::timeout(TOOL_TIMEOUT, &mut task).await {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(error)) => {
            tracing::error!(%error, round_id = %round, %tool, "a tool call stopped before it returned");
            ToolOutcome::Ran(ToolOutput::failure(&tool, "the referee could not run it"))
        }
        Err(_) => {
            task.abort();
            tracing::warn!(round_id = %round, %tool, "a tool call did not return in time");
            let seconds = TOOL_TIMEOUT.as_secs();
            let cause = match tool.kind() {
                Some(ToolKind::Action) => format!(
                    "no answer within {seconds} s: the change may have been made all the same"
                ),
                _ => format!("no answer within {seconds} s"),
            };
            ToolOutcome::Ran(ToolOutput::failure(&tool, &cause))
        }
    }
}

/// The tool of a call for the logs: a name outside the catalogue is written
/// by a model and is not repeated.
fn catalogue_name(call: &ToolCall) -> &str {
    match call.tool.kind() {
        Some(_) => call.tool.as_str(),
        None => "(not in the catalogue)",
    }
}

/// The cause of an internal error, for the log and the requests that wait.
fn cause(error: RequestError) -> String {
    match error {
        RequestError::Internal(source) => source.to_string(),
        other => other.to_string(),
    }
}
