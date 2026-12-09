//! The player of the runbook baseline: the loop over the referee.

use std::num::NonZeroU32;
use std::time::Duration;

use common::agent_api::{PodsArgs, PromqlArgs, RoundStatus, ToolArgs, ToolResponse};
use common::{
    Diagnosis, DiagnosisOutcome, GradedDiagnosis, RefusalReason, RoundId, Timestamp, ToolName,
};
use tokio::time::Instant;
use tracing::{error, info, warn};

use super::rules::{Finding, Plan, Repair};
use super::signals::{most_errors, read_pods};
use crate::random_red::{send_patiently, Failure};
use crate::referee_client::{new_idempotency_key, Referee, RefereeError, TextSequencer};

/// The query of the last rule: the rate of 5xx answers of each service, one
/// series per service, as the contract of the referee's tools shows it.
pub const DEFAULT_ERRORS_QUERY: &str =
    "sum by (service) (rate(http_server_requests_total{status=~\"5..\"}[1m]))";

/// How many times the pods are read in a round at most, when the
/// configuration does not say. A fault takes a few seconds to show in the
/// pods (an OOM kill, a crash loop): the first reading can be too early.
pub const DEFAULT_LOOKS: NonZeroU32 = NonZeroU32::MIN.saturating_add(2);

/// The pause between two readings of the pods, when the configuration does
/// not say. Three readings take 40 seconds: 4 points of detection at most.
pub const DEFAULT_LOOK_INTERVAL: Duration = Duration::from_secs(20);

/// The time kept for the action and the declarations: no new reading of the
/// pods starts later than this before the deadline of the phase.
pub const DEFAULT_DEADLINE_MARGIN: Duration = Duration::from_secs(60);

/// How many times one request is sent again after the referee client gave
/// up on it, when the configuration does not say.
pub const DEFAULT_RESEND_LIMIT: u32 = 4;

/// The pause before the first of those resends, when the configuration does
/// not say. It doubles after each one.
pub const DEFAULT_RESEND_PAUSE: Duration = Duration::from_secs(2);

/// The configuration of the runbook baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunbookConfig {
    /// How many times the pods are read in a round at most.
    pub looks: NonZeroU32,
    /// The pause between two readings of the pods.
    pub look_interval: Duration,
    /// No reading of the pods starts later than this before the deadline of
    /// the phase.
    pub deadline_margin: Duration,
    /// The query of the last rule: one series per service, labelled
    /// `service`, the largest being the service with the most errors.
    pub errors_query: String,
    /// The values of the repairs.
    pub repair: Repair,
    /// How many times a request is sent again, unchanged, when the referee
    /// client could not get an answer to it.
    pub resend_limit: u32,
    /// The pause before the first resend; it doubles after each one, up to
    /// 30 seconds.
    pub resend_pause: Duration,
}

impl Default for RunbookConfig {
    fn default() -> Self {
        Self {
            looks: DEFAULT_LOOKS,
            look_interval: DEFAULT_LOOK_INTERVAL,
            deadline_margin: DEFAULT_DEADLINE_MARGIN,
            errors_query: DEFAULT_ERRORS_QUERY.to_owned(),
            repair: Repair::default(),
            resend_limit: DEFAULT_RESEND_LIMIT,
            resend_pause: DEFAULT_RESEND_PAUSE,
        }
    }
}

/// How one of Blue's turns ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnEnd {
    /// A declaration was graded `correct`.
    Solved,
    /// No declaration was graded `correct`: one was `wrong`, the kinds of
    /// the plan or the attempts ran out, or the referee refused a
    /// declaration. Nothing more is sent; the phase times out.
    Unsolved,
    /// The referee said the round is over or no longer waits for Blue.
    OutOfTurn,
    /// The referee could not be reached, or answered with an error.
    RefereeFailed,
}

impl TurnEnd {
    /// The name of the end, for the logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Solved => "solved",
            Self::Unsolved => "unsolved",
            Self::OutOfTurn => "out_of_turn",
            Self::RefereeFailed => "referee_failed",
        }
    }
}

impl std::fmt::Display for TurnEnd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One turn of Blue, as the runbook played it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// The round.
    pub round: RoundId,
    /// Its number in the tournament.
    pub round_number: u32,
    /// What the rules found, when the turn got that far.
    pub finding: Option<Finding>,
    /// The tool calls the referee ruled on, declarations included.
    pub calls: u32,
    /// The action sent, if any, and whether the referee allowed it.
    pub action: Option<(ToolArgs, bool)>,
    /// The calls the referee refused, with the reason, in order.
    pub refusals: Vec<(ToolName, RefusalReason)>,
    /// The declarations as the referee graded them, in order.
    pub declarations: Vec<GradedDiagnosis>,
    /// How the turn ended.
    pub end: TurnEnd,
}

/// Why a turn stopped before its end.
enum Stop {
    OutOfTurn,
    RefereeFailed,
    Fatal(RefereeError),
}

/// The state of one turn being played.
struct Play<'a, R: ?Sized> {
    referee: &'a R,
    config: &'a RunbookConfig,
    round: RoundId,
    number: u32,
    text: TextSequencer,
    /// Whether a line was said already: the next one starts a new line.
    said: bool,
    turn: Turn,
}

/// Plays Blue's turn in the round of `status` with the runbook, through
/// `referee`, which must hold Blue's key; `now` is the referee's clock when
/// it served `status`. See the [module documentation](super) for the rules.
///
/// The Blue agent calls it for the rounds whose player is the runbook
/// (`RoundStatus::player`). It uses no model and reports no usage; it tells
/// the spectators what it does through the text endpoint. A turn that ends
/// without a `correct` declaration is not an error: [`Turn::end`] says how
/// it ended, and the phase times out.
///
/// # Errors
///
/// A [`RefereeError`] that no round can get past: a key the referee
/// rejects, or a client that cannot send anything.
pub async fn play_round<R>(
    referee: &R,
    config: &RunbookConfig,
    status: &RoundStatus,
    now: Timestamp,
) -> Result<Turn, RefereeError>
where
    R: Referee + ?Sized,
{
    let started = Instant::now();
    let left = status
        .phase_deadline
        .and_then(|deadline| deadline.signed_duration_since(now).to_std().ok());
    let mut play = Play {
        referee,
        config,
        round: status.round.id,
        number: status.round.number,
        text: TextSequencer::new(),
        said: false,
        turn: Turn {
            round: status.round.id,
            round_number: status.round.number,
            finding: None,
            calls: 0,
            action: None,
            refusals: Vec::new(),
            declarations: Vec::new(),
            end: TurnEnd::Unsolved,
        },
    };
    let end = match play.steps(status, left.map(|left| started + left)).await {
        Ok(end) => end,
        Err(Stop::OutOfTurn) => TurnEnd::OutOfTurn,
        Err(Stop::RefereeFailed) => TurnEnd::RefereeFailed,
        Err(Stop::Fatal(error)) => return Err(error),
    };
    play.turn.end = end;
    let turn = play.turn;
    info!(
        round = %turn.round,
        number = turn.round_number,
        rule = turn.finding.map(Finding::rule),
        calls = turn.calls,
        declarations = turn.declarations.len(),
        end = %turn.end,
        "runbook Blue's round is over"
    );
    Ok(turn)
}

impl<R: Referee + ?Sized> Play<'_, R> {
    async fn steps(
        &mut self,
        status: &RoundStatus,
        deadline: Option<Instant>,
    ) -> Result<TurnEnd, Stop> {
        let budget = status.budget;
        let finding = self.find(deadline).await?;
        self.turn.finding = Some(finding);
        let plan = finding.plan(&self.config.repair);
        self.say(&format!("Finding: {finding}.")).await?;

        if let Some(action) = &plan.action {
            // A player that takes over a round in the middle does not repeat
            // the action of the one before.
            if budget.actions.used == 0 {
                self.act(action).await?;
            }
        }
        self.declare(&plan, budget.diagnoses.used).await
    }

    /// Reads the pods until a pod rule matches or the readings run out, then
    /// the errors.
    async fn find(&mut self, deadline: Option<Instant>) -> Result<Finding, Stop> {
        let looks = self.config.looks.get();
        for look in 1..=looks {
            self.say(&format!("Reading the pods ({look} of {looks})."))
                .await?;
            let pods = self
                .call(&ToolArgs::Pods(PodsArgs { service: None }))
                .await?;
            if let Some(output) = output(&pods) {
                if let Some(finding) = Finding::from_pods(&read_pods(output)) {
                    return Ok(finding);
                }
            }
            let next = Instant::now() + self.config.look_interval;
            let time_left =
                deadline.is_none_or(|deadline| next + self.config.deadline_margin <= deadline);
            if look == looks || !time_left {
                break;
            }
            tokio::time::sleep(self.config.look_interval).await;
        }

        self.say("No pod signal: looking for the service with the most errors.")
            .await?;
        let errors = self
            .call(&ToolArgs::Promql(PromqlArgs {
                query: self.config.errors_query.clone(),
            }))
            .await?;
        Ok(Finding::from_errors(output(&errors).and_then(most_errors)))
    }

    async fn act(&mut self, action: &ToolArgs) -> Result<(), Stop> {
        self.say(&format!("Action: {}.", describe(action))).await?;
        let response = self.call(action).await?;
        let allowed = response.is_allowed();
        if let Some((reason, message)) = response.refusal() {
            warn!(round = self.number, %reason, message, "the referee refused the runbook's action");
        }
        self.turn.action = Some((action.clone(), allowed));
        Ok(())
    }

    async fn declare(&mut self, plan: &Plan, already: u32) -> Result<TurnEnd, Stop> {
        let service = plan.finding.service();
        let skip = usize::try_from(already).unwrap_or(usize::MAX);
        for kind in plan.kinds.iter().skip(skip) {
            let diagnosis = Diagnosis {
                service,
                kind: *kind,
            };
            self.say(&format!("Declaring {kind} on {service}.")).await?;
            let response = self.call(&ToolArgs::Declare(diagnosis)).await?;
            let Some(graded) = response.diagnosis() else {
                if let Some((reason, message)) = response.refusal() {
                    warn!(round = self.number, %reason, message, "the referee refused the runbook's declaration");
                }
                return Ok(TurnEnd::Unsolved);
            };
            self.turn.declarations.push(graded);
            // The grade is known: a round that ended meanwhile changes
            // nothing to it.
            let _ = self.say(&format!("Graded {}.", graded.outcome)).await;
            match graded.outcome {
                DiagnosisOutcome::Correct => return Ok(TurnEnd::Solved),
                DiagnosisOutcome::Wrong => return Ok(TurnEnd::Unsolved),
                DiagnosisOutcome::Partial if graded.attempts_left == 0 => {
                    return Ok(TurnEnd::Unsolved)
                }
                DiagnosisOutcome::Partial => {}
            }
        }
        Ok(TurnEnd::Unsolved)
    }

    /// One tool call, sent again with the same key while no answer comes
    /// back.
    async fn call(&mut self, args: &ToolArgs) -> Result<ToolResponse, Stop> {
        let request = args.into();
        let key = new_idempotency_key();
        let referee = self.referee;
        let round = self.round;
        let sent = send_patiently(self.config.resend_limit, self.config.resend_pause, || {
            referee.call_tool(round, key, &request)
        })
        .await;
        match sent {
            Ok(response) => {
                self.turn.calls += 1;
                if let Some((reason, _)) = response.refusal() {
                    self.turn.refusals.push((args.tool(), reason));
                }
                Ok(response)
            }
            Err(error) => Err(self.stopped(error)),
        }
    }

    fn stopped(&self, error: RefereeError) -> Stop {
        match Failure::of(&error) {
            Failure::Fatal => Stop::Fatal(error),
            Failure::OutOfTurn => {
                info!(round = self.number, reason = %error, "the round no longer waits for runbook Blue");
                Stop::OutOfTurn
            }
            Failure::Transient | Failure::Permanent => {
                error!(round = self.number, error = %error, "runbook Blue gives up on this round: the referee did not answer");
                Stop::RefereeFailed
            }
        }
    }

    /// Tells the spectators what the runbook does. A failure is logged and
    /// never stops the round, but a round that is over ends the turn: nothing
    /// more is sent for it.
    async fn say(&mut self, line: &str) -> Result<(), Stop> {
        if self.said {
            self.text.push("\n");
        }
        self.said = true;
        self.text.push(line);
        let Some(chunk) = self.text.take_chunk() else {
            return Ok(());
        };
        match self.referee.send_text(self.round, &chunk).await {
            Ok(_) => Ok(()),
            Err(error) if Failure::of(&error) == Failure::OutOfTurn => Err(self.stopped(error)),
            Err(error) => {
                warn!(round = self.number, error = %error, "runbook text not delivered");
                Ok(())
            }
        }
    }
}

/// An action as the text shows it.
fn describe(action: &ToolArgs) -> String {
    match action {
        ToolArgs::Scale(args) => format!("scale {} to {} replicas", args.service, args.replicas),
        ToolArgs::SetMemoryLimit(args) => format!(
            "set the memory limit of {} to {} MiB",
            args.service, args.limit_mib
        ),
        ToolArgs::Rollback(args) => format!("roll back {}", args.service),
        other => other.tool().to_string(),
    }
}

/// The output of a tool that was allowed and ran.
fn output(response: &ToolResponse) -> Option<&str> {
    response
        .result
        .as_ref()
        .filter(|result| !result.is_error)
        .map(|result| result.output.as_str())
}

#[cfg(test)]
mod tests;
