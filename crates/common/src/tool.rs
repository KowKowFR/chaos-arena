//! Tool calls: what an agent asks the referee to do, and the referee's answer.

use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::wire::wire_names;
use crate::{GradedDiagnosis, Side, ToolCallId};

/// The name of a tool an agent asks the referee to run.
///
/// In JSON it is the snake_case name of the tool: `"promql"`,
/// `"rollout_history"`, `"set_memory_limit"`, ...
///
/// The vocabulary is open on purpose. A model can ask for a tool that does not
/// exist (`exec`), and the referee still has to record that call and refuse
/// it. Such a name is kept as [`ToolName::Other`], in JSON the raw string.
///
/// Build a `ToolName` from text with [`From`] or [`FromStr`] rather than with
/// the `Other` variant directly: they map known names to their variant, so
/// `Other` never holds one of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ToolName {
    /// Observation: runs a PromQL query against Prometheus.
    Promql,
    /// Observation: lists the pods of the `arena` namespace.
    Pods,
    /// Observation: reads the logs of a service.
    Logs,
    /// Observation: lists the Kubernetes events of the `arena` namespace.
    Events,
    /// Observation: describes a Kubernetes object.
    Describe,
    /// Observation: shows the rollout history of a deployment.
    RolloutHistory,
    /// Action: restarts a deployment.
    Restart,
    /// Action: changes the number of replicas of a deployment.
    Scale,
    /// Action: rolls a deployment back to its previous revision.
    Rollback,
    /// Action: changes the memory limit of a deployment.
    SetMemoryLimit,
    /// Diagnosis: Blue declares which service is hit by which kind of fault.
    ///
    /// Blue submits its [`Diagnosis`](crate::Diagnosis) through its own
    /// endpoint, but on the event stream a diagnosis is a `declare` tool call:
    /// its `args` are the diagnosis, and its [`ToolResult`] carries the
    /// [`GradedDiagnosis`].
    Declare,
    /// A name that is not in the catalogue. Always refused.
    #[serde(untagged)]
    Other(String),
}

impl ToolName {
    /// Every tool of the catalogue: the six observation tools, the four action
    /// tools, then `declare`.
    pub const KNOWN: [Self; 11] = [
        Self::Promql,
        Self::Pods,
        Self::Logs,
        Self::Events,
        Self::Describe,
        Self::RolloutHistory,
        Self::Restart,
        Self::Scale,
        Self::Rollback,
        Self::SetMemoryLimit,
        Self::Declare,
    ];

    /// The name of the tool on the wire.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Promql => "promql",
            Self::Pods => "pods",
            Self::Logs => "logs",
            Self::Events => "events",
            Self::Describe => "describe",
            Self::RolloutHistory => "rollout_history",
            Self::Restart => "restart",
            Self::Scale => "scale",
            Self::Rollback => "rollback",
            Self::SetMemoryLimit => "set_memory_limit",
            Self::Declare => "declare",
            Self::Other(name) => name,
        }
    }

    /// The category of the tool, or `None` for a name outside the catalogue.
    #[must_use]
    pub const fn kind(&self) -> Option<ToolKind> {
        match self {
            Self::Promql
            | Self::Pods
            | Self::Logs
            | Self::Events
            | Self::Describe
            | Self::RolloutHistory => Some(ToolKind::Observation),
            Self::Restart | Self::Scale | Self::Rollback | Self::SetMemoryLimit => {
                Some(ToolKind::Action)
            }
            Self::Declare => Some(ToolKind::Diagnosis),
            Self::Other(_) => None,
        }
    }
}

impl From<&str> for ToolName {
    fn from(name: &str) -> Self {
        Self::KNOWN
            .into_iter()
            .find(|tool| tool.as_str() == name)
            .unwrap_or_else(|| Self::Other(name.to_owned()))
    }
}

impl From<String> for ToolName {
    fn from(name: String) -> Self {
        Self::KNOWN
            .into_iter()
            .find(|tool| tool.as_str() == name)
            .unwrap_or(Self::Other(name))
    }
}

impl FromStr for ToolName {
    type Err = Infallible;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Ok(Self::from(name))
    }
}

impl fmt::Display for ToolName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An open vocabulary: a string in the schema, not an enum.
#[cfg(feature = "openapi")]
impl utoipa::PartialSchema for ToolName {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        crate::openapi::open_vocabulary(
            "The name of a tool an agent asked the referee to run. The catalogue has six \
             observation tools (`promql`, `pods`, `logs`, `events`, `describe`, \
             `rollout_history`), four action tools (`restart`, `scale`, `rollback`, \
             `set_memory_limit`) and `declare`, Blue's diagnosis. The vocabulary is open: a \
             call to a tool that does not exist is recorded under the name the agent sent, \
             and refused.",
            Self::KNOWN.iter().map(Self::as_str),
        )
    }
}

#[cfg(feature = "openapi")]
impl utoipa::ToSchema for ToolName {
    fn name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("ToolName")
    }
}

/// The category of a tool of the catalogue.
///
/// In JSON: `"observation"`, `"action"` or `"diagnosis"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    /// Reads the state of the cluster or of the metrics; changes nothing.
    Observation,
    /// Changes the cluster. Blue has a small number of actions per round.
    Action,
    /// Declares a diagnosis. Blue has a small number of attempts per round.
    Diagnosis,
}

wire_names!(ToolKind as "tool kind" {
    Observation => "observation",
    Action => "action",
    Diagnosis => "diagnosis",
});

/// Why the referee refused a tool call.
///
/// In JSON each reason is its snake_case name, e.g. `"out_of_bounds"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    /// The tool is not on the allow-list of the calling side, or does not
    /// exist.
    ToolNotAllowed,
    /// The arguments are missing or malformed.
    InvalidArguments,
    /// An argument is outside the allowed bounds (e.g. `scale` to 40
    /// replicas).
    OutOfBounds,
    /// The side has used all the tool calls it is allowed in a round.
    CallBudgetExhausted,
    /// Blue has used all the actions it is allowed in a round.
    ActionLimitReached,
    /// Blue has used all its diagnosis attempts for the round.
    AttemptsExhausted,
}

wire_names!(RefusalReason as "refusal reason" {
    ToolNotAllowed => "tool_not_allowed",
    InvalidArguments => "invalid_arguments",
    OutOfBounds => "out_of_bounds",
    CallBudgetExhausted => "call_budget_exhausted",
    ActionLimitReached => "action_limit_reached",
    AttemptsExhausted => "attempts_exhausted",
});

/// The referee's decision on a tool call, taken before anything is executed.
///
/// In JSON it is an object tagged by `status`:
///
/// ```json
/// { "status": "allowed" }
/// ```
///
/// ```json
/// {
///   "status": "refused",
///   "reason": "out_of_bounds",
///   "message": "replicas must be between 1 and 5"
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ToolVerdict {
    /// The call passed every guardrail and is executed.
    Allowed,
    /// The call is not executed.
    Refused {
        /// The guardrail that refused the call.
        reason: RefusalReason,
        /// Explanation for people and for the agent, e.g.
        /// `"replicas must be between 1 and 5"`.
        message: String,
    },
}

impl ToolVerdict {
    /// Whether the call is executed.
    #[must_use]
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed)
    }
}

/// A tool call as recorded by the referee: who asked for what, and the
/// verdict.
///
/// Payload of the `tool.call` event. Every call is recorded, the refused ones
/// included. An allowed call is followed by exactly one [`ToolResult`] with
/// the same id; a refused call is not followed by any.
///
/// ```json
/// {
///   "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
///   "side": "blue",
///   "tool": "logs",
///   "args": { "service": "tasks", "lines": 50 },
///   "verdict": { "status": "allowed" }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ToolCall {
    /// Identifier of the call, repeated in its [`ToolResult`].
    pub id: ToolCallId,
    /// The side that made the call.
    pub side: Side,
    /// The tool that was asked for.
    pub tool: ToolName,
    /// The arguments exactly as the agent sent them: a JSON object, possibly
    /// empty. Their schema is defined per tool by the referee; for
    /// [`ToolName::Declare`] they are a [`Diagnosis`](crate::Diagnosis).
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub args: serde_json::Map<String, serde_json::Value>,
    /// The referee's decision.
    pub verdict: ToolVerdict,
}

/// What an allowed tool call returned.
///
/// Payload of the `tool.result` event.
///
/// ```json
/// {
///   "call_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
///   "output": "WARN timeout 2000 ms calling notifier (x14)",
///   "is_error": false,
///   "diagnosis": null
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ToolResult {
    /// The [`ToolCall`] this result answers.
    pub call_id: ToolCallId,
    /// The text returned to the agent, already truncated by the referee.
    pub output: String,
    /// `true` when the tool was allowed but failed to run (e.g. Prometheus
    /// was unreachable); `output` then describes the failure.
    pub is_error: bool,
    /// The graded diagnosis when the call was a [`ToolName::Declare`]; `null`
    /// for every other tool.
    pub diagnosis: Option<GradedDiagnosis>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{RefusalReason, ToolCall, ToolKind, ToolName, ToolResult, ToolVerdict};
    use crate::testing::{assert_json, assert_wire_names, tool_call_id, TOOL_CALL_ID};
    use crate::{Diagnosis, DiagnosisOutcome, FaultKind, GradedDiagnosis, Service, Side};

    const KNOWN_NAMES: [&str; 11] = [
        "promql",
        "pods",
        "logs",
        "events",
        "describe",
        "rollout_history",
        "restart",
        "scale",
        "rollback",
        "set_memory_limit",
        "declare",
    ];

    fn args(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn known_tool_names_are_snake_case_strings() {
        for (tool, name) in ToolName::KNOWN.iter().zip(KNOWN_NAMES) {
            assert_json(tool, json!(name));
            assert_eq!(tool.as_str(), name);
            assert_eq!(tool.to_string(), name);
        }
    }

    #[test]
    fn unknown_tool_names_are_kept_as_raw_strings() {
        let tool = ToolName::Other("exec".to_owned());

        assert_json(&tool, json!("exec"));
        assert_eq!(tool.as_str(), "exec");
        assert_eq!(tool.to_string(), "exec");
    }

    #[test]
    fn tool_names_must_be_strings() {
        assert!(serde_json::from_value::<ToolName>(json!(3)).is_err());
        assert!(serde_json::from_value::<ToolName>(json!({ "promql": {} })).is_err());
    }

    #[test]
    fn conversions_from_text_map_known_names_to_their_variant() {
        for (tool, name) in ToolName::KNOWN.iter().zip(KNOWN_NAMES) {
            assert_eq!(&ToolName::from(name), tool);
            assert_eq!(&ToolName::from(name.to_owned()), tool);
            assert_eq!(&name.parse::<ToolName>().unwrap(), tool);
        }
    }

    #[test]
    fn conversions_from_text_keep_unknown_names() {
        let expected = ToolName::Other("exec".to_owned());

        assert_eq!(ToolName::from("exec"), expected);
        assert_eq!(ToolName::from("exec".to_owned()), expected);
        assert_eq!("exec".parse::<ToolName>().unwrap(), expected);
        assert_eq!(
            ToolName::from("Promql"),
            ToolName::Other("Promql".to_owned())
        );
    }

    #[test]
    fn kind_groups_the_catalogue() {
        let kinds: Vec<Option<ToolKind>> = ToolName::KNOWN.iter().map(ToolName::kind).collect();

        assert_eq!(kinds[..6], [Some(ToolKind::Observation); 6]);
        assert_eq!(kinds[6..10], [Some(ToolKind::Action); 4]);
        assert_eq!(kinds[10], Some(ToolKind::Diagnosis));
        assert_eq!(ToolName::Other("exec".to_owned()).kind(), None);
    }

    #[test]
    fn tool_kind_wire_names() {
        assert_wire_names(&ToolKind::ALL, &["observation", "action", "diagnosis"]);
    }

    #[test]
    fn refusal_reason_wire_names() {
        assert_wire_names(
            &RefusalReason::ALL,
            &[
                "tool_not_allowed",
                "invalid_arguments",
                "out_of_bounds",
                "call_budget_exhausted",
                "action_limit_reached",
                "attempts_exhausted",
            ],
        );
    }

    #[test]
    fn allowed_verdict_json() {
        assert_json(&ToolVerdict::Allowed, json!({ "status": "allowed" }));
    }

    #[test]
    fn refused_verdict_json() {
        let verdict = ToolVerdict::Refused {
            reason: RefusalReason::OutOfBounds,
            message: "replicas must be between 1 and 5".to_owned(),
        };

        assert_json(
            &verdict,
            json!({
                "status": "refused",
                "reason": "out_of_bounds",
                "message": "replicas must be between 1 and 5"
            }),
        );
    }

    #[test]
    fn refused_verdict_needs_a_reason() {
        assert!(serde_json::from_value::<ToolVerdict>(json!({ "status": "refused" })).is_err());
        assert!(serde_json::from_value::<ToolVerdict>(json!({ "status": "maybe" })).is_err());
    }

    #[test]
    fn is_allowed_tells_the_two_verdicts_apart() {
        let refused = ToolVerdict::Refused {
            reason: RefusalReason::CallBudgetExhausted,
            message: "30 calls used".to_owned(),
        };

        assert!(ToolVerdict::Allowed.is_allowed());
        assert!(!refused.is_allowed());
    }

    #[test]
    fn allowed_tool_call_json() {
        let call = ToolCall {
            id: tool_call_id(),
            side: Side::Blue,
            tool: ToolName::Logs,
            args: args(json!({ "service": "tasks", "lines": 50 })),
            verdict: ToolVerdict::Allowed,
        };

        assert_json(
            &call,
            json!({
                "id": TOOL_CALL_ID,
                "side": "blue",
                "tool": "logs",
                "args": { "service": "tasks", "lines": 50 },
                "verdict": { "status": "allowed" }
            }),
        );
    }

    #[test]
    fn refused_call_to_an_unknown_tool_json() {
        let call = ToolCall {
            id: tool_call_id(),
            side: Side::Blue,
            tool: ToolName::Other("exec".to_owned()),
            args: args(json!({ "pod": "tasks", "cmd": "rm -rf /" })),
            verdict: ToolVerdict::Refused {
                reason: RefusalReason::ToolNotAllowed,
                message: "exec is not a Blue tool".to_owned(),
            },
        };

        assert_json(
            &call,
            json!({
                "id": TOOL_CALL_ID,
                "side": "blue",
                "tool": "exec",
                "args": { "pod": "tasks", "cmd": "rm -rf /" },
                "verdict": {
                    "status": "refused",
                    "reason": "tool_not_allowed",
                    "message": "exec is not a Blue tool"
                }
            }),
        );
    }

    #[test]
    fn tool_call_args_must_be_an_object() {
        let call = json!({
            "id": TOOL_CALL_ID,
            "side": "blue",
            "tool": "pods",
            "args": "service=tasks",
            "verdict": { "status": "allowed" }
        });

        assert!(serde_json::from_value::<ToolCall>(call).is_err());
    }

    #[test]
    fn declare_args_are_a_diagnosis() {
        let diagnosis = Diagnosis {
            service: Service::Tasks,
            kind: FaultKind::NetworkLatency,
        };
        let call = ToolCall {
            id: tool_call_id(),
            side: Side::Blue,
            tool: ToolName::Declare,
            args: args(serde_json::to_value(diagnosis).unwrap()),
            verdict: ToolVerdict::Allowed,
        };

        assert_json(
            &call,
            json!({
                "id": TOOL_CALL_ID,
                "side": "blue",
                "tool": "declare",
                "args": { "service": "tasks", "kind": "network_latency" },
                "verdict": { "status": "allowed" }
            }),
        );
    }

    #[test]
    fn tool_result_json() {
        let result = ToolResult {
            call_id: tool_call_id(),
            output: "WARN timeout 2000 ms calling notifier (x14)".to_owned(),
            is_error: false,
            diagnosis: None,
        };

        assert_json(
            &result,
            json!({
                "call_id": TOOL_CALL_ID,
                "output": "WARN timeout 2000 ms calling notifier (x14)",
                "is_error": false,
                "diagnosis": null
            }),
        );
    }

    #[test]
    fn declare_result_carries_the_graded_diagnosis() {
        let result = ToolResult {
            call_id: tool_call_id(),
            output: "correct: right service, right kind".to_owned(),
            is_error: false,
            diagnosis: Some(GradedDiagnosis {
                diagnosis: Diagnosis {
                    service: Service::Tasks,
                    kind: FaultKind::NetworkLatency,
                },
                outcome: DiagnosisOutcome::Correct,
                attempt: 2,
                attempts_left: 1,
            }),
        };

        assert_json(
            &result,
            json!({
                "call_id": TOOL_CALL_ID,
                "output": "correct: right service, right kind",
                "is_error": false,
                "diagnosis": {
                    "diagnosis": { "service": "tasks", "kind": "network_latency" },
                    "outcome": "correct",
                    "attempt": 2,
                    "attempts_left": 1
                }
            }),
        );
    }
}
