//! What the loop writes to the model: the message that opens a round, the
//! result of every tool call, and the reminder.
//!
//! Everything per round goes here, in the messages, and never in the system
//! prompt, which stays the same from one round to the next. The words are
//! those of the prompt: tool names, refusal reasons and grades are written
//! between backticks as the referee spells them.
//!
//! The model is told what it has left after every call, always in the same
//! line ([`budget_line`]), so that it never has to count: calls, actions and
//! declarations as the referee counted them, and the time until the
//! deadline of the phase.

use std::fmt::Write as _;
use std::time::Duration;

use common::agent_api::{Budget, Quota};
use common::read_api::Rules;
use common::{RefusalReason, Round};

use crate::llm::{ToolResultBlock, ToolUseBlock};

/// The text the model reads when a tool returned nothing at all.
const NO_OUTPUT: &str = "(no output)";

/// Writes a duration the way the model is told it: whole minutes and
/// seconds, the seconds rounded down (`4 min 58 s`, `5 min`, `45 s`).
pub(super) fn format_time(time: Duration) -> String {
    let seconds = time.as_secs();
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds} s"),
        (minutes, 0) => format!("{minutes} min"),
        (minutes, seconds) => format!("{minutes} min {seconds} s"),
    }
}

fn left(quota: Quota, what: &str) -> String {
    format!("{} of {} {what}", quota.remaining(), quota.limit)
}

/// What the model has left: the line that ends every result of a call the
/// referee ruled on, and the opening message.
pub(super) fn budget_line(budget: &Budget, time_left: Duration) -> String {
    format!(
        "Budget left: {}, {}, {}, about {}.",
        left(budget.calls, "calls"),
        left(budget.actions, "actions"),
        left(budget.diagnoses, "declarations"),
        format_time(time_left)
    )
}

/// The first message of a round: what the model needs to start, and
/// nothing about the attack, which Blue never receives.
///
/// An agent that starts in the middle of a round (it was restarted) gets
/// the budget the referee says is left, and is told that its earlier work
/// is lost.
pub(super) fn opening(
    round: &Round,
    budget: &Budget,
    time_left: Duration,
    rules: Option<&Rules>,
) -> String {
    let mut text = format!(
        "Round {} has started: Red's fault is active now, and the referee is ready to run your \
         tool calls.\n\n{}",
        round.number,
        budget_line(budget, time_left)
    );
    if let Some(rules) = rules {
        text.push_str(&rules_line(rules));
    }
    if budget.calls.used > 0 || budget.actions.used > 0 || budget.diagnoses.used > 0 {
        text.push_str(
            " Part of this budget was spent earlier in the round by a session of yours whose \
             findings are lost.",
        );
    }
    text
}

/// What the rules of the tournament change for Blue, as the opening message
/// says it: empty under the standard rules.
pub(super) fn rules_line(rules: &Rules) -> String {
    let mut text = String::new();
    if !rules.allows_combined() {
        text.push_str(" In this tournament Red injects a single fault per round.");
    }
    if !rules.referee_repairs {
        text.push_str(
            " In this tournament the referee does not lift a fault you name: after a `correct` \
             declaration the fault stays in place, and you have to repair the service yourself \
             with your actions (the repair of each kind is in your brief) before the deadline. \
             Once every fault is named you can no longer declare, only act and observe; the \
             round ends when the SLOs are healthy again, and it is lost if they are not by the \
             deadline. Keep actions in your budget for the repair.",
        );
    }
    text
}

/// The reminder the model gets, once per round, when it ends its turn
/// without a `correct` declaration while the round is still on.
pub(super) fn reminder(budget: &Budget, time_left: Duration) -> String {
    format!(
        "The round is still on, and no declaration of yours has been graded `correct`. A \
         diagnosis counts only when you send it with the `declare` tool. If the evidence singles \
         out one service and one kind of fault, call `declare`; otherwise go on investigating.\n\n{}",
        budget_line(budget, time_left)
    )
}

/// Why the round is over for the model, as the last line of the result
/// that ended it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Over {
    /// Its declaration was graded `correct`.
    Solved,
    /// No call is left.
    CallsSpent,
    /// No declaration is left.
    DeclarationsSpent,
}

impl Over {
    fn line(self) -> &'static str {
        match self {
            Self::Solved => {
                "The round is over for you: your declaration was graded `correct`. No further \
                 tool call will be run."
            }
            Self::CallsSpent => {
                "The round is over for you: your tool calls are spent. No further tool call will \
                 be run."
            }
            Self::DeclarationsSpent => {
                "The round is over for you: your declarations are spent. No further tool call \
                 will be run."
            }
        }
    }
}

/// What a call the referee ruled on says to the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ruled<'a> {
    /// The tool ran and returned this output (for `declare`, the grade).
    Output(&'a str),
    /// The tool was allowed but failed to run; the text says why.
    Failed(&'a str),
    /// The referee refused the call.
    Refused(RefusalReason, &'a str),
}

/// The result of a call the referee ruled on: what it said, then what is
/// left, then, when this call ended the round for the model, why.
pub(super) fn ruled(
    call: &ToolUseBlock,
    ruling: Ruled<'_>,
    budget: &Budget,
    time_left: Duration,
    over: Option<Over>,
) -> ToolResultBlock {
    let (mut text, is_error) = match ruling {
        Ruled::Output(output) if output.trim().is_empty() => (NO_OUTPUT.to_owned(), false),
        Ruled::Output(output) => (output.to_owned(), false),
        Ruled::Failed(output) => (format!("The tool failed to run: {output}"), true),
        Ruled::Refused(reason, message) => (
            format!("Refused by the referee (`{reason}`): {message}"),
            true,
        ),
    };
    let _ = write!(text, "\n\n{}", budget_line(budget, time_left));
    if let Some(over) = over {
        let _ = write!(text, "\n{}", over.line());
    }
    if is_error {
        call.error(text)
    } else {
        call.result(text)
    }
}

/// The result of a call the loop answered itself because the referee would
/// refuse it: the quota it needs is spent. Nothing was sent.
pub(super) fn refused_unsent(
    call: &ToolUseBlock,
    reason: RefusalReason,
    message: &str,
    budget: &Budget,
    time_left: Duration,
) -> ToolResultBlock {
    call.error(format!(
        "Refused (`{reason}`): {message}. The call was not sent and cost nothing.\n\n{}",
        budget_line(budget, time_left)
    ))
}

/// The result of a call that was not run, and why. Nothing was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NotRun {
    /// The round ended for the model earlier in the same turn.
    RoundOver,
    /// The call is beyond the number of calls run for one turn.
    TurnLimit(usize),
    /// The arguments are not a JSON object.
    NotAnObject,
}

pub(super) fn not_run(call: &ToolUseBlock, why: NotRun) -> ToolResultBlock {
    call.error(match why {
        NotRun::RoundOver => "Not run: the round is over for you.".to_owned(),
        NotRun::TurnLimit(limit) => format!(
            "Not run: at most {limit} tool calls are run for one turn, and this one came after \
             them. It was not sent and cost nothing: ask for it again if you still need it."
        ),
        NotRun::NotAnObject => {
            "Not sent: the arguments of a tool call must be a JSON object. It cost nothing."
                .to_owned()
        }
    })
}

/// The line the spectators read when a model call failed after part of its
/// answer was shown, and the model is asked again.
pub(super) const RETRY_NOTICE: &str = "(The answer was interrupted. The model is asked again.)";

#[cfg(test)]
mod tests {
    use common::{Phase, RoundId, Score, Timestamp, TournamentId};
    use serde_json::json;

    use super::*;

    fn budget(calls: u32, actions: u32, diagnoses: u32) -> Budget {
        Budget {
            calls: Quota {
                used: calls,
                limit: 30,
            },
            actions: Quota {
                used: actions,
                limit: 4,
            },
            diagnoses: Quota {
                used: diagnoses,
                limit: 3,
            },
        }
    }

    fn round(number: u32) -> Round {
        Round {
            id: RoundId(uuid::Uuid::nil()),
            tournament_id: TournamentId(uuid::Uuid::nil()),
            number,
            phase: Phase::InProgress,
            score: Score::default(),
            winner: None,
            opened_at: Timestamp::UNIX_EPOCH,
            finished_at: None,
        }
    }

    fn call() -> ToolUseBlock {
        ToolUseBlock::new(
            "call_1",
            "scale",
            json!({"service": "tasks", "replicas": 40}),
        )
    }

    fn text(result: &ToolResultBlock) -> String {
        match &result.content {
            Some(::claude::ToolResultContent::Text(text)) => text.clone(),
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn times_are_written_in_minutes_and_seconds() {
        let cases = [
            (Duration::from_secs(300), "5 min"),
            (Duration::from_secs(298), "4 min 58 s"),
            (Duration::from_secs(60), "1 min"),
            (Duration::from_millis(45_900), "45 s"),
            (Duration::ZERO, "0 s"),
        ];
        for (time, expected) in cases {
            assert_eq!(format_time(time), expected);
        }
    }

    #[test]
    fn the_budget_line_says_what_is_left_of_each_quota_and_of_the_time() {
        assert_eq!(
            budget_line(&budget(13, 1, 0), Duration::from_secs(192)),
            "Budget left: 17 of 30 calls, 3 of 4 actions, 3 of 3 declarations, about 3 min 12 s."
        );
    }

    #[test]
    fn the_opening_message_gives_the_round_the_budget_and_the_time() {
        let opening = opening(&round(7), &budget(0, 0, 0), Duration::from_secs(300), None);

        assert_eq!(
            opening,
            "Round 7 has started: Red's fault is active now, and the referee is ready to run \
             your tool calls.\n\nBudget left: 30 of 30 calls, 4 of 4 actions, 3 of 3 \
             declarations, about 5 min."
        );
    }

    #[test]
    fn an_opening_in_the_middle_of_a_round_says_that_earlier_work_is_lost() {
        let opening = opening(&round(2), &budget(12, 1, 1), Duration::from_secs(100), None);

        assert!(opening.contains("18 of 30 calls, 3 of 4 actions, 2 of 3 declarations"));
        assert!(opening.ends_with("by a session of yours whose findings are lost."));
    }

    #[test]
    fn a_result_holds_the_output_then_the_budget() {
        let result = ruled(
            &call(),
            Ruled::Output("deployment/tasks scaled"),
            &budget(5, 1, 0),
            Duration::from_secs(200),
            None,
        );

        assert!(!result.is_error);
        assert_eq!(result.tool_use_id, "call_1");
        assert_eq!(
            text(&result),
            "deployment/tasks scaled\n\nBudget left: 25 of 30 calls, 3 of 4 actions, 3 of 3 \
             declarations, about 3 min 20 s."
        );

        let empty = ruled(
            &call(),
            Ruled::Output("  "),
            &budget(5, 1, 0),
            Duration::ZERO,
            None,
        );
        assert!(text(&empty).starts_with("(no output)\n\n"));
    }

    #[test]
    fn a_refusal_or_a_failure_is_an_error_result_with_its_reason() {
        let refused = ruled(
            &call(),
            Ruled::Refused(
                RefusalReason::OutOfBounds,
                "replicas must be between 1 and 5",
            ),
            &budget(5, 0, 0),
            Duration::from_secs(60),
            None,
        );
        let failed = ruled(
            &call(),
            Ruled::Failed("Prometheus is unreachable"),
            &budget(5, 0, 0),
            Duration::from_secs(60),
            None,
        );

        assert!(refused.is_error && failed.is_error);
        assert!(text(&refused).starts_with(
            "Refused by the referee (`out_of_bounds`): replicas must be between 1 and 5\n\n\
             Budget left: 25 of 30 calls"
        ));
        assert!(text(&failed).starts_with("The tool failed to run: Prometheus is unreachable"));
    }

    #[test]
    fn the_result_that_ends_the_round_says_so_last() {
        let solved = ruled(
            &call(),
            Ruled::Output("correct: 2 attempt(s) left"),
            &budget(9, 1, 1),
            Duration::from_secs(60),
            Some(Over::Solved),
        );
        let spent = ruled(
            &call(),
            Ruled::Output("3 pods"),
            &budget(30, 0, 0),
            Duration::from_secs(60),
            Some(Over::CallsSpent),
        );

        assert!(text(&solved).ends_with(
            "about 1 min.\nThe round is over for you: your declaration was graded `correct`. No \
             further tool call will be run."
        ));
        assert!(text(&spent).contains("0 of 30 calls"));
        assert!(
            text(&spent).ends_with("your tool calls are spent. No further tool call will be run.")
        );
        assert!(Over::DeclarationsSpent
            .line()
            .contains("declarations are spent"));
    }

    #[test]
    fn calls_answered_by_the_loop_say_that_nothing_was_spent() {
        let unsent = refused_unsent(
            &call(),
            RefusalReason::ActionLimitReached,
            "the 4 actions of the round are used",
            &budget(10, 4, 0),
            Duration::from_secs(60),
        );
        assert!(unsent.is_error);
        assert!(text(&unsent).starts_with(
            "Refused (`action_limit_reached`): the 4 actions of the round are used. The call was \
             not sent and cost nothing.\n\nBudget left: 20 of 30 calls, 0 of 4 actions"
        ));

        for (why, expected) in [
            (NotRun::RoundOver, "Not run: the round is over for you."),
            (
                NotRun::TurnLimit(6),
                "Not run: at most 6 tool calls are run for one turn",
            ),
            (
                NotRun::NotAnObject,
                "Not sent: the arguments of a tool call must be a JSON object",
            ),
        ] {
            let result = not_run(&call(), why);
            assert!(result.is_error);
            assert!(text(&result).starts_with(expected), "{why:?}");
        }
    }

    #[test]
    fn the_reminder_names_the_tool_and_the_budget() {
        let reminder = reminder(&budget(4, 0, 0), Duration::from_secs(150));

        assert!(reminder.contains("only when you send it with the `declare` tool"));
        assert!(reminder
            .ends_with("26 of 30 calls, 4 of 4 actions, 3 of 3 declarations, about 2 min 30 s."));
    }

    #[test]
    fn the_opening_says_what_the_rules_change_and_nothing_under_the_standard_ones() {
        use common::read_api::{Rules, RulesPreset};

        assert_eq!(rules_line(&Rules::default()), "");
        let max = rules_line(&Rules::of(RulesPreset::Max));
        assert!(max.contains("does not lift a fault you name"), "{max}");
        assert!(!max.contains("single fault"), "{max}");
        let restricted = rules_line(&Rules::of(RulesPreset::Restricted));
        assert!(restricted.contains("single fault"), "{restricted}");
        assert!(!restricted.contains("lift"), "{restricted}");
        let opening = opening(
            &round(7),
            &budget(0, 0, 0),
            Duration::from_secs(300),
            Some(&Rules::of(RulesPreset::Max)),
        );
        assert!(opening.ends_with(&max), "{opening}");
    }
}
