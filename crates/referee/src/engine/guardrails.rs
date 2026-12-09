//! The guardrails of a tool call: what the engine decides before anything
//! runs.
//!
//! The contract checks a tool call in this order, and the first check that
//! fails is the reason of the refusal (`docs/agent-api.md`, "Guardrails"):
//!
//! 1. call budget: `call_budget_exhausted`;
//! 2. allow-list of the side: `tool_not_allowed`;
//! 3. shape of the arguments: `invalid_arguments`;
//! 4. bounds: `out_of_bounds`;
//! 5. limit of the kind: `action_limit_reached`, `attempts_exhausted`.
//!
//! [`rule_declare`] applies them to a `declare`, the one tool the diagnosis
//! endpoint carries, and [`rule_tool`] to the ten other tools, whose bounds
//! are [`tools::check`](crate::tools::check) and whose execution is
//! [`tools::execute`](crate::tools::execute). The tools endpoint sends a
//! `declare` to [`Engine::declare`](super::Engine::declare), the operation
//! behind the diagnosis endpoint, and every other call to
//! [`Engine::tool`](super::Engine::tool).
//!
//! The allow-lists ([`allows`]): Red may call the six observation tools, to
//! look at the cluster before it attacks (its turn is the `attack` phase,
//! so it never observes a fault of its own); an action or a `declare` with
//! Red's key is refused with `tool_not_allowed`. Blue may call the eleven
//! tools of the catalogue. Nothing else exists for either side. Both sides
//! go through the same executor and the same secrecy filters
//! ([`tools`](crate::tools)): Red sees the target application, never the
//! referee's objects.
//!
//! A refusal message is escaped and cut like those of the other tools
//! ([`tools::Refusal`](crate::tools::Refusal)): it can quote what the model
//! wrote.

use common::agent_api::{Budget, ToolArgs, ToolArgsError, ToolRequest};
use common::{Diagnosis, RefusalReason, Side, ToolKind, ToolName};
use serde_json::{Map, Value};

use crate::tools::Refusal;

/// Whether `side` may call `tool`: the allow-list of step 2. Blue may call
/// every tool of the catalogue; Red the observation tools only (`promql`,
/// `pods`, `logs`, `events`, `describe`, `rollout_history`), never an action
/// nor `declare`. A name outside the catalogue is nobody's tool.
#[must_use]
pub fn allows(side: Side, tool: &ToolName) -> bool {
    match (side, tool.kind()) {
        (_, None) => false,
        (Side::Blue, Some(_)) => true,
        (Side::Red, Some(kind)) => kind == ToolKind::Observation,
    }
}

/// The decision on a call of one of the ten tools other than `declare`,
/// taken before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolRuling {
    /// Refused: recorded with this reason, nothing runs.
    Refuse {
        /// The guardrail that refused the call.
        reason: RefusalReason,
        /// The explanation for the agent.
        message: String,
    },
    /// Allowed: run the tool with these arguments.
    Run(ToolArgs),
}

/// Rules on `request` from `side`, when the side has `budget` left in the
/// round. `bounds` is the check of step 4, the referee's rules on the
/// arguments: [`tools::check`](crate::tools::check).
///
/// A `declare` is ruled on by [`rule_declare`] and graded by the engine; it
/// is refused here as [`tools::execute`](crate::tools::execute) refuses it.
#[must_use]
pub fn rule_tool(
    side: Side,
    budget: Budget,
    request: &ToolRequest,
    bounds: impl FnOnce(&ToolArgs) -> Result<(), Refusal>,
) -> ToolRuling {
    let refuse = |reason, message: &str| {
        let refusal = Refusal::new(reason, message);
        ToolRuling::Refuse {
            reason: refusal.reason(),
            message: refusal.message().to_owned(),
        }
    };
    let tool = &request.tool;

    if budget.calls.is_exhausted() {
        return refuse(
            RefusalReason::CallBudgetExhausted,
            &calls_used(budget.calls.limit),
        );
    }
    if !allows(side, tool) {
        return refuse(
            RefusalReason::ToolNotAllowed,
            &format!("`{tool}` is not a {side} tool"),
        );
    }
    let args = match request.parse_args() {
        Ok(ToolArgs::Declare(_)) => {
            return refuse(
                RefusalReason::ToolNotAllowed,
                "declare is graded by the referee, it is not run as a tool",
            );
        }
        Ok(args) => args,
        Err(error @ ToolArgsError::Invalid { .. }) => {
            return refuse(RefusalReason::InvalidArguments, &error.to_string());
        }
        Err(error @ ToolArgsError::UnknownTool { .. }) => {
            return refuse(RefusalReason::ToolNotAllowed, &error.to_string());
        }
    };
    if let Err(refusal) = bounds(&args) {
        return ToolRuling::Refuse {
            reason: refusal.reason(),
            message: refusal.message().to_owned(),
        };
    }
    if args.tool().kind() == Some(ToolKind::Action) && budget.actions.is_exhausted() {
        return refuse(
            RefusalReason::ActionLimitReached,
            &format!("the {} actions of the round are used", budget.actions.limit),
        );
    }
    ToolRuling::Run(args)
}

/// The message of a call refused for the call budget.
fn calls_used(limit: u32) -> String {
    format!("the {limit} tool calls of the round are used")
}

/// The decision on a `declare`, taken before anything is graded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ruling {
    /// Refused: recorded with this reason, nothing graded, no attempt used.
    Refuse {
        /// The guardrail that refused the call.
        reason: RefusalReason,
        /// The explanation for the agent.
        message: String,
    },
    /// Allowed: grade this diagnosis.
    Grade(Diagnosis),
}

/// Rules on a `declare` by `side` with the raw arguments `args`, when the
/// side has `budget` left in the round.
#[must_use]
pub fn rule_declare(side: Side, budget: Budget, args: &Map<String, Value>) -> Ruling {
    let refuse = |reason, message: String| {
        let refusal = Refusal::new(reason, &message);
        Ruling::Refuse {
            reason: refusal.reason(),
            message: refusal.message().to_owned(),
        }
    };

    if budget.calls.is_exhausted() {
        return refuse(
            RefusalReason::CallBudgetExhausted,
            calls_used(budget.calls.limit),
        );
    }
    if !allows(side, &ToolName::Declare) {
        return refuse(
            RefusalReason::ToolNotAllowed,
            format!("`{}` is not a {side} tool", ToolName::Declare),
        );
    }
    let diagnosis = match serde_json::from_value::<Diagnosis>(Value::Object(args.clone())) {
        Ok(diagnosis) => diagnosis,
        Err(error) => {
            return refuse(
                RefusalReason::InvalidArguments,
                format!("invalid arguments for `{}`: {error}", ToolName::Declare),
            );
        }
    };
    if budget.diagnoses.is_exhausted() {
        return refuse(
            RefusalReason::AttemptsExhausted,
            format!(
                "the {} diagnosis attempts of the round are used",
                budget.diagnoses.limit
            ),
        );
    }
    Ruling::Grade(diagnosis)
}

#[cfg(test)]
mod tests {
    use common::agent_api::{Budget, PodsArgs, Quota, ScaleArgs, ToolArgs, ToolRequest};
    use common::{Diagnosis, FaultKind, RefusalReason, Service, Side, ToolKind, ToolName};
    use serde_json::{json, Map, Value};

    use super::{allows, rule_declare, rule_tool, Ruling, ToolRuling};
    use crate::cluster::FakeCluster;
    use crate::tools::prometheus::FakePrometheus;
    use crate::tools::{self, Refusal, ToolContext};

    fn budget(calls: u32, diagnoses: u32) -> Budget {
        Budget {
            calls: Quota {
                used: calls,
                limit: 30,
            },
            actions: Quota { used: 0, limit: 4 },
            diagnoses: Quota {
                used: diagnoses,
                limit: 3,
            },
        }
    }

    /// Blue's budget with `calls` calls and `actions` actions used.
    fn spent(calls: u32, actions: u32) -> Budget {
        Budget {
            actions: Quota {
                used: actions,
                limit: 4,
            },
            ..budget(calls, 0)
        }
    }

    fn request(tool: &str, args: Value) -> ToolRequest {
        ToolRequest::new(tool, args.as_object().cloned().unwrap())
    }

    /// Rules on `request` with the bounds of the tools.
    fn rule(side: Side, budget: Budget, request: &ToolRequest) -> ToolRuling {
        let cluster = FakeCluster::healthy();
        let prometheus = FakePrometheus::new();
        let context = ToolContext {
            cluster: &cluster,
            prometheus: &prometheus,
            round: "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01".parse().unwrap(),
            side,
            now: "2026-12-07T14:45:00Z".parse().unwrap(),
        };
        rule_tool(side, budget, request, |args| tools::check(&context, args))
    }

    fn refused(ruling: ToolRuling) -> (RefusalReason, String) {
        match ruling {
            ToolRuling::Refuse { reason, message } => (reason, message),
            ToolRuling::Run(args) => panic!("allowed {args:?}"),
        }
    }

    /// One request per tool of the catalogue but `declare`, well formed.
    fn every_tool() -> Vec<ToolRequest> {
        vec![
            request("promql", json!({ "query": "slo:gateway_error_rate:30s" })),
            request("pods", json!({})),
            request("logs", json!({ "service": "tasks" })),
            request("events", json!({ "service": null })),
            request("describe", json!({ "kind": "deployment", "name": "tasks" })),
            request("rollout_history", json!({ "service": "tasks" })),
            request("restart", json!({ "service": "tasks" })),
            request("scale", json!({ "service": "tasks", "replicas": 3 })),
            request("rollback", json!({ "service": "tasks" })),
            request(
                "set_memory_limit",
                json!({ "service": "tasks", "limit_mib": 512 }),
            ),
        ]
    }

    #[test]
    fn blue_runs_each_of_its_tools_with_the_arguments_it_sent() {
        for request in every_tool() {
            let ruling = rule(Side::Blue, spent(29, 3), &request);

            assert_eq!(
                ruling,
                ToolRuling::Run(request.parse_args().unwrap()),
                "{}",
                request.tool
            );
        }
    }

    #[test]
    fn red_runs_each_observation_tool_with_the_arguments_it_sent() {
        let observations: Vec<ToolRequest> = every_tool()
            .into_iter()
            .filter(|request| request.tool.kind() == Some(ToolKind::Observation))
            .collect();
        assert_eq!(observations.len(), 6);

        for request in observations {
            let ruling = rule(Side::Red, budget(11, 0), &request);

            assert_eq!(
                ruling,
                ToolRuling::Run(request.parse_args().unwrap()),
                "{}",
                request.tool
            );
        }
    }

    #[test]
    fn red_cannot_act_declare_or_call_a_tool_outside_the_catalogue() {
        for request in every_tool()
            .into_iter()
            .filter(|request| request.tool.kind() == Some(ToolKind::Action))
            .chain([request("exec", json!({ "cmd": "rm -rf /" }))])
        {
            let (reason, message) = refused(rule(Side::Red, budget(0, 0), &request));

            assert_eq!(reason, RefusalReason::ToolNotAllowed, "{}", request.tool);
            assert_eq!(message, format!("`{}` is not a red tool", request.tool));
        }
        // A `declare` sent as a tool is not run either.
        let declare = request("declare", json!({ "service": "tasks", "kind": "pod_kill" }));
        assert_eq!(
            refused(rule(Side::Red, budget(0, 0), &declare)).0,
            RefusalReason::ToolNotAllowed
        );
        // `declare` too, through the guardrails of the diagnosis.
        let declare = Map::from_iter([
            ("service".to_owned(), json!("tasks")),
            ("kind".to_owned(), json!("pod_kill")),
        ]);
        assert_eq!(
            reason(rule_declare(Side::Red, budget(0, 0), &declare)),
            RefusalReason::ToolNotAllowed
        );
    }

    #[test]
    fn the_allow_lists_give_red_the_observations_and_blue_everything() {
        for tool in ToolName::KNOWN {
            let observation = tool.kind() == Some(ToolKind::Observation);

            assert!(allows(Side::Blue, &tool), "{tool}");
            assert_eq!(allows(Side::Red, &tool), observation, "{tool}");
        }
        for side in [Side::Red, Side::Blue] {
            assert!(!allows(side, &ToolName::from("exec")));
        }
    }

    #[test]
    fn red_spends_its_own_budget_and_is_refused_when_it_is_spent() {
        let pods = request("pods", json!({}));

        assert!(matches!(
            rule(Side::Red, budget(11, 0), &pods),
            ToolRuling::Run(_)
        ));
        let mut spent = budget(12, 0);
        spent.calls.limit = 12;
        assert_eq!(
            refused(rule(Side::Red, spent, &pods)),
            (
                RefusalReason::CallBudgetExhausted,
                "the 12 tool calls of the round are used".to_owned()
            )
        );
    }

    #[test]
    fn blue_cannot_call_a_tool_outside_the_catalogue() {
        for tool in ["exec", "kubectl", "Pods", ""] {
            let (reason, message) =
                refused(rule(Side::Blue, budget(0, 0), &request(tool, json!({}))));

            assert_eq!(reason, RefusalReason::ToolNotAllowed, "{tool}");
            assert_eq!(message, format!("`{tool}` is not a blue tool"));
        }
        // `declare` is graded by the engine, never run.
        let declare = request("declare", json!({ "service": "tasks", "kind": "pod_kill" }));
        assert_eq!(
            refused(rule(Side::Blue, budget(0, 0), &declare)),
            (
                RefusalReason::ToolNotAllowed,
                "declare is graded by the referee, it is not run as a tool".to_owned()
            )
        );
    }

    #[test]
    fn the_tool_guardrails_apply_in_the_order_of_the_contract() {
        // A `scale` that breaks every rule: 40 replicas, no action left.
        let too_many = request("scale", json!({ "service": "tasks", "replicas": 40 }));
        let malformed = request("scale", json!({ "service": "tasks" }));
        let fine = request("scale", json!({ "service": "tasks", "replicas": 3 }));

        let reasons = [
            rule(Side::Red, spent(30, 4), &too_many),
            rule(Side::Red, spent(29, 4), &too_many),
            rule(Side::Blue, spent(29, 4), &malformed),
            rule(Side::Blue, spent(29, 4), &too_many),
            rule(Side::Blue, spent(29, 4), &fine),
        ]
        .map(|ruling| refused(ruling).0);

        assert_eq!(
            reasons,
            [
                RefusalReason::CallBudgetExhausted,
                RefusalReason::ToolNotAllowed,
                RefusalReason::InvalidArguments,
                RefusalReason::OutOfBounds,
                RefusalReason::ActionLimitReached,
            ]
        );
        // An unknown tool is refused for the budget first, then for the
        // allow-list.
        let exec = request("exec", json!({}));
        assert_eq!(
            refused(rule(Side::Blue, spent(30, 0), &exec)).0,
            RefusalReason::CallBudgetExhausted
        );
    }

    #[test]
    fn the_action_limit_stops_actions_and_nothing_else() {
        let observation = request("pods", json!({ "service": "tasks" }));
        let action = request("restart", json!({ "service": "tasks" }));

        assert_eq!(
            rule(Side::Blue, spent(10, 4), &observation),
            ToolRuling::Run(ToolArgs::Pods(PodsArgs {
                service: Some(Service::Tasks)
            }))
        );
        assert_eq!(
            refused(rule(Side::Blue, spent(10, 4), &action)),
            (
                RefusalReason::ActionLimitReached,
                "the 4 actions of the round are used".to_owned()
            )
        );
        assert!(matches!(
            rule(Side::Blue, spent(10, 3), &action),
            ToolRuling::Run(ToolArgs::Restart(_))
        ));
    }

    #[test]
    fn the_bounds_are_those_given_and_come_after_the_shape() {
        let scale = request("scale", json!({ "service": "tasks", "replicas": 3 }));
        let mut checked = Vec::new();

        let ruling = rule_tool(Side::Blue, budget(0, 0), &scale, |args| {
            checked.push(args.clone());
            Err(Refusal::new(RefusalReason::OutOfBounds, "not today"))
        });

        assert_eq!(
            ruling,
            ToolRuling::Refuse {
                reason: RefusalReason::OutOfBounds,
                message: "not today".to_owned()
            }
        );
        assert_eq!(
            checked,
            [ToolArgs::Scale(ScaleArgs {
                service: Service::Tasks,
                replicas: 3
            })]
        );
        // Malformed arguments never reach the bounds.
        let malformed = request("scale", json!({ "replicas": "3" }));
        let ruling = rule_tool(Side::Blue, budget(0, 0), &malformed, |_| {
            panic!("the bounds were checked")
        });
        assert_eq!(refused(ruling).0, RefusalReason::InvalidArguments);
    }

    #[test]
    fn tool_refusals_say_why_and_quote_the_model_safely() {
        let messages = [
            rule(Side::Blue, spent(30, 0), &request("pods", json!({}))),
            rule(
                Side::Blue,
                budget(0, 0),
                &request("scale", json!({ "service": "tasks" })),
            ),
            rule(
                Side::Blue,
                budget(0, 0),
                &request("scale", json!({ "service": "tasks", "replicas": 40 })),
            ),
        ]
        .map(|ruling| refused(ruling).1);

        assert_eq!(messages[0], "the 30 tool calls of the round are used");
        assert_eq!(
            messages[1],
            "invalid arguments for `scale`: missing field `replicas`"
        );
        assert_eq!(messages[2], "replicas must be between 1 and 5, got 40");
        let long = format!("{}\u{1b}[2J\0", "x".repeat(1_000));
        let (_, message) = refused(rule(
            Side::Blue,
            budget(0, 0),
            &ToolRequest::new(ToolName::from(long.as_str()), Map::new()),
        ));
        assert!(
            message.chars().count() <= crate::tools::MAX_MESSAGE_CHARS,
            "{message}"
        );
        assert!(
            !message.contains('\u{1b}') && !message.contains('\0'),
            "{message}"
        );
    }

    fn args(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    fn reason(ruling: Ruling) -> RefusalReason {
        match ruling {
            Ruling::Refuse { reason, .. } => reason,
            Ruling::Grade(diagnosis) => panic!("graded {diagnosis:?}"),
        }
    }

    #[test]
    fn a_well_formed_declare_of_blue_is_graded() {
        let ruling = rule_declare(
            Side::Blue,
            budget(8, 1),
            &args(json!({ "service": "tasks", "kind": "packet_loss", "why": "ignored" })),
        );

        assert_eq!(
            ruling,
            Ruling::Grade(Diagnosis {
                service: Service::Tasks,
                kind: FaultKind::PacketLoss
            })
        );
    }

    #[test]
    fn the_guardrails_apply_in_the_order_of_the_contract() {
        let declare = args(json!({ "service": "tasks", "kind": "packet_loss" }));
        let malformed = args(json!({ "service": "tasks" }));

        // Everything is wrong: the call budget is checked first.
        assert_eq!(
            reason(rule_declare(Side::Red, budget(30, 3), &malformed)),
            RefusalReason::CallBudgetExhausted
        );
        assert_eq!(
            reason(rule_declare(Side::Red, budget(29, 3), &malformed)),
            RefusalReason::ToolNotAllowed
        );
        assert_eq!(
            reason(rule_declare(Side::Blue, budget(29, 3), &malformed)),
            RefusalReason::InvalidArguments
        );
        assert_eq!(
            reason(rule_declare(Side::Blue, budget(29, 3), &declare)),
            RefusalReason::AttemptsExhausted
        );
    }

    #[test]
    fn a_refusal_quoting_the_model_is_escaped_and_cut_like_any_other() {
        let long = format!("{}\u{1b}[2J", "x".repeat(1_000));
        let ruling = rule_declare(
            Side::Blue,
            budget(1, 0),
            &args(json!({ "service": long, "kind": "pod_kill" })),
        );

        let Ruling::Refuse { reason, message } = ruling else {
            panic!("graded");
        };
        assert_eq!(reason, RefusalReason::InvalidArguments);
        assert!(
            message.chars().count() <= crate::tools::MAX_MESSAGE_CHARS,
            "{message}"
        );
        assert!(!message.contains('\u{1b}'), "{message}");
    }

    #[test]
    fn refusals_say_why_without_revealing_anything() {
        let declare = args(json!({ "service": "tasks", "kind": "packet_loss" }));

        let messages: Vec<String> = [
            rule_declare(Side::Blue, budget(30, 0), &declare),
            rule_declare(Side::Red, budget(0, 0), &declare),
            rule_declare(Side::Blue, budget(4, 3), &declare),
            rule_declare(
                Side::Blue,
                budget(4, 0),
                &args(json!({ "service": "db", "kind": "pod_kill" })),
            ),
        ]
        .into_iter()
        .map(|ruling| match ruling {
            Ruling::Refuse { message, .. } => message,
            Ruling::Grade(_) => String::new(),
        })
        .collect();

        assert_eq!(messages[0], "the 30 tool calls of the round are used");
        assert_eq!(messages[1], "`declare` is not a red tool");
        assert_eq!(
            messages[2],
            "the 3 diagnosis attempts of the round are used"
        );
        assert!(
            messages[3].starts_with("invalid arguments for `declare`: unknown variant `db`"),
            "{}",
            messages[3]
        );
    }
}
