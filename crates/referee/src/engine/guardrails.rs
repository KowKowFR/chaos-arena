//! The guardrails of a tool call, as far as the diagnosis needs them.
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
//! endpoint carries. The tools endpoint (M3-09) applies the same order to
//! the ten other tools: their bounds are [`tools::check`](crate::tools::check),
//! their execution [`tools::execute`](crate::tools::execute), which refuses a
//! `declare`: the endpoint sends that one to
//! [`Engine::declare`](super::Engine::declare), the operation behind the
//! diagnosis endpoint, which rules on it here.
//!
//! A refusal message is escaped and cut like those of the other tools
//! ([`tools::Refusal`](crate::tools::Refusal)): the message of malformed
//! arguments quotes what the model wrote.

use common::agent_api::Budget;
use common::{Diagnosis, RefusalReason, Side, ToolName};
use serde_json::{Map, Value};

use crate::tools::Refusal;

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
            format!(
                "the {} tool calls of the round are used",
                budget.calls.limit
            ),
        );
    }
    if side != Side::Blue {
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
    use common::agent_api::{Budget, Quota};
    use common::{Diagnosis, FaultKind, RefusalReason, Service, Side};
    use serde_json::{json, Map, Value};

    use super::{rule_declare, Ruling};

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
