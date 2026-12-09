//! Delivery of the usage records to the referee: once each, in the
//! background, without making the game wait.

use std::collections::VecDeque;
use std::fmt;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use common::agent_api::IdempotencyKey;
use common::{LlmUsage, RoundId, Side};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::record::PricedCall;
use super::table::{CostBasis, PriceTable};
use crate::llm::{CallUsage, LlmError, Turn};
use crate::referee_client::{new_idempotency_key, Referee, RefereeError};

/// How a [`UsageReporter`] queues and retries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReporterOptions {
    /// Most records waiting for delivery at once; `0` is taken as `1`. A
    /// record that comes while the queue is full is not queued: it is logged
    /// at ERROR with its key and body, and counted in
    /// [`UsageStats::dropped`]. Default: 10,000, more calls than a whole
    /// tournament makes.
    pub capacity: usize,
    /// Wait after the first failed attempt. Default: 1 s.
    pub initial_backoff: Duration,
    /// Longest wait between two attempts. Default: 30 s.
    pub max_backoff: Duration,
}

impl Default for ReporterOptions {
    fn default() -> Self {
        Self {
            capacity: 10_000,
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
        }
    }
}

impl ReporterOptions {
    /// The wait after `failures` failed attempts in a row (1 for the first):
    /// `initial_backoff × 2^(failures − 1)`, at most `max_backoff`.
    #[must_use]
    pub fn backoff(&self, failures: u32) -> Duration {
        let factor = 2u32
            .checked_pow(failures.saturating_sub(1))
            .unwrap_or(u32::MAX);
        self.initial_backoff
            .checked_mul(factor)
            .unwrap_or(self.max_backoff)
            .min(self.max_backoff)
    }
}

/// A record waiting for delivery, with the key every attempt sends it with.
///
/// Sending it again with this key, by any means, stores it at most once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReport {
    /// The identity of the model call.
    pub key: IdempotencyKey,
    /// The record.
    pub usage: LlmUsage,
}

/// What [`UsageReporter::record`] did with one model call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// The identity of the call: the idempotency key of every attempt to
    /// report it.
    pub key: IdempotencyKey,
    /// The record, priced.
    pub call: PricedCall,
    /// Whether it was queued for delivery. `false` when the queue was full
    /// or the reporter shut down: the record was logged at ERROR with its
    /// key and body instead, and counted in [`UsageStats::dropped`].
    pub queued: bool,
}

/// What a reporter did since it started.
///
/// Every recorded call is in exactly one of `delivered`, `pending`,
/// `rejected` and `dropped` ([`UsageStats::is_balanced`]). The last three
/// counters flag the estimates to look at: a run whose `fallback_priced` and
/// `uncounted` are zero has a cost computed from published prices and
/// reported counts only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UsageStats {
    /// Model calls recorded: one per call.
    pub recorded: u64,
    /// Records the referee acknowledged.
    pub delivered: u64,
    /// Records waiting for delivery, the one being sent included.
    pub pending: u64,
    /// Records the referee refused for good (an error status other than a
    /// retryable one): each was logged at ERROR with its key and body.
    pub rejected: u64,
    /// Records that were never queued (queue full, or after the shutdown):
    /// each was logged at ERROR with its key and body.
    pub dropped: u64,
    /// Attempts that failed and were retried later.
    pub failed_attempts: u64,
    /// Calls of a Claude model the price table does not list, priced at
    /// the fallback rates ([`CostBasis::Fallback`]).
    pub fallback_priced: u64,
    /// Calls of a local model, priced at zero ([`CostBasis::Local`]).
    pub local: u64,
    /// Calls without token counts, recorded with zero tokens and a zero
    /// cost.
    pub uncounted: u64,
}

impl UsageStats {
    /// Whether every recorded call is delivered, pending, rejected or
    /// dropped.
    #[must_use]
    pub const fn is_balanced(&self) -> bool {
        self.recorded
            == self
                .delivered
                .saturating_add(self.pending)
                .saturating_add(self.rejected)
                .saturating_add(self.dropped)
    }
}

/// What [`UsageReporter::shutdown`] could not deliver.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShutdownSummary {
    /// The counters once the reporter stopped.
    pub stats: UsageStats,
    /// The records still undelivered, oldest first. Each was logged at
    /// ERROR with its key and body; an attempt may have reached the referee
    /// before the deadline, so replay them with their keys only.
    pub undelivered: Vec<PendingReport>,
}

/// The reporter was started outside a Tokio runtime.
#[derive(Debug, thiserror::Error)]
#[error("the usage reporter must be started inside a Tokio runtime")]
pub struct StartError(#[from] tokio::runtime::TryCurrentError);

/// Reports the usage of each model call to the referee, exactly once,
/// without making the caller wait.
///
/// [`UsageReporter::record`] prices the call, draws its idempotency key,
/// queues the record and returns at once. A task in the background sends the
/// queue in order through the [`Referee`] it was given. A failed attempt is
/// retried, with the same key and the same body, after a wait that doubles
/// from [`ReporterOptions::initial_backoff`] up to
/// [`ReporterOptions::max_backoff`], until it succeeds or the reporter shuts
/// down. A record the referee refuses for good is dropped and logged.
///
/// The records go out with the key of the referee client, so the side of a
/// record must be that client's side; a process that plays both sides runs
/// one reporter per side.
///
/// Cheap to clone: clones share the queue. When the last clone is dropped,
/// the task delivers what is left, then stops; [`UsageReporter::shutdown`]
/// does the same within a deadline and says what it could not deliver.
#[derive(Clone)]
pub struct UsageReporter {
    handle: Arc<Handle>,
}

impl fmt::Debug for UsageReporter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UsageReporter")
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

/// Owned by the clones of a reporter: closes it when the last one goes.
struct Handle {
    shared: Arc<Shared>,
    /// The background task, until a shutdown stops it. The lock is held
    /// while the shutdown waits, so that a second one waits for the first.
    task: tokio::sync::Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.shared.close();
    }
}

/// What the clones and the background task share.
struct Shared {
    referee: Box<dyn Referee>,
    prices: PriceTable,
    options: ReporterOptions,
    state: Mutex<State>,
    /// Wakes the task: a new record, or the reporter closing.
    wake: Notify,
    /// Signals every outcome of an attempt, for [`UsageReporter::flush`].
    changed: Notify,
}

struct State {
    /// The records to deliver, oldest first. A record leaves it only once
    /// its fate is known: the one being sent is still in it.
    queue: VecDeque<Queued>,
    /// No record is accepted any more; the task stops once the queue is
    /// empty.
    closing: bool,
    /// The counters, but for `pending`, which is the length of the queue.
    stats: UsageStats,
    /// Whether the records left in the queue were already logged as
    /// undelivered.
    left_logged: bool,
}

struct Queued {
    report: PendingReport,
    /// Failed attempts so far.
    failures: u32,
}

impl State {
    fn stats(&self) -> UsageStats {
        UsageStats {
            pending: u64::try_from(self.queue.len()).unwrap_or(u64::MAX),
            ..self.stats
        }
    }
}

/// What became of a record that left the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Settled {
    Delivered,
    Rejected,
}

/// What the answer to an attempt means for the record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// The referee has it.
    Delivered,
    /// Nothing says the referee has it, and another attempt can succeed.
    Retry,
    /// The referee refuses it and will refuse it again.
    Rejected,
}

impl Verdict {
    fn of(result: &Result<(), RefereeError>) -> Self {
        match result {
            Ok(()) => Self::Delivered,
            // A success status: the referee stored the record, whatever the
            // body said.
            Err(RefereeError::Decode { .. }) => Self::Delivered,
            Err(RefereeError::Transport { .. }) => Self::Retry,
            Err(RefereeError::Api { status, .. }) if is_transient(*status) => Self::Retry,
            Err(
                RefereeError::Api { .. }
                | RefereeError::OutOfTurn { .. }
                | RefereeError::Unauthorized { .. }
                | RefereeError::WrongSide { .. }
                | RefereeError::Config(_)
                | RefereeError::Encode(_),
            ) => Self::Rejected,
        }
    }
}

/// The error statuses a later attempt can get past: a timeout, a rate limit
/// and any server error.
fn is_transient(status: u16) -> bool {
    status == 408 || status == 429 || status >= 500
}

impl UsageReporter {
    /// Starts a reporter that delivers through `referee`, with the prices
    /// of `prices`.
    ///
    /// # Errors
    ///
    /// When it is not called inside a Tokio runtime, which runs its
    /// background task.
    pub fn start(
        referee: impl Referee + 'static,
        prices: PriceTable,
        options: ReporterOptions,
    ) -> Result<Self, StartError> {
        let runtime = tokio::runtime::Handle::try_current()?;
        let shared = Arc::new(Shared {
            referee: Box::new(referee),
            prices,
            options: ReporterOptions {
                capacity: options.capacity.max(1),
                ..options
            },
            state: Mutex::new(State {
                queue: VecDeque::new(),
                closing: false,
                stats: UsageStats::default(),
                left_logged: false,
            }),
            wake: Notify::new(),
            changed: Notify::new(),
        });
        let task = runtime.spawn(deliver(Arc::clone(&shared)));
        Ok(Self {
            handle: Arc::new(Handle {
                shared,
                task: tokio::sync::Mutex::new(Some(task)),
            }),
        })
    }

    fn shared(&self) -> &Shared {
        &self.handle.shared
    }

    /// Records one model call made for `round` by `side`, and queues its
    /// report. Returns at once: it never waits for the referee.
    ///
    /// Call it exactly once per model call, as soon as its usage is known:
    /// the key of the call is drawn here, and a second call for the same
    /// usage is a second record.
    pub fn record(&self, round: RoundId, side: Side, usage: &CallUsage) -> Receipt {
        let shared = self.shared();
        let call = shared.prices.price_call(round, side, usage);
        let key = new_idempotency_key();

        let mut state = shared.lock();
        state.stats.recorded += 1;
        match call.basis {
            CostBasis::Table => {}
            CostBasis::Local => state.stats.local += 1,
            CostBasis::Fallback => state.stats.fallback_priced += 1,
        }
        if !call.counted {
            state.stats.uncounted += 1;
        }
        let refusal = if state.closing {
            Some("the reporter is shut down")
        } else if state.queue.len() >= shared.options.capacity {
            Some("the queue of undelivered records is full")
        } else {
            None
        };
        if refusal.is_some() {
            state.stats.dropped += 1;
        } else {
            state.queue.push_back(Queued {
                report: PendingReport {
                    key,
                    usage: call.usage.clone(),
                },
                failures: 0,
            });
        }
        drop(state);

        log_recorded(key, &call);
        match refusal {
            None => shared.wake.notify_one(),
            Some(reason) => tracing::error!(
                key = %key,
                body = %body(&call.usage),
                reason,
                "usage record dropped: it was not queued and will not be delivered"
            ),
        }
        Receipt {
            key,
            call,
            queued: refusal.is_none(),
        }
    }

    /// Records the model call behind the outcome of a turn, whether the turn
    /// returned or failed: [`Turn::usage`], or [`LlmError::usage`] for a
    /// failure after a request was made. Records nothing, and returns
    /// `None`, when the failed turn sent nothing.
    pub fn record_turn(
        &self,
        round: RoundId,
        side: Side,
        outcome: &Result<Turn, LlmError>,
    ) -> Option<Receipt> {
        let usage = match outcome {
            Ok(turn) => Some(&turn.usage),
            Err(error) => error.usage(),
        };
        usage.map(|usage| self.record(round, side, usage))
    }

    /// What the reporter did so far.
    #[must_use]
    pub fn stats(&self) -> UsageStats {
        self.shared().lock().stats()
    }

    /// Waits until the queue is empty, every record delivered or refused,
    /// for `timeout` at most. Returns whether it is.
    ///
    /// It only waits: the records go out at the pace of the background
    /// task, retries and their waits included.
    pub async fn flush(&self, timeout: Duration) -> bool {
        let shared = self.shared();
        let deadline = Instant::now().checked_add(timeout);
        loop {
            let mut changed = pin!(shared.changed.notified());
            changed.as_mut().enable();
            if shared.lock().queue.is_empty() {
                return true;
            }
            match deadline {
                Some(deadline) => {
                    if tokio::time::timeout_at(deadline, changed).await.is_err() {
                        return shared.lock().queue.is_empty();
                    }
                }
                None => changed.await,
            }
        }
    }

    /// Stops the reporter: refuses new records, delivers what is queued
    /// within `timeout`, then stops the background task.
    ///
    /// Without a referee to deliver to, it gives up at the deadline, even in
    /// the middle of an attempt, and returns the records it could not
    /// deliver after logging each at ERROR with its key and body. A shutdown
    /// called while another one runs waits for it; called again, it returns
    /// the same records without logging them twice.
    pub async fn shutdown(&self, timeout: Duration) -> ShutdownSummary {
        let shared = self.shared();
        shared.close();

        {
            let mut task = self.handle.task.lock().await;
            if let Some(mut running) = task.take() {
                if tokio::time::timeout(timeout, &mut running).await.is_err() {
                    running.abort();
                    // Cancelled at its next await: the attempt in flight is
                    // dropped and its record stays in the queue.
                    let _cancelled = running.await;
                }
            }
        }

        let mut state = shared.lock();
        let undelivered: Vec<PendingReport> = state
            .queue
            .iter()
            .map(|queued| queued.report.clone())
            .collect();
        let log = !state.left_logged;
        state.left_logged = true;
        let stats = state.stats();
        drop(state);

        if log {
            for report in &undelivered {
                log_undelivered(report, "not delivered before the shutdown deadline");
            }
        }
        ShutdownSummary { stats, undelivered }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Refuses new records; the task stops once the queue is empty.
    fn close(&self) {
        self.lock().closing = true;
        self.wake.notify_one();
    }

    /// The oldest record to deliver, once there is one; `None` when the
    /// reporter is closing and nothing is left.
    async fn next_report(&self) -> Option<PendingReport> {
        loop {
            let mut wake = pin!(self.wake.notified());
            wake.as_mut().enable();
            {
                let state = self.lock();
                if let Some(queued) = state.queue.front() {
                    return Some(queued.report.clone());
                }
                if state.closing {
                    return None;
                }
            }
            wake.await;
        }
    }

    /// Takes a record whose fate is known out of the queue.
    fn settle(&self, key: IdempotencyKey, settled: Settled) {
        let mut state = self.lock();
        if let Some(position) = state
            .queue
            .iter()
            .position(|queued| queued.report.key == key)
        {
            state.queue.remove(position);
        }
        match settled {
            Settled::Delivered => state.stats.delivered += 1,
            Settled::Rejected => state.stats.rejected += 1,
        }
        drop(state);
        self.changed.notify_waiters();
    }

    /// Moves a record whose attempt failed to the back of the queue, so
    /// that one record the referee keeps failing on does not hold the
    /// others. Returns its failures so far and whether the reporter is
    /// closing.
    fn requeue(&self, key: IdempotencyKey) -> (u32, bool) {
        let mut state = self.lock();
        state.stats.failed_attempts += 1;
        let mut failures = 0;
        if let Some(position) = state
            .queue
            .iter()
            .position(|queued| queued.report.key == key)
        {
            if let Some(mut queued) = state.queue.remove(position) {
                queued.failures = queued.failures.saturating_add(1);
                failures = queued.failures;
                state.queue.push_back(queued);
            }
        }
        let closing = state.closing;
        drop(state);
        self.changed.notify_waiters();
        (failures, closing)
    }

    /// Waits `delay` before the next attempt. A shutdown that starts during
    /// the wait ends it, so that the queue is flushed at once; once closing,
    /// the waits are kept, so that a referee that is down is not hammered
    /// until the deadline.
    async fn back_off(&self, delay: Duration, closing: bool) {
        let until = Instant::now().checked_add(delay);
        loop {
            let mut wake = pin!(self.wake.notified());
            wake.as_mut().enable();
            if !closing && self.lock().closing {
                return;
            }
            match until {
                Some(until) => {
                    if tokio::time::timeout_at(until, wake).await.is_err() {
                        return;
                    }
                }
                None => wake.await,
            }
        }
    }
}

impl Drop for Shared {
    /// The last owner is gone with records still queued: the runtime
    /// stopped the task before it could deliver them, and nothing else
    /// will. They are logged so that they can be replayed.
    fn drop(&mut self) {
        let state = self.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        if state.left_logged {
            return;
        }
        for queued in &state.queue {
            log_undelivered(&queued.report, "the reporter stopped before delivering it");
        }
    }
}

/// The background task: delivers the queue until the reporter closes and
/// the queue is empty.
async fn deliver(shared: Arc<Shared>) {
    // Failed attempts in a row, whatever their records: the referee is
    // likely down, and every record waits the same.
    let mut failures: u32 = 0;
    while let Some(report) = shared.next_report().await {
        let result = shared.referee.report_usage(report.key, &report.usage).await;
        match Verdict::of(&result) {
            Verdict::Delivered => {
                failures = 0;
                shared.settle(report.key, Settled::Delivered);
            }
            Verdict::Rejected => {
                failures = 0;
                if let Err(error) = &result {
                    tracing::error!(
                        key = %report.key,
                        round = %report.usage.round_id,
                        side = %report.usage.side,
                        model = %report.usage.model,
                        error = %error,
                        body = %body(&report.usage),
                        "the referee refused a usage record for good: it is dropped"
                    );
                }
                shared.settle(report.key, Settled::Rejected);
            }
            Verdict::Retry => {
                failures = failures.saturating_add(1);
                let delay = shared.options.backoff(failures);
                let (record_failures, closing) = shared.requeue(report.key);
                if let Err(error) = &result {
                    tracing::warn!(
                        key = %report.key,
                        round = %report.usage.round_id,
                        side = %report.usage.side,
                        model = %report.usage.model,
                        failures = record_failures,
                        retry_in_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                        error = %error,
                        body = %body(&report.usage),
                        "usage report failed, will retry with the same key"
                    );
                }
                shared.back_off(delay, closing).await;
            }
        }
    }
}

/// The JSON body of a record, as it is posted: what a replay sends.
fn body(usage: &LlmUsage) -> String {
    serde_json::to_string(usage).unwrap_or_else(|error| format!("<unserializable: {error}>"))
}

/// One line per model call, at INFO, or at WARN when its cost is not
/// backed by a price and counts: the agent's own ledger of what it spent.
fn log_recorded(key: IdempotencyKey, call: &PricedCall) {
    let usage = &call.usage;
    macro_rules! recorded {
        ($level:ident, $message:literal) => {
            tracing::$level!(
                key = %key,
                round = %usage.round_id,
                side = %usage.side,
                model = %usage.model,
                input_tokens = usage.input_tokens,
                output_tokens = usage.output_tokens,
                cache_creation_input_tokens = usage.cache_creation_input_tokens,
                cache_read_input_tokens = usage.cache_read_input_tokens,
                duration_ms = usage.duration_ms,
                cost_micro_usd = usage.cost_micro_usd,
                cost_basis = call.basis.as_str(),
                counted = call.counted,
                $message
            )
        };
    }
    match (call.basis, call.counted) {
        (CostBasis::Fallback, _) => recorded!(
            warn,
            "model call recorded at the fallback rates: the model has no price, set one in LLM_PRICES"
        ),
        (CostBasis::Table, false) => recorded!(
            warn,
            "model call recorded without token counts: zero tokens and zero cost"
        ),
        _ => recorded!(info, "model call recorded"),
    }
}

/// A record that will not be delivered by this process, with what a replay
/// needs.
fn log_undelivered(report: &PendingReport, reason: &str) {
    tracing::error!(
        key = %report.key,
        round = %report.usage.round_id,
        side = %report.usage.side,
        model = %report.usage.model,
        body = %body(&report.usage),
        reason,
        "usage record undelivered: replay it with its key"
    );
}

#[cfg(test)]
mod tests {
    use std::sync::Weak;
    use std::{future, slice};

    use async_trait::async_trait;
    use common::agent_api::{
        AttackResponse, CurrentRound, Cursor, ErrorCode, RedBriefing, TextAck, TextChunk,
        ToolRequest, ToolResponse,
    };
    use common::{Attack, Diagnosis, FaultKind, Service};
    use uuid::Uuid;

    use super::*;
    use crate::llm::fake::{FakeLlm, ScriptedTurn};
    use crate::llm::{Conversation, LlmErrorKind, NoLiveText, TokenUsage};
    use crate::referee_client::fake::{FakeReferee, Request, Rule};

    const MINUTE: Duration = Duration::from_secs(60);
    const HOUR: Duration = Duration::from_secs(3600);

    fn fault() -> Attack {
        Attack {
            kind: FaultKind::PacketLoss,
            target: Service::Notifier,
            intensity: Some(30),
            justification: "Scripted.".to_owned(),
            second: None,
        }
    }

    /// A referee with a round in progress, and that round.
    fn referee() -> (FakeReferee, RoundId) {
        let fake = FakeReferee::new();
        let round = fake.start_round_with_fault(fault());
        (fake, round)
    }

    fn start(client: impl Referee + 'static) -> UsageReporter {
        UsageReporter::start(client, PriceTable::built_in(), ReporterOptions::default()).unwrap()
    }

    /// A call of `claude-sonnet-5-5`; `n` makes its counts unique.
    fn call(n: u64) -> CallUsage {
        CallUsage {
            model: "claude-sonnet-5-5".to_owned(),
            tokens: Some(TokenUsage {
                input_tokens: 1000 + n,
                output_tokens: 200,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 0,
            }),
            duration: Duration::from_millis(1500),
        }
    }

    /// The usage reports the fake received, in order, with their keys.
    fn usage_requests(fake: &FakeReferee) -> Vec<(IdempotencyKey, LlmUsage)> {
        fake.requests()
            .into_iter()
            .filter_map(|recorded| match recorded.request {
                Request::Usage { key, usage } => Some((key, usage)),
                _ => None,
            })
            .collect()
    }

    fn assert_one_record_per_call(fake: &FakeReferee, receipts: &[Receipt]) {
        let stored = fake.usages();
        assert_eq!(stored.len(), receipts.len(), "{stored:#?}");
        for receipt in receipts {
            let copies = stored
                .iter()
                .filter(|usage| **usage == receipt.call.usage)
                .count();
            assert_eq!(copies, 1, "{receipt:#?}");
        }
        // Every attempt for a call carried its key and its body.
        for (key, usage) in usage_requests(fake) {
            let receipt = receipts.iter().find(|receipt| receipt.key == key);
            assert_eq!(
                receipt.map(|receipt| &receipt.call.usage),
                Some(&usage),
                "{key}"
            );
        }
    }

    /// A referee whose usage reports never get an answer.
    struct Silent;

    #[async_trait]
    impl Referee for Silent {
        async fn current_round(
            &self,
            _after: Option<&Cursor>,
            _wait: Duration,
        ) -> Result<CurrentRound, RefereeError> {
            Err(RefereeError::Config("not used".to_owned()))
        }

        async fn briefing(&self, _round: RoundId) -> Result<RedBriefing, RefereeError> {
            Err(RefereeError::Config("not used".to_owned()))
        }

        async fn submit_attack(
            &self,
            _round: RoundId,
            _key: IdempotencyKey,
            _attack: &Attack,
        ) -> Result<AttackResponse, RefereeError> {
            Err(RefereeError::Config("not used".to_owned()))
        }

        async fn call_tool(
            &self,
            _round: RoundId,
            _key: IdempotencyKey,
            _request: &ToolRequest,
        ) -> Result<ToolResponse, RefereeError> {
            Err(RefereeError::Config("not used".to_owned()))
        }

        async fn submit_diagnosis(
            &self,
            _round: RoundId,
            _key: IdempotencyKey,
            _diagnosis: &Diagnosis,
        ) -> Result<ToolResponse, RefereeError> {
            Err(RefereeError::Config("not used".to_owned()))
        }

        async fn send_text(
            &self,
            _round: RoundId,
            _chunk: &TextChunk,
        ) -> Result<TextAck, RefereeError> {
            Err(RefereeError::Config("not used".to_owned()))
        }

        async fn report_usage(
            &self,
            _key: IdempotencyKey,
            _usage: &LlmUsage,
        ) -> Result<(), RefereeError> {
            future::pending().await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn every_call_is_reported_once_in_order() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));

        let receipts: Vec<Receipt> = (0..3)
            .map(|n| reporter.record(round, Side::Blue, &call(n)))
            .collect();
        assert!(reporter.flush(MINUTE).await);

        let stored: Vec<LlmUsage> = receipts.iter().map(|r| r.call.usage.clone()).collect();
        assert_eq!(fake.usages(), stored);
        let sent: Vec<IdempotencyKey> = usage_requests(&fake).iter().map(|(key, _)| *key).collect();
        let keys: Vec<IdempotencyKey> = receipts.iter().map(|receipt| receipt.key).collect();
        assert_eq!(sent, keys);
        assert!(receipts.iter().all(|receipt| receipt.queued));
        assert_ne!(keys[0], keys[1]);
        assert_ne!(keys[1], keys[2]);

        let stats = reporter.stats();
        assert_eq!((stats.recorded, stats.delivered, stats.pending), (3, 3, 0));
        assert_eq!(stats.failed_attempts, 0);
        assert!(stats.is_balanced());
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_request_is_sent_again_and_stored_once() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));

        fake.lose_next_request();
        let receipt = reporter.record(round, Side::Blue, &call(0));
        assert!(reporter.flush(MINUTE).await);

        assert_eq!(fake.usages(), slice::from_ref(&receipt.call.usage));
        // The lost attempt never reached the referee; the retry carried the
        // key of the call.
        assert_eq!(
            usage_requests(&fake),
            [(receipt.key, receipt.call.usage.clone())]
        );
        let stats = reporter.stats();
        assert_eq!((stats.delivered, stats.failed_attempts), (1, 1));
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_response_is_sent_again_with_the_same_key_and_stored_once() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));

        fake.lose_next_response();
        let receipt = reporter.record(round, Side::Blue, &call(0));
        assert!(reporter.flush(MINUTE).await);

        // The referee stored the first attempt and answered the second from
        // its store: one record, two identical requests.
        assert_eq!(fake.usages(), slice::from_ref(&receipt.call.usage));
        let attempt = (receipt.key, receipt.call.usage.clone());
        assert_eq!(usage_requests(&fake), [attempt.clone(), attempt]);
        let stats = reporter.stats();
        assert_eq!((stats.delivered, stats.failed_attempts), (1, 1));
        // Same key with the same body: not a reused key.
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn every_failure_the_fake_can_script_still_gives_one_record_per_call() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));

        for lose_request in [true, false, true, true, false, false, true, false] {
            if lose_request {
                fake.lose_next_request();
            } else {
                fake.lose_next_response();
            }
        }
        let receipts: Vec<Receipt> = (0..5)
            .map(|n| reporter.record(round, Side::Blue, &call(n)))
            .collect();
        assert!(reporter.flush(HOUR).await);

        assert_one_record_per_call(&fake, &receipts);
        let stats = reporter.stats();
        assert_eq!((stats.recorded, stats.delivered, stats.pending), (5, 5, 0));
        assert_eq!(stats.failed_attempts, 8);
        assert!(stats.is_balanced());
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn calls_recorded_while_the_referee_is_down_are_delivered_once_it_is_back() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Red));

        for _ in 0..6 {
            fake.lose_next_request();
        }
        let first = reporter.record(round, Side::Red, &call(0));
        tokio::time::sleep(Duration::from_secs(5)).await;
        let second = reporter.record(round, Side::Red, &call(1));
        tokio::time::sleep(Duration::from_secs(5)).await;
        let third = reporter.record(round, Side::Red, &call(2));
        assert!(reporter.flush(HOUR).await);

        assert_one_record_per_call(&fake, &[first, second, third]);
        assert_eq!(reporter.stats().failed_attempts, 6);
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn failed_attempts_wait_longer_and_longer() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));

        for _ in 0..7 {
            fake.lose_next_request();
        }
        let started = Instant::now();
        reporter.record(round, Side::Blue, &call(0));
        assert!(reporter.flush(HOUR).await);

        // 1 + 2 + 4 + 8 + 16 + 30 + 30 seconds of waits before the eighth
        // attempt.
        assert_eq!(started.elapsed(), Duration::from_secs(91));
        assert_eq!(fake.usages().len(), 1);
    }

    #[test]
    fn backoff_doubles_up_to_its_cap_and_never_overflows() {
        let options = ReporterOptions::default();
        let waits: Vec<u64> = (1..=8)
            .map(|failures| options.backoff(failures).as_secs())
            .collect();

        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(options.backoff(0), Duration::from_secs(1));
        assert_eq!(options.backoff(u32::MAX), Duration::from_secs(30));
    }

    #[tokio::test(start_paused = true)]
    async fn a_record_the_referee_refuses_for_good_is_dropped_not_retried() {
        let (fake, round) = referee();
        let blue = start(fake.client(Side::Blue));
        let stranger = start(fake.client_with_unknown_key());

        let unknown_round = RoundId(Uuid::nil());
        let refused = [
            blue.record(unknown_round, Side::Blue, &call(0)),
            blue.record(round, Side::Red, &call(1)),
        ];
        let unauthorized = stranger.record(round, Side::Blue, &call(2));
        assert!(blue.flush(MINUTE).await);
        assert!(stranger.flush(MINUTE).await);

        assert!(fake.usages().is_empty());
        // One attempt each: retrying cannot help.
        assert_eq!(usage_requests(&fake).len(), 3);
        let stats = blue.stats();
        assert_eq!((stats.recorded, stats.rejected, stats.pending), (2, 2, 0));
        assert_eq!(stats.failed_attempts, 0);
        assert!(stats.is_balanced());
        assert_eq!(stranger.stats().rejected, 1);
        let rules: Vec<Rule> = fake
            .violations()
            .iter()
            .map(|violation| violation.rule)
            .collect();
        assert_eq!(rules.len(), 3);
        for rule in [Rule::UnknownRound, Rule::WrongSide, Rule::UnknownKey] {
            assert!(rules.contains(&rule), "{rules:?}");
        }
        assert!(refused
            .iter()
            .chain([&unauthorized])
            .all(|receipt| receipt.queued));
    }

    #[test]
    fn only_a_failure_another_attempt_can_clear_is_retried() {
        let json_error = || serde_json::from_str::<u8>("x").unwrap_err();
        let api = |status| RefereeError::Api {
            status,
            code: None,
            message: String::new(),
            attempts: 3,
        };

        let retried = [
            RefereeError::Transport {
                source: "connection refused".into(),
                attempts: 3,
            },
            api(408),
            api(429),
            api(500),
            api(502),
            api(503),
        ];
        for error in retried {
            assert_eq!(Verdict::of(&Err(error)), Verdict::Retry);
        }

        let rejected = [
            RefereeError::from_code(ErrorCode::InvalidRequest, "bad body"),
            RefereeError::from_code(ErrorCode::Unauthorized, "unknown key"),
            RefereeError::from_code(ErrorCode::WrongSide, "Red's record"),
            RefereeError::from_code(ErrorCode::RoundNotFound, "no such round"),
            RefereeError::from_code(ErrorCode::IdempotencyKeyReused, "other body"),
            RefereeError::from_code(ErrorCode::RoundFinished, "over"),
            api(400),
            api(404),
            RefereeError::Config("bad URL".to_owned()),
            RefereeError::Encode(json_error()),
        ];
        for error in rejected {
            assert_eq!(Verdict::of(&Err(error)), Verdict::Rejected);
        }

        assert_eq!(Verdict::of(&Ok(())), Verdict::Delivered);
        let unreadable_success = RefereeError::Decode {
            status: 204,
            source: json_error(),
            attempts: 1,
        };
        assert_eq!(Verdict::of(&Err(unreadable_success)), Verdict::Delivered);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_turn_that_made_a_request_is_a_call_and_is_reported() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));
        let model = FakeLlm::new("claude-opus-5-5");
        let tokens = TokenUsage {
            input_tokens: 2_000,
            output_tokens: 50,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 0,
        };
        model.script([
            ScriptedTurn::error(LlmErrorKind::Unavailable, "overloaded").tokens(tokens),
            ScriptedTurn::answer("The notifier drops packets."),
        ]);

        let mut conversation = Conversation::new("You are on call.", [], "Errors are rising.");
        let failed = conversation.turn(&model, &mut NoLiveText).await;
        let failed_receipt = reporter.record_turn(round, Side::Blue, &failed);
        let answered = conversation.turn(&model, &mut NoLiveText).await;
        let answered_receipt = reporter.record_turn(round, Side::Blue, &answered);
        // Asked again after its answer, the conversation refuses before
        // calling the model: no call, nothing to record.
        let refused = conversation.turn(&model, &mut NoLiveText).await;
        let refused_receipt = reporter.record_turn(round, Side::Blue, &refused);
        assert!(reporter.flush(MINUTE).await);

        assert!(failed.is_err() && answered.is_ok() && refused.is_err());
        assert_eq!(refused_receipt, None);
        let receipts = [failed_receipt.unwrap(), answered_receipt.unwrap()];
        assert_one_record_per_call(&fake, &receipts);
        // 2,000 × $4 + 50 × $20 per million tokens.
        assert_eq!(receipts[0].call.usage.cost_micro_usd, 9_000);
        assert_eq!(reporter.stats().recorded, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn unpriced_local_and_uncounted_calls_are_recorded_and_flagged() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));

        let unknown = reporter.record(
            round,
            Side::Blue,
            &CallUsage {
                model: "claude-opus-6".to_owned(),
                ..call(0)
            },
        );
        let local = reporter.record(
            round,
            Side::Blue,
            &CallUsage {
                model: "llama3.3".to_owned(),
                tokens: None,
                ..call(1)
            },
        );
        let uncounted = reporter.record(
            round,
            Side::Blue,
            &CallUsage {
                tokens: None,
                ..call(2)
            },
        );
        assert!(reporter.flush(MINUTE).await);

        assert_one_record_per_call(&fake, &[unknown.clone(), local.clone(), uncounted.clone()]);
        assert_eq!(unknown.call.basis, CostBasis::Fallback);
        assert!(unknown.call.usage.cost_micro_usd > 0);
        assert_eq!(
            (local.call.basis, local.call.usage.cost_micro_usd),
            (CostBasis::Local, 0)
        );
        assert_eq!(uncounted.call.usage.total_tokens(), 0);
        let stats = reporter.stats();
        assert_eq!(
            (stats.fallback_priced, stats.local, stats.uncounted),
            (1, 1, 2)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn recording_never_waits_for_the_referee() {
        let (_fake, round) = referee();
        let reporter = start(Silent);

        let started = Instant::now();
        let receipts: Vec<Receipt> = (0..100)
            .map(|n| reporter.record(round, Side::Blue, &call(n)))
            .collect();

        assert_eq!(started.elapsed(), Duration::ZERO);
        assert!(receipts.iter().all(|receipt| receipt.queued));
        assert_eq!(reporter.stats().pending, 100);
        assert!(!reporter.flush(Duration::from_secs(10)).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_queue_drops_the_new_record_and_counts_it() {
        let (_fake, round) = referee();
        let reporter = UsageReporter::start(
            Silent,
            PriceTable::built_in(),
            ReporterOptions {
                capacity: 2,
                ..ReporterOptions::default()
            },
        )
        .unwrap();

        let kept = [
            reporter.record(round, Side::Blue, &call(0)),
            reporter.record(round, Side::Blue, &call(1)),
        ];
        let dropped = reporter.record(round, Side::Blue, &call(2));

        assert!(kept.iter().all(|receipt| receipt.queued));
        assert!(!dropped.queued);
        let stats = reporter.stats();
        assert_eq!((stats.recorded, stats.pending, stats.dropped), (3, 2, 1));
        assert!(stats.is_balanced());
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_delivers_what_is_pending_even_through_failures() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));

        for _ in 0..3 {
            fake.lose_next_request();
        }
        fake.lose_next_response();
        let receipts: Vec<Receipt> = (0..4)
            .map(|n| reporter.record(round, Side::Blue, &call(n)))
            .collect();
        let summary = reporter.shutdown(MINUTE).await;

        assert_eq!(summary.undelivered, []);
        assert_eq!((summary.stats.delivered, summary.stats.pending), (4, 0));
        assert_one_record_per_call(&fake, &receipts);
        fake.assert_no_violations();
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_cuts_a_wait_short_to_flush_at_once() {
        let (fake, round) = referee();
        let reporter = UsageReporter::start(
            fake.client(Side::Blue),
            PriceTable::built_in(),
            ReporterOptions {
                initial_backoff: HOUR,
                max_backoff: HOUR,
                ..ReporterOptions::default()
            },
        )
        .unwrap();

        fake.lose_next_request();
        let receipt = reporter.record(round, Side::Blue, &call(0));
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(reporter.stats().failed_attempts, 1);

        let started = Instant::now();
        let summary = reporter.shutdown(MINUTE).await;

        assert_eq!(started.elapsed(), Duration::ZERO);
        assert_eq!(summary.undelivered, []);
        assert_eq!(fake.usages(), [receipt.call.usage]);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_returns_what_it_could_not_deliver_by_its_deadline() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));

        for _ in 0..1_000 {
            fake.lose_next_request();
        }
        let receipts: Vec<Receipt> = (0..2)
            .map(|n| reporter.record(round, Side::Blue, &call(n)))
            .collect();
        let started = Instant::now();
        let summary = reporter.shutdown(Duration::from_secs(20)).await;

        assert_eq!(started.elapsed(), Duration::from_secs(20));
        let expected: Vec<PendingReport> = receipts
            .iter()
            .map(|receipt| PendingReport {
                key: receipt.key,
                usage: receipt.call.usage.clone(),
            })
            .collect();
        let mut undelivered = summary.undelivered.clone();
        undelivered.sort_by_key(|report| report.usage.input_tokens);
        assert_eq!(undelivered, expected);
        assert_eq!((summary.stats.pending, summary.stats.delivered), (2, 0));
        assert!(summary.stats.is_balanced());
        assert!(fake.usages().is_empty());

        // Asked again, it says the same.
        let again = reporter.shutdown(Duration::ZERO).await;
        assert_eq!(again.undelivered, summary.undelivered);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_does_not_wait_past_its_deadline_for_an_attempt_without_answer() {
        let (_fake, round) = referee();
        let reporter = start(Silent);

        let receipt = reporter.record(round, Side::Blue, &call(0));
        let started = Instant::now();
        let summary = reporter.shutdown(Duration::from_secs(5)).await;

        assert_eq!(started.elapsed(), Duration::from_secs(5));
        assert_eq!(
            summary.undelivered,
            [PendingReport {
                key: receipt.key,
                usage: receipt.call.usage,
            }]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_shutdown_waits_for_the_first_and_says_the_same() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));
        let clone = reporter.clone();

        for _ in 0..3 {
            fake.lose_next_request();
        }
        let receipt = reporter.record(round, Side::Blue, &call(0));
        let (first, second) =
            tokio::join!(reporter.shutdown(MINUTE), clone.shutdown(Duration::ZERO));

        assert_eq!(first.undelivered, []);
        assert_eq!(second, first);
        assert_eq!(fake.usages(), [receipt.call.usage]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_record_after_the_shutdown_is_dropped_and_counted() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));
        let summary = reporter.shutdown(MINUTE).await;
        assert_eq!(summary, ShutdownSummary::default());

        let late = reporter.record(round, Side::Blue, &call(0));

        assert!(!late.queued);
        let stats = reporter.stats();
        assert_eq!((stats.recorded, stats.dropped, stats.pending), (1, 1, 0));
        assert!(stats.is_balanced());
        assert!(fake.usages().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_every_clone_delivers_what_is_queued_then_stops_the_task() {
        let (fake, round) = referee();
        let reporter = start(fake.client(Side::Blue));
        let clone = reporter.clone();
        let shared: Weak<Shared> = Arc::downgrade(&reporter.handle.shared);

        fake.lose_next_request();
        let receipt = clone.record(round, Side::Blue, &call(0));
        drop(reporter);
        drop(clone);
        tokio::time::sleep(MINUTE).await;

        assert_eq!(fake.usages(), [receipt.call.usage]);
        assert!(shared.upgrade().is_none(), "the task is still running");
    }

    #[tokio::test]
    async fn starting_needs_a_runtime_only_outside_one() {
        let (fake, _round) = referee();
        assert!(UsageReporter::start(
            fake.client(Side::Blue),
            PriceTable::built_in(),
            ReporterOptions::default()
        )
        .is_ok());

        let outside = std::thread::spawn(move || {
            UsageReporter::start(
                fake.client(Side::Blue),
                PriceTable::built_in(),
                ReporterOptions::default(),
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
        })
        .join()
        .unwrap();
        assert_eq!(
            outside,
            Err("the usage reporter must be started inside a Tokio runtime".to_owned())
        );
    }

    #[test]
    fn stats_balance_when_every_record_is_accounted_for() {
        let balanced = UsageStats {
            recorded: 10,
            delivered: 6,
            pending: 2,
            rejected: 1,
            dropped: 1,
            ..UsageStats::default()
        };
        assert!(balanced.is_balanced());
        assert!(!UsageStats {
            delivered: 7,
            ..balanced
        }
        .is_balanced());
    }
}
