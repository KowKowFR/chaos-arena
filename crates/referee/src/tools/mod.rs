//! Blue's tools: the six observation tools and the four actions, executed by
//! the referee on Blue's behalf (roadmap M3-07 and M3-08).
//!
//! [`execute`] takes the arguments of one call, already read with
//! [`ToolArgs::parse`], and a [`ToolContext`] holding the cluster and
//! Prometheus clients, and returns a [`ToolOutcome`]. [`check`] applies the
//! rules alone. Nothing here serves HTTP, counts budgets or applies the
//! allow-list: that is the tools endpoint (M3-09,
//! [`Engine::tool`](crate::engine::Engine::tool)), which records the
//! outcome as a [`ToolCall`](common::ToolCall) verdict
//! ([`ToolOutcome::verdict`]) and a [`ToolResult`] ([`ToolOutcome::result`]),
//! with the arguments as [`storable_args`] writes them.
//!
//! ```
//! use common::agent_api::{EventsArgs, LogsArgs, ToolArgs};
//! use common::{RefusalReason, Service, Side, ToolVerdict};
//! use referee::cluster::FakeCluster;
//! use referee::tools::prometheus::FakePrometheus;
//! use referee::tools::{execute, ToolContext, ToolOutcome};
//!
//! # tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
//! let cluster = FakeCluster::healthy();
//! let prometheus = FakePrometheus::new();
//! let context = ToolContext {
//!     cluster: &cluster,
//!     prometheus: &prometheus,
//!     round: "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01".parse().unwrap(),
//!     side: Side::Blue,
//!     now: "2026-01-01T01:00:00Z".parse().unwrap(),
//! };
//! let call_id = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02".parse().unwrap();
//!
//! let events = ToolArgs::Events(EventsArgs { service: None });
//! let answered = execute(&context, &events).await;
//! assert_eq!(answered.verdict(), ToolVerdict::Allowed);
//! assert_eq!(answered.result(call_id).unwrap().output, "no event in arena");
//!
//! let zero_lines = ToolArgs::Logs(LogsArgs {
//!     service: Service::Tasks,
//!     pod: None,
//!     lines: Some(0),
//!     previous: false,
//! });
//! let refused = execute(&context, &zero_lines).await;
//! assert_eq!(
//!     refused.verdict(),
//!     ToolVerdict::Refused {
//!         reason: RefusalReason::OutOfBounds,
//!         message: "lines must be at least 1 (the referee reads at most 500)".to_owned(),
//!     }
//! );
//! assert_eq!(refused.result(call_id), None);
//! assert!(matches!(refused, ToolOutcome::Refused(_)));
//! # });
//! ```
//!
//! # Refused, failed or answered
//!
//! The endpoint counts the three cases differently against the budgets
//! (allowed actions count against the four actions, refused ones do not), so
//! the line between them is a rule:
//!
//! - **Refused** ([`ToolOutcome::Refused`], verdict `refused`, no result):
//!   the referee rejects what was asked, before anything is changed.
//!   - `out_of_bounds`: `scale` outside 1 to 5 replicas, `set_memory_limit`
//!     outside 1 to 1,024 MiB, `logs` with `lines: 0`, a PromQL expression
//!     longer than 2,000 characters or naming something outside the target
//!     application (Chaos Mesh, the referee, `arena-system`).
//!   - `invalid_arguments`: a name that designates nothing Blue may look at:
//!     a pod name Kubernetes would not accept, a pod that is not in the
//!     namespace (`describe`) or not a pod of the service (`logs`), a
//!     deployment other than the three services, an empty PromQL expression
//!     or one holding control characters.
//!   - `tool_not_allowed`: `declare`, which is graded by the referee and
//!     never executed here.
//!
//!   A refusal is decided from the arguments, plus, for a pod, from whether
//!   it exists: that is read before anything else, and a pod that is hidden
//!   (module `secrecy`) is refused in exactly the words of one that does not
//!   exist.
//! - **Failed** ([`ToolOutcome::Ran`] with [`ToolOutput::is_error`], verdict
//!   `allowed`): the call passed the rules, was sent to Kubernetes or
//!   Prometheus, and they failed or answered with an error: unreachable,
//!   forbidden, timeout, a memory limit below the memory request, no previous
//!   revision to roll back to, a paused deployment, a missing deployment, and
//!   an invalid PromQL expression (the referee does not parse PromQL:
//!   Prometheus does, and its message is what the model needs to fix the
//!   query). The text is `<tool> failed: <cause>`. An action that failed
//!   this way was allowed, and counts as one.
//! - **Answered** (verdict `allowed`, `is_error: false`): everything else,
//!   including an empty answer: no pod, no event, no series, no previous run.
//!
//! # The outputs
//!
//! An output is written for a model with 2,000 characters to read it in and
//! for spectators who see its first lines, so every output:
//!
//! - holds at most [`MAX_OUTPUT_CHARS`] characters **by construction**: each
//!   tool gives up its least useful items first (healthy pods, routine
//!   events, old log lines, old revisions, the last series) and says so on a
//!   line that starts with `…` and counts what is missing; a line is cut on a
//!   character boundary and ends with `…`. If what cannot be given up still
//!   does not fit, the output ends with `… output cut at 2000 characters`;
//! - starts with what an on-call engineer looks at first: the state of the
//!   services before the pods, levels and frequent messages before the log
//!   lines, warnings kept longest, newest events and revisions first;
//! - is deterministic: rows in a fixed order, ages (`45s`, `3m20s`, `42m`,
//!   `5h7m`, `30h`, `12d`, like `kubectl`) computed from [`ToolContext::now`];
//! - is data: everything quoted from the cluster or Prometheus is escaped
//!   (line breaks, control characters, NUL, bidirectional overrides,
//!   zero-width and tag characters become `\n`, `\u{1b}`, `\u{202e}`, ...),
//!   so that one item is one line and nothing in it can look like a line of
//!   the referee or hide text. Log lines are indented by two spaces. No
//!   output contains NUL, which the database refuses.
//!
//! Examples, from the tests:
//!
//! `pods` (one table of services, one of pods; `SERVICE -` is a pod of no
//! service, like the load generator):
//!
//! ```text
//! SERVICE   DESIRED  PODS  READY
//! gateway   2        2     2
//! tasks     2        2     1
//! notifier  0        0     0
//! POD        SERVICE  READY  STATUS            RESTARTS  LAST_EXIT       EXITED  AGE
//! gateway-1  gateway  1/1    Running           0         -               -       3h
//! gateway-2  gateway  1/1    Running           0         -               -       3h
//! tasks-1    tasks    0/1    CrashLoopBackOff  4         OOMKilled(137)  40s     3h
//! tasks-2    tasks    1/1    Running           0         -               -       3h
//! k6-7d9f8   -        1/1    Running           0         -               -       3h
//! ```
//!
//! `logs` (the pod, which run, how many lines; then the levels and the most
//! frequent messages, most severe first; then the newest lines, oldest
//! first, JSON lines rewritten compactly: time, level, message, `status`,
//! `error`, `duration_ms`, `route`, `method`, other fields by name,
//! `request_id`). Without `pod`, the pod in the worst state is read (not
//! ready, then most restarts), or for `previous` the one that restarted
//! most; without `lines`, the last [`DEFAULT_LOG_LINES`], at most
//! [`MAX_LOG_LINES`]:
//!
//! ```text
//! tasks-1 (tasks), current run: 4 lines, read at 01:00:00Z; other pods: tasks-2
//! levels: 1 ERROR, 2 WARN, 1 INFO
//! messages: 1x ERROR "database error"; 1x WARN "notifier call failed"; 1x WARN "request completed"; 1x INFO "request completed"
//!   00:59:58.120 INFO request completed status=201 duration_ms=12.5 route=/api/tasks method=POST request_id=r-1
//!   00:59:59.000 WARN notifier call failed error="the notifier did not answer within 1 ms" route=/api/tasks method=POST timeout_ms=1 request_id=r-2
//!   00:59:59.000 WARN request completed status=504 duration_ms=1.25 route=/api/tasks method=POST request_id=r-2
//!   00:59:59.500 ERROR database error error="connection refused" route=/api/tasks method=GET request_id=r-3
//! ```
//!
//! `events` (newest first; with `service`, the events about its deployment,
//! its ReplicaSets and its pods, past ones included):
//!
//! ```text
//! events in arena, newest first: 4 (2 Warning)
//! AGE  TYPE     REASON             OBJECT            COUNT  MESSAGE
//! 10s  Warning  BackOff            pod/tasks-1       7      Back-off restarting failed container tasks in pod tasks-1
//! 30s  Warning  Unhealthy          pod/gateway-1     3      Readiness probe failed: HTTP probe failed with statuscode: 503
//! 2m   Normal   Killing            pod/tasks-1       1      Container tasks failed liveness probe, will be restarted
//! 60m  Normal   ScalingReplicaSet  deployment/tasks  1      Scaled up replica set tasks-5d4f7 to 2
//! ```
//!
//! `describe` of a deployment (replicas, conditions, the pod template, its
//! events; a variable named like a secret is `<redacted>` and a password in
//! a URL `***`, a reference such as `$(POSTGRES_PASSWORD)` is kept):
//!
//! ```text
//! deployment tasks: desired 2, updated 2, ready 2, available 2, revision 1
//! container tasks: image ghcr.io/kowkowfr/chaos-arena-tasks:3f9c1e2
//!   cpu: request 50m, limit 200m
//!   memory: request 48Mi, limit 96Mi
//!   env LISTEN_ADDR=0.0.0.0:8080
//!   env POSTGRES_PASSWORD from secret postgres-credentials/POSTGRES_PASSWORD
//!   env DATABASE_URL=postgres://tasks:$(POSTGRES_PASSWORD)@postgres:5432/tasks
//!   env NOTIFIER_TIMEOUT_MS=2000
//! events about deployment/tasks, newest first: 1
//!   60m Normal ScalingReplicaSet x1: Scaled up replica set tasks-rs1 to 2
//! ```
//!
//! `describe` of a pod (state, readiness and restarts of each container,
//! how it last ended, its events):
//!
//! ```text
//! pod tasks-1: CrashLoopBackOff, phase Running, ready 0/1, 4 restarts, started 3h ago, node arena-1
//! container tasks: waiting (CrashLoopBackOff: back-off 40s restarting failed container=tasks pod=tasks-1_arena), not ready, 4 restarts, image ghcr.io/kowkowfr/tasks:1.0.0
//!   last exit: OOMKilled, exit code 137, 40s ago
//! events about pod/tasks-1, newest first: 1
//!   10s Warning BackOff x7: Back-off restarting failed container tasks in pod tasks-1_arena
//! ```
//!
//! `rollout_history` (newest first, each revision with what changed from
//! the one before: images, variables, requests and limits, a restart):
//!
//! ```text
//! deployment tasks: 3 revisions kept, current revision 3
//! revision 3 (current), 2 pods, created 59m ago: env NOTIFIER_TIMEOUT_MS=1 (was 2000)
//! revision 2, 0 pods, created 60m ago: memory limit 512Mi (was 256Mi)
//! revision 1, 0 pods, created 60m ago: oldest revision kept, image ghcr.io/kowkowfr/tasks:1.0.0
//! ```
//!
//! `promql` (the result type and the number of series, then one series per
//! line sorted by labels, unless the query sorts with `sort`, `sort_desc`,
//! `sort_by_label` or `sort_by_label_desc`; values with four significant
//! digits; a range vector shows its 12 newest samples; then Prometheus'
//! warnings and infos):
//!
//! ```text
//! vector: 3 series
//! {service="gateway"} 0.04123
//! {service="notifier"} 0
//! {service="tasks"} 0.4568
//! ```
//!
//! The actions answer in one line: `deployment tasks scaled to 3 replicas`,
//! `deployment gateway restarted: its pods are being replaced by a new
//! revision`, `deployment notifier rolled back from revision 2 to the pod
//! template of revision 1, which comes back as a new revision`, `memory
//! limit of deployment tasks set to 512Mi: its pods are being replaced by a
//! new revision`.
//!
//! # Contract for the runbook baseline (M4-11)
//!
//! The rule-based Blue reads its four signals from two outputs whose format
//! is pinned by tests (`runbook_signals_can_be_read`):
//!
//! - **`pods` without argument.** Its first line is `SERVICE DESIRED PODS
//!   READY` (columns separated by spaces), followed by one line per service
//!   in the order gateway, tasks, notifier; then a line starting with `POD`
//!   and naming the columns `POD SERVICE READY STATUS RESTARTS LAST_EXIT
//!   EXITED AGE`, followed by one line per pod, or the single line `no pod`.
//!   A cell never contains a space (an empty cell is `-`), so splitting a
//!   line on whitespace gives its cells in the order of its header. A line
//!   that starts with `…` says what was left out and is not a row.
//!   - *a pod in `CrashLoopBackOff`*: a pod row whose `STATUS` is
//!     `CrashLoopBackOff`; its `SERVICE` is the service;
//!   - *a container last terminated `OOMKilled`*: a pod row whose
//!     `LAST_EXIT` is `OOMKilled(<exit code>)`; `EXITED` says how long ago;
//!   - *a deployment with zero replicas*: a service row whose `DESIRED` is
//!     `0`.
//! - **`promql` with an expression of one series per service**, such as
//!   `sum by (service) (rate(http_server_requests_total{status=~"5.."}[1m]))`.
//!   The first line is `vector: <n> series` (followed by a remark in
//!   parentheses when there is one); each following line until the first
//!   line starting with `…`, `warning:` or `info:` is one series:
//!   `[<metric>]{<label>="<value>", ...} <value>`, labels sorted by name,
//!   label values quoted and escaped, the value last and alone: a number,
//!   `NaN`, `+Inf` or `-Inf`. *The service with the most errors* is the
//!   series with the largest value, named by its `service="..."` label.
//!
//! # Secrecy
//!
//! Nothing an output shows may tell which fault Red injected: see the
//! module `secrecy` for what is hidden and why. Its tests script each of
//! the eight faults with and without what it leaves behind and require every
//! observation tool to answer the same.
//!
//! # Logs
//!
//! Every refusal is logged at `warn` (`tool call refused`) with the fields
//! `round`, `side`, `tool`, `reason`, `detail` (the refusal message) and
//! `args`, a summary of the arguments that never holds a whole free-text
//! argument; a failed call at `warn` (`tool call failed`, with `error`), any
//! other at `debug`.

mod actions;
mod describe;
mod events;
mod history;
#[cfg(test)]
mod leaks;
mod logs;
mod pods;
pub mod prometheus;
mod promql;
mod secrecy;
#[cfg(test)]
mod testing;
mod text;

use std::borrow::Cow;
use std::fmt;
use std::ops::RangeInclusive;

use common::agent_api::ToolArgs;
use common::{
    RefusalReason, RoundId, Service, Side, Timestamp, ToolCallId, ToolName, ToolResult, ToolVerdict,
};
use serde_json::{Map, Value};

use self::prometheus::{Prometheus, PrometheusError};
use crate::cluster::{Cluster, ClusterError, Deployment, Description, ObjectRef, Pod};

/// Longest output handed to an agent, in characters.
pub const MAX_OUTPUT_CHARS: usize = 2_000;

/// Longest refusal message, in characters.
pub const MAX_MESSAGE_CHARS: usize = 300;

/// The numbers of replicas `scale` accepts.
pub const REPLICAS: RangeInclusive<u32> = 1..=5;

/// The memory limits `set_memory_limit` accepts, in MiB: up to 1 GiB.
pub const MEMORY_LIMIT_MIB: RangeInclusive<u32> = 1..=1_024;

/// Log lines `logs` reads when `lines` is left out.
pub const DEFAULT_LOG_LINES: u32 = 100;

/// Most log lines `logs` reads; a larger `lines` reads this many.
pub const MAX_LOG_LINES: u32 = 500;

/// Longest PromQL expression `promql` accepts, in characters.
pub const MAX_QUERY_CHARS: usize = 2_000;

/// What a tool call is executed with: the clients of the systems the tools
/// read and change, who is calling, and the time of the call.
///
/// Built by the caller for each call. `now` is the referee's clock: ages in
/// the outputs (`AGE 3m`) are computed from it, so a test that fixes it gets
/// the same output every time.
#[derive(Clone, Copy)]
pub struct ToolContext<'a> {
    /// The cluster, bound to the namespace of the game.
    pub cluster: &'a dyn Cluster,
    /// Prometheus.
    pub prometheus: &'a dyn Prometheus,
    /// The round the call belongs to, for the logs.
    pub round: RoundId,
    /// The side making the call, for the logs.
    pub side: Side,
    /// The time of the call.
    pub now: Timestamp,
}

impl fmt::Debug for ToolContext<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolContext")
            .field("namespace", &self.cluster.namespace())
            .field("round", &self.round)
            .field("side", &self.side)
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}

/// What became of a tool call: executed, or refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOutcome {
    /// The call passed the referee's rules and was executed. Its output may
    /// say that the system behind it failed ([`ToolOutput::is_error`]).
    Ran(ToolOutput),
    /// The call broke a rule of the referee and nothing was executed.
    Refused(Refusal),
}

impl ToolOutcome {
    /// The verdict to record for the call.
    #[must_use]
    pub fn verdict(&self) -> ToolVerdict {
        match self {
            Self::Ran(_) => ToolVerdict::Allowed,
            Self::Refused(refusal) => ToolVerdict::Refused {
                reason: refusal.reason,
                message: refusal.message.clone(),
            },
        }
    }

    /// The result to record and send for the call `call_id`; `None` for a
    /// refused call, which has none.
    #[must_use]
    pub fn result(&self, call_id: ToolCallId) -> Option<ToolResult> {
        match self {
            Self::Ran(output) => Some(output.result(call_id)),
            Self::Refused(_) => None,
        }
    }
}

/// The output of an executed call.
///
/// Its text has at most [`MAX_OUTPUT_CHARS`] characters and no invisible
/// character other than line breaks: no NUL, no escape sequence, no
/// bidirectional override. It can be stored and shown as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    text: String,
    is_error: bool,
}

impl ToolOutput {
    fn new(text: &str, is_error: bool) -> Self {
        // Every tool already escapes what it quotes and fits its output; this
        // keeps both promises whatever a tool returns.
        let escaped: String = text
            .split('\n')
            .map(text::escape)
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            text: text::cut(&escaped, MAX_OUTPUT_CHARS),
            is_error,
        }
    }

    /// The text handed to the agent.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether Kubernetes or Prometheus failed: the text then says how.
    #[must_use]
    pub const fn is_error(&self) -> bool {
        self.is_error
    }

    /// The [`ToolResult`] of the call `call_id`.
    #[must_use]
    pub fn result(&self, call_id: ToolCallId) -> ToolResult {
        ToolResult {
            call_id,
            output: self.text.clone(),
            is_error: self.is_error,
            diagnosis: None,
        }
    }

    /// The output of a call of `tool` that was allowed and failed:
    /// `<tool> failed: <cause>`, the cause escaped onto one line. What
    /// [`execute`] returns when Kubernetes or Prometheus fail, and what the
    /// tools endpoint returns when a call does not finish in time.
    #[must_use]
    pub fn failure(tool: &ToolName, cause: &str) -> Self {
        Self::new(&format!("{tool} failed: {}", text::escape(cause)), true)
    }
}

/// Why the referee refused a call, in words the model can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    reason: RefusalReason,
    message: String,
}

impl Refusal {
    /// A refusal for `reason`. The message is escaped and cut to
    /// [`MAX_MESSAGE_CHARS`]: it can quote what the model sent.
    #[must_use]
    pub fn new(reason: RefusalReason, message: &str) -> Self {
        Self {
            reason,
            message: text::clip(message, MAX_MESSAGE_CHARS),
        }
    }

    /// The guardrail that refused the call.
    #[must_use]
    pub const fn reason(&self) -> RefusalReason {
        self.reason
    }

    /// The explanation, e.g. `replicas must be between 1 and 5, got 40`.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Why a tool stopped before writing its output.
#[derive(Debug)]
enum Failure {
    /// An argument names nothing Blue may look at: the call is refused.
    Refused(Refusal),
    /// Kubernetes or Prometheus failed or answered with an error.
    Error(String),
}

impl From<ClusterError> for Failure {
    fn from(error: ClusterError) -> Self {
        Self::Error(error.to_string())
    }
}

impl From<PrometheusError> for Failure {
    fn from(error: PrometheusError) -> Self {
        Self::Error(error.to_string())
    }
}

/// What a tool returns: its output, or why there is none.
type Run = Result<String, Failure>;

/// Refuses a pod name that cannot be the name of a Kubernetes object, with
/// the check the cluster client applies before a name reaches a URL or a
/// selector.
fn check_pod_name(name: &str) -> Result<(), Refusal> {
    crate::cluster::validate_name("Pod", name).map_err(|_| {
        Refusal::new(
            RefusalReason::InvalidArguments,
            &format!(
                "{} is not a valid pod name: `pods` lists the pods",
                text::quoted(name, 80)
            ),
        )
    })
}

/// The refusal of a pod name that names no pod Blue can see, whether it
/// does not exist or is hidden: both read the same.
fn unknown_pod(name: &str, namespace: &str) -> Refusal {
    Refusal::new(
        RefusalReason::InvalidArguments,
        &format!(
            "no pod {} in {namespace}: `pods` lists the pods",
            text::quoted(name, 80)
        ),
    )
}

/// The pods Blue may see among `pods`.
fn visible(pods: Vec<Pod>) -> Vec<Pod> {
    pods.into_iter()
        .filter(|pod| !secrecy::hides_pod(&pod.name))
        .collect()
}

/// The deployment of `service`.
async fn read_deployment(cluster: &dyn Cluster, service: Service) -> Result<Deployment, Failure> {
    match cluster.describe(&ObjectRef::Deployment(service)).await? {
        Description::Deployment { deployment, .. } => Ok(deployment),
        Description::Pod { .. } => Err(Failure::Error(format!(
            "asked for deployment `{service}`, the cluster described a pod"
        ))),
    }
}

/// Checks the arguments of a call against the rules of the referee, without
/// reading or changing anything: the bounds of `scale`, `set_memory_limit`
/// and `logs`, the names of pods and deployments, the PromQL expression.
///
/// [`execute`] runs it first. A caller that applies the guardrails of the
/// agent API in their documented order (bounds before the limit of
/// actions) calls it on its own before checking that limit. `declare` has
/// no bound here and passes. A refusal is logged.
///
/// # Errors
///
/// The [`Refusal`] of the first rule the arguments break.
pub fn check(context: &ToolContext<'_>, args: &ToolArgs) -> Result<(), Refusal> {
    let checked = match args {
        ToolArgs::Promql(args) => promql::check(args),
        ToolArgs::Logs(args) => logs::check(args),
        ToolArgs::Describe(args) => describe::check(args),
        ToolArgs::Scale(args) => actions::check_scale(args),
        ToolArgs::SetMemoryLimit(args) => actions::check_memory_limit(args),
        ToolArgs::Pods(_)
        | ToolArgs::Events(_)
        | ToolArgs::RolloutHistory(_)
        | ToolArgs::Restart(_)
        | ToolArgs::Rollback(_)
        | ToolArgs::Declare(_) => Ok(()),
    };
    if let Err(refusal) = &checked {
        log_refusal(context, args, refusal);
    }
    checked
}

/// Executes one tool call of Blue: one of the six observation tools or one
/// of the four action tools.
///
/// The call is first [`check`]ed. A call that passes runs against the
/// cluster or Prometheus of `context` and gives [`ToolOutcome::Ran`], with
/// `is_error` set when they failed. A call that breaks a rule, or whose pod
/// does not exist, gives [`ToolOutcome::Refused`] and changes nothing.
/// `declare` is refused with `tool_not_allowed`: diagnoses are graded by the
/// referee, not executed here; the tools endpoint sends a `declare` to
/// [`Engine::declare`](crate::engine::Engine::declare) instead, the operation
/// behind the diagnosis endpoint. See the [module documentation](self) for
/// the rule and the outputs.
///
/// Never panics and never returns an error: every failure is an outcome.
/// Refusals and failures are logged with the round, the side, the tool and
/// a short summary of the arguments.
pub async fn execute(context: &ToolContext<'_>, args: &ToolArgs) -> ToolOutcome {
    if let Err(refusal) = check(context, args) {
        return ToolOutcome::Refused(refusal);
    }
    let run = match args {
        ToolArgs::Promql(args) => promql::run(context, args).await,
        ToolArgs::Pods(args) => pods::run(context, args).await,
        ToolArgs::Logs(args) => logs::run(context, args).await,
        ToolArgs::Events(args) => events::run(context, args).await,
        ToolArgs::Describe(args) => describe::run(context, args).await,
        ToolArgs::RolloutHistory(args) => history::run(context, args).await,
        ToolArgs::Restart(args) => actions::restart(context, args).await,
        ToolArgs::Scale(args) => actions::scale(context, args).await,
        ToolArgs::Rollback(args) => actions::rollback(context, args).await,
        ToolArgs::SetMemoryLimit(args) => actions::set_memory_limit(context, args).await,
        ToolArgs::Declare(_) => Err(Failure::Refused(Refusal::new(
            RefusalReason::ToolNotAllowed,
            "declare is graded by the referee, it is not run as a tool",
        ))),
    };
    let tool = args.tool();
    let outcome = match run {
        Ok(text) => ToolOutcome::Ran(ToolOutput::new(&text, false)),
        Err(Failure::Refused(refusal)) => ToolOutcome::Refused(refusal),
        // The cause can quote the API server or Prometheus: one line.
        Err(Failure::Error(cause)) => ToolOutcome::Ran(ToolOutput::failure(&tool, &cause)),
    };
    match &outcome {
        ToolOutcome::Refused(refusal) => log_refusal(context, args, refusal),
        ToolOutcome::Ran(output) if output.is_error() => tracing::warn!(
            round = %context.round,
            side = %context.side,
            %tool,
            args = %summary(args),
            error = %text::clip(output.text(), MAX_MESSAGE_CHARS),
            "tool call failed"
        ),
        ToolOutcome::Ran(output) => tracing::debug!(
            round = %context.round,
            side = %context.side,
            %tool,
            args = %summary(args),
            chars = text::width(output.text()),
            "tool call executed"
        ),
    }
    outcome
}

/// The arguments of a call as the referee records, answers and publishes
/// them: what the agent sent, with every U+0000 of a key or of a string,
/// however deep, written `\u{0}`, the way the outputs escape it. PostgreSQL
/// refuses that character in `jsonb`, and nothing else is changed: the
/// guardrails rule on the arguments as they were sent.
#[must_use]
pub fn storable_args(args: &Map<String, Value>) -> Map<String, Value> {
    args.iter()
        .map(|(key, value)| (storable_text(key).into_owned(), storable_value(value)))
        .collect()
}

/// The name of a tool as the referee records it: a name outside the
/// catalogue with its U+0000 written `\u{0}`, like [`storable_args`].
#[must_use]
pub fn storable_tool(tool: &ToolName) -> ToolName {
    match tool {
        ToolName::Other(name) if name.contains('\0') => {
            ToolName::from(storable_text(name).into_owned())
        }
        known => known.clone(),
    }
}

fn storable_value(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(storable_text(text).into_owned()),
        Value::Array(items) => Value::Array(items.iter().map(storable_value).collect()),
        Value::Object(fields) => Value::Object(storable_args(fields)),
        Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
    }
}

/// `text` with every U+0000 escaped as [`text::escape`] does it.
fn storable_text(text: &str) -> Cow<'_, str> {
    if text.contains('\0') {
        Cow::Owned(text.replace('\0', &text::escape("\0")))
    } else {
        Cow::Borrowed(text)
    }
}

fn log_refusal(context: &ToolContext<'_>, args: &ToolArgs, refusal: &Refusal) {
    tracing::warn!(
        round = %context.round,
        side = %context.side,
        tool = %args.tool(),
        reason = %refusal.reason(),
        args = %summary(args),
        detail = %refusal.message(),
        "tool call refused"
    );
}

/// The arguments of a call in a few words, for the logs: never the whole of
/// a free-text argument, which can be large.
fn summary(args: &ToolArgs) -> String {
    const FREE_TEXT: usize = 80;
    let optional = |value: Option<String>| value.unwrap_or_else(|| "-".to_owned());
    match args {
        ToolArgs::Promql(args) => format!(
            "query={} ({} chars)",
            text::quoted(&args.query, FREE_TEXT),
            text::width(&args.query)
        ),
        ToolArgs::Pods(args) => {
            format!("service={}", optional(args.service.map(|s| s.to_string())))
        }
        ToolArgs::Logs(args) => format!(
            "service={} pod={} lines={} previous={}",
            args.service,
            optional(args.pod.as_deref().map(|pod| text::quoted(pod, FREE_TEXT))),
            optional(args.lines.map(|lines| lines.to_string())),
            args.previous
        ),
        ToolArgs::Events(args) => {
            format!("service={}", optional(args.service.map(|s| s.to_string())))
        }
        ToolArgs::Describe(args) => format!(
            "kind={} name={}",
            args.kind,
            text::quoted(&args.name, FREE_TEXT)
        ),
        ToolArgs::RolloutHistory(args) => format!("service={}", args.service),
        ToolArgs::Restart(args) => format!("service={}", args.service),
        ToolArgs::Scale(args) => format!("service={} replicas={}", args.service, args.replicas),
        ToolArgs::Rollback(args) => format!("service={}", args.service),
        ToolArgs::SetMemoryLimit(args) => {
            format!("service={} limit_mib={}", args.service, args.limit_mib)
        }
        ToolArgs::Declare(diagnosis) => {
            format!("service={} kind={}", diagnosis.service, diagnosis.kind)
        }
    }
}

#[cfg(test)]
mod tests;
