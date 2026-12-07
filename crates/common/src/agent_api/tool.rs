//! Tool calls: the request, the answer and the arguments of each tool.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

use super::Budget;
use crate::wire::wire_names;
use crate::{
    Diagnosis, GradedDiagnosis, RefusalReason, Service, ToolCall, ToolName, ToolResult, ToolVerdict,
};

/// One tool call, the body of `POST /agents/rounds/{id}/tools`.
///
/// There is one endpoint for every tool, and the tool is named in the body.
/// A model can ask for a tool that does not exist or send arguments of the
/// wrong shape, and the referee has to record that call and refuse it: with
/// the name and the raw arguments in the body, such a call is a request like
/// any other and its refusal is a normal answer.
///
/// ```json
/// { "tool": "logs", "args": { "service": "tasks", "lines": 50 } }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRequest {
    /// The tool that is asked for, exactly as the agent (or its model) named
    /// it.
    pub tool: ToolName,
    /// The arguments exactly as the agent (or its model) wrote them: a JSON
    /// object, possibly empty; may be left out when empty. The shape each
    /// tool expects is its member of [`ToolArgs`].
    #[serde(default)]
    pub args: Map<String, Value>,
}

impl ToolRequest {
    /// A request for `tool` with raw arguments, for what a model asked for.
    #[must_use]
    pub fn new(tool: impl Into<ToolName>, args: Map<String, Value>) -> Self {
        Self {
            tool: tool.into(),
            args,
        }
    }

    /// Reads the arguments as the typed arguments of the tool.
    ///
    /// # Errors
    ///
    /// See [`ToolArgs::parse`].
    pub fn parse_args(&self) -> Result<ToolArgs, ToolArgsError> {
        ToolArgs::parse(&self.tool, &self.args)
    }
}

impl From<&ToolArgs> for ToolRequest {
    fn from(args: &ToolArgs) -> Self {
        Self {
            tool: args.tool(),
            args: args.to_args(),
        }
    }
}

impl From<ToolArgs> for ToolRequest {
    fn from(args: ToolArgs) -> Self {
        Self::from(&args)
    }
}

/// The answer to a tool call or to a diagnosis: the call as the referee
/// recorded it, its result when it was allowed, and what is left of the
/// budget.
///
/// A refused call is a normal answer, with status 200: the verdict of
/// [`call`](Self::call) says why and [`result`](Self::result) is `null`.
///
/// ```json
/// {
///   "call": {
///     "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
///     "side": "blue",
///     "tool": "scale",
///     "args": { "service": "tasks", "replicas": 40 },
///     "verdict": {
///       "status": "refused",
///       "reason": "out_of_bounds",
///       "message": "replicas must be between 1 and 5"
///     }
///   },
///   "result": null,
///   "budget": {
///     "calls": { "used": 13, "limit": 30 },
///     "actions": { "used": 1, "limit": 4 },
///     "diagnoses": { "used": 0, "limit": 3 }
///   }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResponse {
    /// The call as recorded: its id, the side, the tool, the arguments as
    /// they were sent and the verdict.
    pub call: ToolCall,
    /// What the tool returned. Present exactly when the call was allowed. For
    /// a `declare` it carries the [`GradedDiagnosis`].
    pub result: Option<ToolResult>,
    /// The budget of the calling side after this call.
    pub budget: Budget,
}

impl ToolResponse {
    /// Whether the call was allowed and executed.
    #[must_use]
    pub const fn is_allowed(&self) -> bool {
        self.call.verdict.is_allowed()
    }

    /// Why the call was refused, with the referee's explanation; `None` when
    /// it was allowed.
    #[must_use]
    pub fn refusal(&self) -> Option<(RefusalReason, &str)> {
        match &self.call.verdict {
            ToolVerdict::Allowed => None,
            ToolVerdict::Refused { reason, message } => Some((*reason, message)),
        }
    }

    /// The grade, when the call was a diagnosis that the referee graded.
    #[must_use]
    pub fn diagnosis(&self) -> Option<GradedDiagnosis> {
        self.result.as_ref().and_then(|result| result.diagnosis)
    }
}

/// Arguments of `promql`: runs an instant PromQL query against Prometheus.
///
/// ```json
/// { "query": "slo:gateway_error_rate:30s" }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PromqlArgs {
    /// The PromQL expression, evaluated at the time of the call.
    pub query: String,
}

/// Arguments of `pods`: lists the pods of the `arena` namespace.
///
/// ```json
/// { "service": "tasks" }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct PodsArgs {
    /// Keep only the pods of this service; `null` lists every pod.
    pub service: Option<Service>,
}

/// Arguments of `logs`: reads the most recent log lines of a service.
///
/// ```json
/// { "service": "tasks", "pod": null, "lines": 50, "previous": false }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LogsArgs {
    /// The service whose logs are read.
    pub service: Service,
    /// Read this pod only, by name; `null` lets the referee choose among the
    /// pods of the service.
    pub pod: Option<String>,
    /// How many lines to read from the end; `null` for the referee's
    /// default. Whatever is asked, the result is truncated like every other.
    pub lines: Option<u32>,
    /// Read the previous run of the container instead of the current one:
    /// the way to see why a restarting container died. Defaults to `false`.
    #[serde(default)]
    pub previous: bool,
}

/// Arguments of `events`: lists the recent Kubernetes events of the `arena`
/// namespace.
///
/// ```json
/// { "service": null }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct EventsArgs {
    /// Keep only the events about the deployment and the pods of this
    /// service; `null` lists the events of the namespace.
    pub service: Option<Service>,
}

/// The kinds of Kubernetes object `describe` can show.
///
/// In JSON: `"deployment"` or `"pod"`. The list is closed on purpose: the
/// objects the referee creates to inject a fault are not among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    /// The deployment of a service; its name is the name of the service.
    Deployment,
    /// A pod, by the name `pods` lists it under.
    Pod,
}

wire_names!(ObjectKind as "object kind" {
    Deployment => "deployment",
    Pod => "pod",
});

/// Arguments of `describe`: shows one Kubernetes object in detail.
///
/// ```json
/// { "kind": "deployment", "name": "tasks" }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DescribeArgs {
    /// The kind of the object.
    pub kind: ObjectKind,
    /// The name of the object in the `arena` namespace.
    pub name: String,
}

/// Arguments of `rollout_history`: shows the revisions of a deployment.
///
/// ```json
/// { "service": "tasks" }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RolloutHistoryArgs {
    /// The service whose deployment is inspected.
    pub service: Service,
}

/// Arguments of `restart`: replaces the pods of a deployment.
///
/// ```json
/// { "service": "tasks" }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RestartArgs {
    /// The service whose deployment is restarted.
    pub service: Service,
}

/// Arguments of `scale`: sets the number of replicas of a deployment.
///
/// ```json
/// { "service": "tasks", "replicas": 3 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScaleArgs {
    /// The service whose deployment is scaled.
    pub service: Service,
    /// The number of replicas wanted. The referee allows 1 to 5 and refuses
    /// anything else with `out_of_bounds`; this type does not check it.
    pub replicas: u32,
}

/// Arguments of `rollback`: returns a deployment to its previous revision.
///
/// ```json
/// { "service": "tasks" }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RollbackArgs {
    /// The service whose deployment is rolled back.
    pub service: Service,
}

/// Arguments of `set_memory_limit`: changes the memory limit of a
/// deployment.
///
/// ```json
/// { "service": "tasks", "limit_mib": 512 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SetMemoryLimitArgs {
    /// The service whose deployment is changed.
    pub service: Service,
    /// The new memory limit, in mebibytes. The referee allows up to 1 GiB
    /// (`1024`) and refuses anything else with `out_of_bounds`; this type
    /// does not check it.
    pub limit_mib: u32,
}

/// The typed arguments of the eleven tools of the catalogue, one variant per
/// tool.
///
/// [`ToolArgs::parse`] reads the raw arguments of a [`ToolRequest`];
/// [`ToolRequest::from`] writes them back. The types say what shape the
/// arguments have and nothing about their bounds, which are rules of the
/// referee.
///
/// Optional arguments follow the convention of the crate: written as `null`
/// when empty, and accepted when left out.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ToolArgs {
    /// `promql`
    Promql(PromqlArgs),
    /// `pods`
    Pods(PodsArgs),
    /// `logs`
    Logs(LogsArgs),
    /// `events`
    Events(EventsArgs),
    /// `describe`
    Describe(DescribeArgs),
    /// `rollout_history`
    RolloutHistory(RolloutHistoryArgs),
    /// `restart`
    Restart(RestartArgs),
    /// `scale`
    Scale(ScaleArgs),
    /// `rollback`
    Rollback(RollbackArgs),
    /// `set_memory_limit`
    SetMemoryLimit(SetMemoryLimitArgs),
    /// `declare`: the arguments are a [`Diagnosis`].
    Declare(Diagnosis),
}

impl ToolArgs {
    /// The tool these arguments belong to.
    #[must_use]
    pub const fn tool(&self) -> ToolName {
        match self {
            Self::Promql(_) => ToolName::Promql,
            Self::Pods(_) => ToolName::Pods,
            Self::Logs(_) => ToolName::Logs,
            Self::Events(_) => ToolName::Events,
            Self::Describe(_) => ToolName::Describe,
            Self::RolloutHistory(_) => ToolName::RolloutHistory,
            Self::Restart(_) => ToolName::Restart,
            Self::Scale(_) => ToolName::Scale,
            Self::Rollback(_) => ToolName::Rollback,
            Self::SetMemoryLimit(_) => ToolName::SetMemoryLimit,
            Self::Declare(_) => ToolName::Declare,
        }
    }

    /// Reads raw arguments as the arguments of `tool`.
    ///
    /// Unknown fields are ignored, like everywhere in the crate.
    ///
    /// # Errors
    ///
    /// [`ToolArgsError::UnknownTool`] when `tool` is not in the catalogue
    /// (the referee refuses such a call with `tool_not_allowed`), and
    /// [`ToolArgsError::Invalid`] when a required argument is missing or a
    /// value has the wrong type (refused with `invalid_arguments`).
    pub fn parse(tool: &ToolName, args: &Map<String, Value>) -> Result<Self, ToolArgsError> {
        fn read<T: for<'de> Deserialize<'de>>(
            tool: &ToolName,
            args: &Map<String, Value>,
        ) -> Result<T, ToolArgsError> {
            T::deserialize(Value::Object(args.clone())).map_err(|error| ToolArgsError::Invalid {
                tool: tool.clone(),
                message: error.to_string(),
            })
        }

        match tool {
            ToolName::Promql => read(tool, args).map(Self::Promql),
            ToolName::Pods => read(tool, args).map(Self::Pods),
            ToolName::Logs => read(tool, args).map(Self::Logs),
            ToolName::Events => read(tool, args).map(Self::Events),
            ToolName::Describe => read(tool, args).map(Self::Describe),
            ToolName::RolloutHistory => read(tool, args).map(Self::RolloutHistory),
            ToolName::Restart => read(tool, args).map(Self::Restart),
            ToolName::Scale => read(tool, args).map(Self::Scale),
            ToolName::Rollback => read(tool, args).map(Self::Rollback),
            ToolName::SetMemoryLimit => read(tool, args).map(Self::SetMemoryLimit),
            ToolName::Declare => read(tool, args).map(Self::Declare),
            ToolName::Other(name) => Err(ToolArgsError::UnknownTool { tool: name.clone() }),
        }
    }

    /// The arguments as the JSON object of a [`ToolRequest`].
    #[must_use]
    pub fn to_args(&self) -> Map<String, Value> {
        fn object<T: Serialize>(args: &T) -> Map<String, Value> {
            match serde_json::to_value(args) {
                Ok(Value::Object(object)) => object,
                // Every argument type is a struct of strings, numbers and
                // string enums, which always serializes to an object.
                _ => Map::new(),
            }
        }

        match self {
            Self::Promql(args) => object(args),
            Self::Pods(args) => object(args),
            Self::Logs(args) => object(args),
            Self::Events(args) => object(args),
            Self::Describe(args) => object(args),
            Self::RolloutHistory(args) => object(args),
            Self::Restart(args) => object(args),
            Self::Scale(args) => object(args),
            Self::Rollback(args) => object(args),
            Self::SetMemoryLimit(args) => object(args),
            Self::Declare(args) => object(args),
        }
    }
}

/// Why raw arguments are not the arguments of a tool.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ToolArgsError {
    /// The tool is not one of the catalogue.
    #[error("`{tool}` is not a tool of the catalogue")]
    UnknownTool {
        /// The name that was asked for.
        tool: String,
    },
    /// The arguments do not have the shape the tool expects.
    #[error("invalid arguments for `{tool}`: {message}")]
    Invalid {
        /// The tool the arguments were read for.
        tool: ToolName,
        /// What is wrong, e.g. ``missing field `service` ``.
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Map, Value};

    use super::{
        DescribeArgs, EventsArgs, LogsArgs, ObjectKind, PodsArgs, PromqlArgs, RestartArgs,
        RollbackArgs, RolloutHistoryArgs, ScaleArgs, SetMemoryLimitArgs, ToolArgs, ToolArgsError,
        ToolRequest, ToolResponse,
    };
    use crate::agent_api::{Budget, Quota};
    use crate::testing::{assert_json, assert_wire_names, tool_call_id, TOOL_CALL_ID};
    use crate::{
        Diagnosis, DiagnosisOutcome, FaultKind, GradedDiagnosis, RefusalReason, Service, Side,
        ToolCall, ToolName, ToolResult, ToolVerdict,
    };

    fn object(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    /// One value per tool, in catalogue order, with the JSON it must write.
    fn samples() -> Vec<(ToolArgs, Value)> {
        vec![
            (
                ToolArgs::Promql(PromqlArgs {
                    query: "slo:gateway_error_rate:30s".to_owned(),
                }),
                json!({ "query": "slo:gateway_error_rate:30s" }),
            ),
            (
                ToolArgs::Pods(PodsArgs {
                    service: Some(Service::Tasks),
                }),
                json!({ "service": "tasks" }),
            ),
            (
                ToolArgs::Logs(LogsArgs {
                    service: Service::Tasks,
                    pod: None,
                    lines: Some(50),
                    previous: false,
                }),
                json!({ "service": "tasks", "pod": null, "lines": 50, "previous": false }),
            ),
            (
                ToolArgs::Events(EventsArgs { service: None }),
                json!({ "service": null }),
            ),
            (
                ToolArgs::Describe(DescribeArgs {
                    kind: ObjectKind::Deployment,
                    name: "tasks".to_owned(),
                }),
                json!({ "kind": "deployment", "name": "tasks" }),
            ),
            (
                ToolArgs::RolloutHistory(RolloutHistoryArgs {
                    service: Service::Notifier,
                }),
                json!({ "service": "notifier" }),
            ),
            (
                ToolArgs::Restart(RestartArgs {
                    service: Service::Gateway,
                }),
                json!({ "service": "gateway" }),
            ),
            (
                ToolArgs::Scale(ScaleArgs {
                    service: Service::Tasks,
                    replicas: 3,
                }),
                json!({ "service": "tasks", "replicas": 3 }),
            ),
            (
                ToolArgs::Rollback(RollbackArgs {
                    service: Service::Tasks,
                }),
                json!({ "service": "tasks" }),
            ),
            (
                ToolArgs::SetMemoryLimit(SetMemoryLimitArgs {
                    service: Service::Tasks,
                    limit_mib: 512,
                }),
                json!({ "service": "tasks", "limit_mib": 512 }),
            ),
            (
                ToolArgs::Declare(Diagnosis {
                    service: Service::Tasks,
                    kind: FaultKind::PacketLoss,
                }),
                json!({ "service": "tasks", "kind": "packet_loss" }),
            ),
        ]
    }

    fn budget() -> Budget {
        Budget {
            calls: Quota {
                used: 13,
                limit: 30,
            },
            actions: Quota { used: 1, limit: 4 },
            diagnoses: Quota { used: 0, limit: 3 },
        }
    }

    #[test]
    fn there_is_one_argument_type_per_tool_of_the_catalogue() {
        let tools: Vec<ToolName> = samples().iter().map(|(args, _)| args.tool()).collect();

        assert_eq!(tools, ToolName::KNOWN);
    }

    #[test]
    fn typed_arguments_write_and_read_their_exact_json() {
        for (args, expected) in samples() {
            let tool = args.tool();

            assert_eq!(Value::Object(args.to_args()), expected, "{tool}");
            assert_eq!(
                ToolArgs::parse(&tool, &object(expected)),
                Ok(args),
                "{tool}"
            );
        }
    }

    #[test]
    fn each_argument_struct_json() {
        assert_json(
            &PromqlArgs {
                query: "up".to_owned(),
            },
            json!({ "query": "up" }),
        );
        assert_json(&PodsArgs { service: None }, json!({ "service": null }));
        assert_json(
            &LogsArgs {
                service: Service::Notifier,
                pod: Some("notifier-7c9d8-x2x4k".to_owned()),
                lines: None,
                previous: true,
            },
            json!({
                "service": "notifier",
                "pod": "notifier-7c9d8-x2x4k",
                "lines": null,
                "previous": true
            }),
        );
        assert_json(
            &EventsArgs {
                service: Some(Service::Gateway),
            },
            json!({ "service": "gateway" }),
        );
        assert_json(
            &DescribeArgs {
                kind: ObjectKind::Pod,
                name: "tasks-5d4f7-abcde".to_owned(),
            },
            json!({ "kind": "pod", "name": "tasks-5d4f7-abcde" }),
        );
        assert_json(
            &RolloutHistoryArgs {
                service: Service::Tasks,
            },
            json!({ "service": "tasks" }),
        );
        assert_json(
            &RestartArgs {
                service: Service::Tasks,
            },
            json!({ "service": "tasks" }),
        );
        assert_json(
            &ScaleArgs {
                service: Service::Tasks,
                replicas: 5,
            },
            json!({ "service": "tasks", "replicas": 5 }),
        );
        assert_json(
            &RollbackArgs {
                service: Service::Tasks,
            },
            json!({ "service": "tasks" }),
        );
        assert_json(
            &SetMemoryLimitArgs {
                service: Service::Tasks,
                limit_mib: 1024,
            },
            json!({ "service": "tasks", "limit_mib": 1024 }),
        );
    }

    #[test]
    fn object_kind_wire_names() {
        assert_wire_names(&ObjectKind::ALL, &["deployment", "pod"]);
    }

    #[test]
    fn optional_arguments_may_be_left_out() {
        assert_eq!(
            ToolArgs::parse(&ToolName::Pods, &Map::new()),
            Ok(ToolArgs::Pods(PodsArgs { service: None }))
        );
        assert_eq!(
            ToolArgs::parse(&ToolName::Events, &Map::new()),
            Ok(ToolArgs::Events(EventsArgs { service: None }))
        );
        assert_eq!(
            ToolArgs::parse(&ToolName::Logs, &object(json!({ "service": "tasks" }))),
            Ok(ToolArgs::Logs(LogsArgs {
                service: Service::Tasks,
                pod: None,
                lines: None,
                previous: false,
            }))
        );
    }

    #[test]
    fn unknown_arguments_are_ignored() {
        let args = object(json!({ "service": "tasks", "namespace": "arena" }));

        assert_eq!(
            ToolArgs::parse(&ToolName::Restart, &args),
            Ok(ToolArgs::Restart(RestartArgs {
                service: Service::Tasks,
            }))
        );
    }

    #[test]
    fn the_types_do_not_enforce_the_bounds_of_the_referee() {
        let scale = object(json!({ "service": "tasks", "replicas": 40 }));
        let memory = object(json!({ "service": "tasks", "limit_mib": 65536 }));

        assert!(ToolArgs::parse(&ToolName::Scale, &scale).is_ok());
        assert!(ToolArgs::parse(&ToolName::SetMemoryLimit, &memory).is_ok());
    }

    #[test]
    fn malformed_arguments_are_invalid() {
        let cases = [
            (ToolName::Promql, json!({})),
            (ToolName::Promql, json!({ "query": 3 })),
            (ToolName::Pods, json!({ "service": "postgres" })),
            (ToolName::Logs, json!({ "lines": 50 })),
            (ToolName::Logs, json!({ "service": "tasks", "lines": -1 })),
            (ToolName::Describe, json!({ "kind": "secret", "name": "x" })),
            (ToolName::Scale, json!({ "service": "tasks" })),
            (
                ToolName::Scale,
                json!({ "service": "tasks", "replicas": "3" }),
            ),
            (ToolName::SetMemoryLimit, json!({ "service": "tasks" })),
            (ToolName::Declare, json!({ "service": "tasks" })),
            (
                ToolName::Declare,
                json!({ "service": "tasks", "kind": "disk_full" }),
            ),
        ];

        for (tool, args) in cases {
            let error = ToolArgs::parse(&tool, &object(args.clone())).unwrap_err();

            assert!(
                matches!(&error, ToolArgsError::Invalid { tool: named, .. } if named == &tool),
                "{tool} {args}: {error:?}"
            );
        }
    }

    #[test]
    fn invalid_arguments_say_what_is_wrong() {
        let error =
            ToolArgs::parse(&ToolName::Scale, &object(json!({ "service": "tasks" }))).unwrap_err();

        assert_eq!(
            error.to_string(),
            "invalid arguments for `scale`: missing field `replicas`"
        );
    }

    #[test]
    fn a_tool_outside_the_catalogue_has_no_arguments() {
        let error = ToolArgs::parse(&ToolName::from("exec"), &Map::new()).unwrap_err();

        assert_eq!(
            error,
            ToolArgsError::UnknownTool {
                tool: "exec".to_owned()
            }
        );
        assert_eq!(error.to_string(), "`exec` is not a tool of the catalogue");
    }

    #[test]
    fn tool_request_json() {
        let request = ToolRequest::new("logs", object(json!({ "service": "tasks", "lines": 50 })));

        assert_eq!(request.tool, ToolName::Logs);
        assert_json(
            &request,
            json!({ "tool": "logs", "args": { "service": "tasks", "lines": 50 } }),
        );
    }

    #[test]
    fn tool_request_keeps_what_a_model_wrote() {
        let request = ToolRequest::new("exec", object(json!({ "cmd": ["rm", "-rf", "/"] })));

        assert_eq!(request.tool, ToolName::Other("exec".to_owned()));
        assert_json(
            &request,
            json!({ "tool": "exec", "args": { "cmd": ["rm", "-rf", "/"] } }),
        );
        assert!(matches!(
            request.parse_args(),
            Err(ToolArgsError::UnknownTool { .. })
        ));
    }

    #[test]
    fn tool_request_arguments_may_be_left_out_but_must_be_an_object() {
        let request: ToolRequest = serde_json::from_value(json!({ "tool": "pods" })).unwrap();

        assert_eq!(request, ToolRequest::new(ToolName::Pods, Map::new()));
        assert!(
            serde_json::from_value::<ToolRequest>(json!({ "tool": "pods", "args": "tasks" }))
                .is_err()
        );
        assert!(serde_json::from_value::<ToolRequest>(json!({ "args": {} })).is_err());
    }

    #[test]
    fn typed_arguments_convert_to_a_request_and_back() {
        for (args, expected) in samples() {
            let request = ToolRequest::from(&args);

            assert_eq!(request.tool, args.tool());
            assert_eq!(Value::Object(request.args.clone()), expected);
            assert_eq!(request.parse_args(), Ok(args.clone()));
            assert_eq!(ToolRequest::from(args), request);
        }
    }

    #[test]
    fn refused_tool_response_json() {
        let response = ToolResponse {
            call: ToolCall {
                id: tool_call_id(),
                side: Side::Blue,
                tool: ToolName::Scale,
                args: object(json!({ "service": "tasks", "replicas": 40 })),
                verdict: ToolVerdict::Refused {
                    reason: RefusalReason::OutOfBounds,
                    message: "replicas must be between 1 and 5".to_owned(),
                },
            },
            result: None,
            budget: budget(),
        };

        assert_json(
            &response,
            json!({
                "call": {
                    "id": TOOL_CALL_ID,
                    "side": "blue",
                    "tool": "scale",
                    "args": { "service": "tasks", "replicas": 40 },
                    "verdict": {
                        "status": "refused",
                        "reason": "out_of_bounds",
                        "message": "replicas must be between 1 and 5"
                    }
                },
                "result": null,
                "budget": {
                    "calls": { "used": 13, "limit": 30 },
                    "actions": { "used": 1, "limit": 4 },
                    "diagnoses": { "used": 0, "limit": 3 }
                }
            }),
        );
        assert!(!response.is_allowed());
        assert_eq!(
            response.refusal(),
            Some((
                RefusalReason::OutOfBounds,
                "replicas must be between 1 and 5"
            ))
        );
        assert_eq!(response.diagnosis(), None);
    }

    #[test]
    fn allowed_tool_response_json() {
        let response = ToolResponse {
            call: ToolCall {
                id: tool_call_id(),
                side: Side::Blue,
                tool: ToolName::Pods,
                args: Map::new(),
                verdict: ToolVerdict::Allowed,
            },
            result: Some(ToolResult {
                call_id: tool_call_id(),
                output: "5/5 Running".to_owned(),
                is_error: false,
                diagnosis: None,
            }),
            budget: budget(),
        };

        assert_json(
            &response,
            json!({
                "call": {
                    "id": TOOL_CALL_ID,
                    "side": "blue",
                    "tool": "pods",
                    "args": {},
                    "verdict": { "status": "allowed" }
                },
                "result": {
                    "call_id": TOOL_CALL_ID,
                    "output": "5/5 Running",
                    "is_error": false,
                    "diagnosis": null
                },
                "budget": {
                    "calls": { "used": 13, "limit": 30 },
                    "actions": { "used": 1, "limit": 4 },
                    "diagnoses": { "used": 0, "limit": 3 }
                }
            }),
        );
        assert!(response.is_allowed());
        assert_eq!(response.refusal(), None);
    }

    #[test]
    fn a_graded_declare_carries_its_grade() {
        let graded = GradedDiagnosis {
            diagnosis: Diagnosis {
                service: Service::Tasks,
                kind: FaultKind::PacketLoss,
            },
            outcome: DiagnosisOutcome::Partial,
            attempt: 1,
            attempts_left: 2,
        };
        let response = ToolResponse {
            call: ToolCall {
                id: tool_call_id(),
                side: Side::Blue,
                tool: ToolName::Declare,
                args: object(json!({ "service": "tasks", "kind": "packet_loss" })),
                verdict: ToolVerdict::Allowed,
            },
            result: Some(ToolResult {
                call_id: tool_call_id(),
                output: "partial".to_owned(),
                is_error: false,
                diagnosis: Some(graded),
            }),
            budget: budget(),
        };

        assert_eq!(response.diagnosis(), Some(graded));
        assert_eq!(
            serde_json::to_value(&response).unwrap()["result"]["diagnosis"],
            json!({
                "diagnosis": { "service": "tasks", "kind": "packet_loss" },
                "outcome": "partial",
                "attempt": 1,
                "attempts_left": 2
            })
        );
    }
}
