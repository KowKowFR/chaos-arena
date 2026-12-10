//! An in-memory referee for tests.
//!
//! [`FakeReferee`] plays the referee's side of the agent API without HTTP,
//! cluster or database. A test scripts it (a round with a given fault, tool
//! outputs, budgets), hands its [`FakeClient`] to the agent loop or baseline
//! under test as a [`Referee`], then looks at what the fake received.
//!
//! ```
//! use agents::referee_client::fake::FakeReferee;
//! use agents::referee_client::{new_idempotency_key, Referee};
//! use common::agent_api::{LogsArgs, ToolArgs};
//! use common::{Attack, Diagnosis, DiagnosisOutcome, FaultKind, Phase, Service, Side, ToolName};
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() -> Result<(), agents::referee_client::RefereeError> {
//! let fake = FakeReferee::new();
//! let fault = Attack {
//!     kind: FaultKind::PacketLoss,
//!     target: Service::Notifier,
//!     intensity: Some(30),
//!     justification: "Scripted.".to_owned(),
//!     second: None,
//! };
//! let round = fake.start_round_with_fault(fault);
//! fake.set_tool_output(ToolName::Logs, "WARN timeout calling notifier (x14)");
//!
//! // What the Blue loop under test would do with the client it is given.
//! let blue = fake.client(Side::Blue);
//! let logs = ToolArgs::Logs(LogsArgs { service: Service::Tasks, pod: None, lines: Some(50), previous: false });
//! let seen = blue.call_tool(round, new_idempotency_key(), &logs.into()).await?;
//! let diagnosis = Diagnosis { service: Service::Notifier, kind: FaultKind::PacketLoss };
//! let graded = blue.submit_diagnosis(round, new_idempotency_key(), &diagnosis).await?;
//!
//! assert_eq!(seen.result.map(|result| result.output).as_deref(), Some("WARN timeout calling notifier (x14)"));
//! assert_eq!(graded.diagnosis().map(|graded| graded.outcome), Some(DiagnosisOutcome::Correct));
//! assert_eq!(fake.phase(), Some(Phase::Recovering));
//! assert_eq!(fake.budget(Side::Blue).calls.used, 2);
//! fake.assert_no_violations();
//! # Ok(())
//! # }
//! ```
//!
//! # What it enforces
//!
//! The fake follows `docs/agent-api.md`: sides and turns, the call budget,
//! the action limit, the diagnosis attempts, the bounds of `scale` and
//! `set_memory_limit`, the truncation of tool results, the catalogue checks
//! of an attack, idempotency keys and text sequence numbers. It answers what
//! the referee would answer, so a refusal comes back as a verdict and an
//! out-of-turn request as [`RefereeError::OutOfTurn`].
//!
//! On top of that it keeps a list of [`Violation`]s: the requests a correct
//! agent never sends, because it was told enough to know better (a call after
//! the budget, a fourth diagnosis, a Blue tool with Red's key, a request out
//! of turn). A test of an agent loop ends with
//! [`FakeReferee::assert_no_violations`], or asserts on
//! [`FakeReferee::violations`] when the misbehaviour is the point.
//!
//! What a model gets wrong is not a violation of the loop: an unknown tool,
//! malformed arguments or an argument out of bounds are refused and recorded
//! like any other call.
//!
//! # What it does not do
//!
//! It has no clock and no timeouts: a round changes phase when an agent's
//! request makes it (an accepted attack, a correct diagnosis) or when the
//! test says so ([`FakeReferee::set_phase`], [`FakeReferee::finish_round`]).
//! It scores nothing. Tool outputs are what the test scripted, not the state
//! of a simulated cluster.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use common::agent_api::{
    paths, side_to_move, AttackRefusalReason, AttackResponse, AttackVerdict, Budget, CurrentRound,
    Cursor, ErrorCode, IdempotencyKey, Player, Quota, RedBriefing, RoundStatus, TextAck, TextChunk,
    ToolArgs, ToolArgsError, ToolRequest, ToolResponse,
};
use common::{
    Attack, Diagnosis, DiagnosisOutcome, Fault, GradedDiagnosis, LlmUsage, Phase, RefusalReason,
    Round, RoundId, Score, Side, Timestamp, ToolCall, ToolCallId, ToolKind, ToolName, ToolResult,
    ToolVerdict, TournamentId, ANOTHER_FAULT_ACTIVE, REPAIR_REQUIRED,
};
use tokio::sync::Notify;
use tokio::time::Instant;
use uuid::Uuid;

use super::{Referee, RefereeError};

/// The rules the fake enforces, with the values of the roadmap as defaults.
///
/// A test changes a value to reach a limit sooner (a call budget of 3) or to
/// follow a referee configured otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    /// Tool calls Blue gets in a round. Default: 30.
    pub call_budget: u32,
    /// Observation calls Red gets in a round. Default: 12, the referee's.
    pub red_call_budget: u32,
    /// Actions Blue gets in a round. Default: 4.
    pub action_limit: u32,
    /// Diagnosis attempts Blue gets in a round. Default: 3.
    pub diagnosis_attempts: u32,
    /// Lowest number of replicas `scale` accepts. Default: 1.
    pub min_replicas: u32,
    /// Highest number of replicas `scale` accepts. Default: 5.
    pub max_replicas: u32,
    /// Highest limit `set_memory_limit` accepts, in MiB. Default: 1024
    /// (1 GiB).
    pub max_memory_limit_mib: u32,
    /// Length tool outputs are cut at, in characters. Default: 2,000.
    pub max_output_chars: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            call_budget: 30,
            red_call_budget: 12,
            action_limit: 4,
            diagnosis_attempts: 3,
            min_replicas: 1,
            max_replicas: 5,
            max_memory_limit_mib: 1024,
            max_output_chars: 2000,
        }
    }
}

/// What a scripted tool returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    /// The text handed to the agent, before truncation.
    pub output: String,
    /// Whether the tool was allowed but failed to run.
    pub is_error: bool,
}

impl ToolOutput {
    /// A tool that ran and returned `output`.
    #[must_use]
    pub fn ok(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            is_error: false,
        }
    }

    /// A tool that was allowed but failed to run, e.g. because Prometheus
    /// was unreachable; `message` describes the failure.
    #[must_use]
    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            output: message.into(),
            is_error: true,
        }
    }
}

impl From<&str> for ToolOutput {
    fn from(output: &str) -> Self {
        Self::ok(output)
    }
}

impl From<String> for ToolOutput {
    fn from(output: String) -> Self {
        Self::ok(output)
    }
}

/// A request as the fake received it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// The side of the key it came with; `None` for an unknown key.
    pub side: Option<Side>,
    /// The request.
    pub request: Request,
}

/// One request of the agent API, with everything the agent sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `GET /agents/rounds/current`
    CurrentRound {
        /// The `after` parameter.
        after: Option<Cursor>,
        /// The `wait_ms` parameter.
        wait: Duration,
    },
    /// `GET /agents/rounds/{id}/briefing`
    Briefing {
        /// The round of the path.
        round: RoundId,
    },
    /// `POST /agents/rounds/{id}/attack`
    Attack {
        /// The round of the path.
        round: RoundId,
        /// The idempotency key.
        key: IdempotencyKey,
        /// The body.
        attack: Attack,
    },
    /// `POST /agents/rounds/{id}/tools`
    Tool {
        /// The round of the path.
        round: RoundId,
        /// The idempotency key.
        key: IdempotencyKey,
        /// The body.
        request: ToolRequest,
    },
    /// `POST /agents/rounds/{id}/diagnosis`
    Diagnosis {
        /// The round of the path.
        round: RoundId,
        /// The idempotency key.
        key: IdempotencyKey,
        /// The body.
        diagnosis: Diagnosis,
    },
    /// `POST /agents/rounds/{id}/text`
    Text {
        /// The round of the path.
        round: RoundId,
        /// The body.
        chunk: TextChunk,
    },
    /// `POST /agents/usage`
    Usage {
        /// The idempotency key.
        key: IdempotencyKey,
        /// The body.
        usage: LlmUsage,
    },
}

/// A rule of the contract that a correct agent never breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rule {
    /// The request came with a key that belongs to neither side.
    UnknownKey,
    /// The request belongs to the other side: Red's briefing or attack with
    /// Blue's key, a diagnosis or a tool of the catalogue with Red's key, a
    /// usage record that names the other side.
    WrongSide,
    /// The request came while the referee was not waiting for that side.
    OutOfTurn,
    /// The side had already been told that the round is finished, and sent
    /// another request for it.
    AfterRoundFinished,
    /// A tool call after the call budget of the round was spent.
    CallBudget,
    /// An action after the action limit of the round was reached.
    ActionLimit,
    /// A diagnosis after the attempts of the round were used.
    DiagnosisAttempts,
    /// An idempotency key sent again with a different request.
    IdempotencyKeyReused,
    /// A request the referee cannot read: an empty text chunk, or a text
    /// sequence number of zero.
    InvalidRequest,
    /// A round id the referee never gave out.
    UnknownRound,
}

/// A request that broke a [`Rule`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The side of the key; `None` for an unknown key.
    pub side: Option<Side>,
    /// The rule that was broken.
    pub rule: Rule,
    /// The offending request.
    pub request: Request,
}

/// A scripted transport failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Loss {
    /// The request never reaches the referee.
    Request,
    /// The referee processes the request and its answer is lost.
    Response,
}

/// An error answer, with the rule the request broke if a correct agent
/// would not have sent it.
struct Rejection {
    code: ErrorCode,
    message: String,
    rule: Option<Rule>,
}

impl Rejection {
    fn new(code: ErrorCode, rule: Rule, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            rule: Some(rule),
        }
    }
}

/// The stored answer to an idempotency key.
#[derive(Clone)]
enum Reply {
    Tool(ToolResponse),
    Attack(AttackResponse),
    Usage,
}

/// Outputs scripted for one tool.
#[derive(Default)]
struct Script {
    /// Returned once each, in order, before the standing output.
    once: VecDeque<ToolOutput>,
    /// Returned every time the queue is empty.
    standing: Option<ToolOutput>,
}

/// What one side wrote in a round.
#[derive(Default)]
struct SideText {
    last_seq: u64,
    text: String,
}

/// A round and everything the fake holds about it.
struct RoundState {
    round: Round,
    phase_deadline: Option<Timestamp>,
    /// The answer sheet: scripted, or set by Red's accepted attack.
    attack: Option<Attack>,
    briefing: RedBriefing,
    /// Indexed by [`index`].
    budgets: [Budget; 2],
    calls: Vec<ToolCall>,
    results: Vec<ToolResult>,
    diagnoses: Vec<GradedDiagnosis>,
    /// Indexed by [`index`].
    texts: [SideText; 2],
    /// Whether each side has been answered `round_finished`; indexed by
    /// [`index`].
    told_finished: [bool; 2],
}

/// Position of a side in the per-side arrays.
const fn index(side: Side) -> usize {
    match side {
        Side::Red => 0,
        Side::Blue => 1,
    }
}

/// A fixed, recognisable id: `kind` in the upper half, a counter below.
fn fake_id(kind: u128, number: u128) -> Uuid {
    Uuid::from_u128((kind << 64) | number)
}

const TOURNAMENT: u128 = 0xFA4E_0000_0000_0001;
const ROUND: u128 = 0xFA4E_0000_0000_0002;
const CALL: u128 = 0xFA4E_0000_0000_0003;

/// The fake's clock until a test sets another: 2026-12-07T14:45:00Z.
fn default_now() -> Timestamp {
    Timestamp::UNIX_EPOCH + Duration::from_secs(1_796_654_700)
}

fn empty_briefing() -> RedBriefing {
    RedBriefing {
        catalogue: Vec::new(),
        cluster_state: String::new(),
        history: Vec::new(),
        pair_rules: Vec::new(),
    }
}

fn refused(reason: RefusalReason, message: impl Into<String>) -> ToolVerdict {
    ToolVerdict::Refused {
        reason,
        message: message.into(),
    }
}

/// The faults of the answer sheet that no earlier `correct` diagnosis
/// named, as the referee grades against them. Without an answer sheet there
/// is none.
fn active_faults(attack: Option<&Attack>, graded: &[GradedDiagnosis]) -> Vec<Fault> {
    let Some(attack) = attack else {
        return Vec::new();
    };
    attack
        .faults()
        .into_iter()
        .filter(|fault| {
            !graded.iter().any(|graded| {
                graded.outcome == DiagnosisOutcome::Correct
                    && graded.diagnosis.service == fault.target
                    && graded.diagnosis.kind == fault.kind
            })
        })
        .collect()
}

/// Compares a diagnosis with the faults still active, as the referee does:
/// `correct` when it names one, `partial` when its service or its kind is
/// that of one, `wrong` otherwise. With no fault, nothing can be right.
fn grade(active: &[Fault], diagnosis: Diagnosis) -> DiagnosisOutcome {
    let halves = |fault: &Fault| {
        (
            fault.target == diagnosis.service,
            fault.kind == diagnosis.kind,
        )
    };
    if active.iter().any(|fault| halves(fault) == (true, true)) {
        DiagnosisOutcome::Correct
    } else if active.iter().any(|fault| halves(fault) != (false, false)) {
        DiagnosisOutcome::Partial
    } else {
        DiagnosisOutcome::Wrong
    }
}

/// Checks an attack against the catalogue of the briefing.
fn judge_attack(briefing: &RedBriefing, attack: &Attack) -> AttackVerdict {
    let refuse = |reason, message: String| AttackVerdict::Refused { reason, message };
    let kind = attack.kind;

    let Some(entry) = briefing.entry(kind).filter(|entry| entry.available) else {
        return refuse(
            AttackRefusalReason::KindUnavailable,
            format!("`{kind}` cannot be chosen in this round"),
        );
    };
    if !entry.targets.contains(&attack.target) {
        return refuse(
            AttackRefusalReason::TargetNotAllowed,
            format!("`{kind}` cannot be applied to `{}`", attack.target),
        );
    }
    match (&entry.intensity, attack.intensity) {
        (None, None) => AttackVerdict::Accepted,
        (None, Some(_)) => refuse(
            AttackRefusalReason::InvalidIntensity,
            format!("`{kind}` takes no intensity"),
        ),
        (Some(_), None) => refuse(
            AttackRefusalReason::InvalidIntensity,
            format!("`{kind}` needs an intensity"),
        ),
        (Some(bounds), Some(intensity)) if bounds.contains(intensity) => AttackVerdict::Accepted,
        (Some(bounds), Some(_)) => refuse(
            AttackRefusalReason::OutOfBounds,
            format!(
                "intensity must be between {} and {} {}",
                bounds.min, bounds.max, bounds.unit
            ),
        ),
    }
}

/// Everything the fake knows, behind one lock.
struct State {
    rules: Rules,
    now: Timestamp,
    rounds: Vec<RoundState>,
    scripts: HashMap<ToolName, Script>,
    outcomes: VecDeque<DiagnosisOutcome>,
    losses: VecDeque<Loss>,
    requests: Vec<Recorded>,
    violations: Vec<Violation>,
    usages: Vec<LlmUsage>,
    /// The request each key was first used for, and the answer it got.
    replies: HashMap<(Side, IdempotencyKey), (String, Reply)>,
    calls_recorded: u128,
    /// Who plays each side, as the status tells it; Red first.
    players: [Option<Player>; 2],
    game_rules: Option<common::read_api::Rules>,
    defences: Option<common::read_api::Defences>,
}

impl State {
    fn new(rules: Rules) -> Self {
        Self {
            rules,
            now: default_now(),
            rounds: Vec::new(),
            scripts: HashMap::new(),
            outcomes: VecDeque::new(),
            losses: VecDeque::new(),
            requests: Vec::new(),
            violations: Vec::new(),
            usages: Vec::new(),
            replies: HashMap::new(),
            calls_recorded: 0,
            players: [None, None],
            game_rules: None,
            defences: None,
        }
    }

    fn start_round(
        &mut self,
        phase: Phase,
        attack: Option<Attack>,
        briefing: RedBriefing,
    ) -> RoundId {
        let number = u32::try_from(self.rounds.len() + 1).unwrap_or(u32::MAX);
        let id = RoundId(fake_id(ROUND, u128::from(number)));
        let blue = Budget {
            calls: Quota {
                used: 0,
                limit: self.rules.call_budget,
            },
            actions: Quota {
                used: 0,
                limit: self.rules.action_limit,
            },
            diagnoses: Quota {
                used: 0,
                limit: self.rules.diagnosis_attempts,
            },
        };
        let red = Budget {
            calls: Quota {
                used: 0,
                limit: self.rules.red_call_budget,
            },
            ..Budget::default()
        };

        self.rounds.push(RoundState {
            round: Round {
                id,
                tournament_id: TournamentId(fake_id(TOURNAMENT, 1)),
                number,
                phase,
                score: Score::default(),
                winner: None,
                opened_at: self.now,
                finished_at: None,
            },
            phase_deadline: None,
            attack,
            briefing,
            budgets: [red, blue],
            calls: Vec::new(),
            results: Vec::new(),
            diagnoses: Vec::new(),
            texts: [SideText::default(), SideText::default()],
            told_finished: [false, false],
        });
        id
    }

    fn set_phase(&mut self, phase: Phase) {
        let now = self.now;
        if let Some(current) = self.rounds.last_mut() {
            current.round.phase = phase;
            if phase == Phase::Finished {
                current.round.finished_at = Some(now);
                current.phase_deadline = None;
            }
        }
    }

    fn current(&self, side: Side) -> CurrentRound {
        let status = self.rounds.last().map(|current| RoundStatus {
            defences: match side {
                Side::Blue => self.defences,
                Side::Red => None,
            },
            round: current.round.clone(),
            phase_deadline: current.phase_deadline,
            budget: current.budgets[index(side)],
            player: self.players[index(side)].clone(),
            rules: self.game_rules,
        });
        let cursor = match &status {
            Some(status) => format!("{}:{}", status.round.id, status.round.phase),
            None => "idle".to_owned(),
        };
        CurrentRound {
            cursor: Cursor(cursor),
            side,
            now: self.now,
            status,
        }
    }

    fn round_mut(&mut self, id: RoundId) -> Result<&mut RoundState, Rejection> {
        self.rounds
            .iter_mut()
            .find(|state| state.round.id == id)
            .ok_or_else(|| {
                Rejection::new(
                    ErrorCode::RoundNotFound,
                    Rule::UnknownRound,
                    format!("round {id} does not exist"),
                )
            })
    }

    /// The stored answer to `key`, if this side already used it for the same
    /// request.
    fn replay(
        &self,
        side: Side,
        key: IdempotencyKey,
        fingerprint: &str,
    ) -> Result<Option<Reply>, Rejection> {
        match self.replies.get(&(side, key)) {
            None => Ok(None),
            Some((first, reply)) if first == fingerprint => Ok(Some(reply.clone())),
            Some(_) => Err(Rejection::new(
                ErrorCode::IdempotencyKeyReused,
                Rule::IdempotencyKeyReused,
                format!("idempotency key {key} was already used for a different request"),
            )),
        }
    }

    fn output_of(&mut self, tool: &ToolName) -> ToolOutput {
        let scripted = self
            .scripts
            .get_mut(tool)
            .and_then(|script| script.once.pop_front().or_else(|| script.standing.clone()));
        let mut output = scripted
            .unwrap_or_else(|| ToolOutput::ok(format!("(no output scripted for `{tool}`)")));
        output.output = output
            .output
            .chars()
            .take(self.rules.max_output_chars)
            .collect();
        output
    }

    fn briefing(&mut self, side: Side, round: RoundId) -> Result<RedBriefing, Rejection> {
        only(Side::Red, side, "the briefing")?;
        let state = self.round_mut(round)?;
        check_turn(state, side)?;
        Ok(state.briefing.clone())
    }

    fn attack(
        &mut self,
        side: Side,
        round: RoundId,
        key: IdempotencyKey,
        attack: &Attack,
    ) -> Result<AttackResponse, Rejection> {
        only(Side::Red, side, "the attack")?;
        self.round_mut(round)?;
        let fingerprint = fingerprint(&paths::attack(round), attack);
        if let Some(Reply::Attack(response)) = self.replay(side, key, &fingerprint)? {
            return Ok(response);
        }

        let state = self.round_mut(round)?;
        check_turn(state, side)?;
        let verdict = judge_attack(&state.briefing, attack);
        if verdict.is_accepted() {
            state.attack = Some(attack.clone());
            state.round.phase = Phase::InProgress;
        }

        let response = AttackResponse { verdict };
        self.replies
            .insert((side, key), (fingerprint, Reply::Attack(response.clone())));
        Ok(response)
    }

    /// A tool call, through the tools endpoint or the diagnosis endpoint.
    /// Returns the answer and the rule a refused call broke, if any.
    fn tool(
        &mut self,
        side: Side,
        round: RoundId,
        key: IdempotencyKey,
        fingerprint: String,
        request: &ToolRequest,
    ) -> Result<(ToolResponse, Option<Rule>), Rejection> {
        self.round_mut(round)?;
        if let Some(Reply::Tool(response)) = self.replay(side, key, &fingerprint)? {
            return Ok((response, None));
        }
        // Blue repairs in `recovering` when the referee leaves the faults.
        let repairing = side == Side::Blue
            && self.game_rules.is_some_and(|rules| !rules.referee_repairs)
            && self.round_mut(round)?.round.phase == Phase::Recovering;
        if !repairing {
            check_turn(self.round_mut(round)?, side)?;
        }
        let referee_repairs = self.game_rules.is_none_or(|rules| rules.referee_repairs);

        let before = self.round_mut(round)?.budgets[index(side)];
        let decision = decide(&self.rules, side, request, before);

        // What the call produces is taken from the scripts before the round
        // is borrowed again.
        let (verdict, broken, produced) = match decision {
            Decision::Refuse {
                reason,
                message,
                broken,
            } => (refused(reason, message), broken, None),
            Decision::Observe => {
                let output = self.output_of(&request.tool);
                (
                    ToolVerdict::Allowed,
                    None,
                    Some(Produced::Output(output, false)),
                )
            }
            Decision::Act => {
                let output = self.output_of(&request.tool);
                (
                    ToolVerdict::Allowed,
                    None,
                    Some(Produced::Output(output, true)),
                )
            }
            Decision::Grade(diagnosis) => {
                let scripted = self.outcomes.pop_front();
                (
                    ToolVerdict::Allowed,
                    None,
                    Some(Produced::Grade(diagnosis, scripted)),
                )
            }
        };

        self.calls_recorded += 1;
        let id = ToolCallId(fake_id(CALL, self.calls_recorded));
        let state = self.round_mut(round)?;
        let budget = &mut state.budgets[index(side)];
        if !before.calls.is_exhausted() {
            budget.calls.used += 1;
        }

        let result = match produced {
            None => None,
            Some(Produced::Output(output, is_action)) => {
                if is_action {
                    budget.actions.used += 1;
                }
                Some(ToolResult {
                    call_id: id,
                    output: output.output,
                    is_error: output.is_error,
                    diagnosis: None,
                })
            }
            Some(Produced::Grade(diagnosis, scripted)) => {
                let active = active_faults(state.attack.as_ref(), &state.diagnoses);
                let outcome = scripted.unwrap_or_else(|| grade(&active, diagnosis));
                let fault_left = outcome == DiagnosisOutcome::Correct && active.len() > 1;
                budget.diagnoses.used += 1;
                let graded = GradedDiagnosis {
                    diagnosis,
                    outcome,
                    attempt: u8::try_from(budget.diagnoses.used).unwrap_or(u8::MAX),
                    attempts_left: u8::try_from(budget.diagnoses.remaining()).unwrap_or(u8::MAX),
                };
                state.diagnoses.push(graded);
                if outcome == DiagnosisOutcome::Correct && !fault_left {
                    state.round.phase = Phase::Recovering;
                }
                let mut output = format!("{outcome}: {} attempt(s) left", graded.attempts_left);
                if fault_left {
                    output.push_str(&format!("; {ANOTHER_FAULT_ACTIVE}"));
                } else if outcome == DiagnosisOutcome::Correct && !referee_repairs {
                    output.push_str(&format!("; {REPAIR_REQUIRED}"));
                }
                Some(ToolResult {
                    call_id: id,
                    output,
                    is_error: false,
                    diagnosis: Some(graded),
                })
            }
        };

        let call = ToolCall {
            id,
            side,
            tool: request.tool.clone(),
            args: request.args.clone(),
            verdict,
        };
        state.calls.push(call.clone());
        state.results.extend(result.clone());
        let response = ToolResponse {
            call,
            result,
            budget: state.budgets[index(side)],
        };

        self.replies
            .insert((side, key), (fingerprint, Reply::Tool(response.clone())));
        Ok((response, broken))
    }

    fn diagnosis(
        &mut self,
        side: Side,
        round: RoundId,
        key: IdempotencyKey,
        diagnosis: Diagnosis,
    ) -> Result<(ToolResponse, Option<Rule>), Rejection> {
        only(Side::Blue, side, "the diagnosis")?;
        let fingerprint = fingerprint(&paths::diagnosis(round), &diagnosis);
        let request = ToolRequest::from(ToolArgs::Declare(diagnosis));
        self.tool(side, round, key, fingerprint, &request)
    }

    fn text(
        &mut self,
        side: Side,
        round: RoundId,
        chunk: &TextChunk,
    ) -> Result<TextAck, Rejection> {
        if chunk.seq == 0 || chunk.text.is_empty() {
            return Err(Rejection::new(
                ErrorCode::InvalidRequest,
                Rule::InvalidRequest,
                "a text chunk needs a sequence number from 1 and a text that is not empty",
            ));
        }
        let state = self.round_mut(round)?;
        if state.round.phase == Phase::Finished {
            return Err(finished(state, side));
        }

        let text = &mut state.texts[index(side)];
        if chunk.seq > text.last_seq {
            text.text.push_str(&chunk.text);
            text.last_seq = chunk.seq;
        }
        Ok(TextAck {
            last_seq: text.last_seq,
        })
    }

    fn usage(
        &mut self,
        side: Side,
        key: IdempotencyKey,
        usage: &LlmUsage,
    ) -> Result<(), Rejection> {
        if usage.side != side {
            return Err(Rejection::new(
                ErrorCode::WrongSide,
                Rule::WrongSide,
                format!("the usage record names {}, the key is {side}'s", usage.side),
            ));
        }
        self.round_mut(usage.round_id)?;
        let fingerprint = fingerprint(paths::USAGE, usage);
        if self.replay(side, key, &fingerprint)?.is_some() {
            return Ok(());
        }

        self.usages.push(usage.clone());
        self.replies
            .insert((side, key), (fingerprint, Reply::Usage));
        Ok(())
    }
}

/// What the referee decides about a tool call before running anything.
enum Decision {
    Refuse {
        reason: RefusalReason,
        message: String,
        /// The rule a correct agent would not have broken, if any.
        broken: Option<Rule>,
    },
    /// Run an observation tool.
    Observe,
    /// Run an action tool.
    Act,
    /// Grade a diagnosis.
    Grade(Diagnosis),
}

/// What an allowed tool call produces.
enum Produced {
    /// A scripted output, and whether the tool was an action.
    Output(ToolOutput, bool),
    /// A diagnosis to grade, with the outcome the test scripted for it.
    Grade(Diagnosis, Option<DiagnosisOutcome>),
}

/// The guardrails, in the order of the contract: call budget, allow-list of
/// the side, shape of the arguments, bounds, then the limit of the kind of
/// tool.
fn decide(rules: &Rules, side: Side, request: &ToolRequest, budget: Budget) -> Decision {
    let tool = &request.tool;
    let refuse = |reason, message: String, broken| Decision::Refuse {
        reason,
        message,
        broken,
    };

    if budget.calls.is_exhausted() {
        return refuse(
            RefusalReason::CallBudgetExhausted,
            format!(
                "the {} tool calls of the round are used",
                budget.calls.limit
            ),
            Some(Rule::CallBudget),
        );
    }
    if side == Side::Red && tool.kind() != Some(ToolKind::Observation) {
        // Red has the observation tools only. Asking for an action or a
        // `declare` is asking for a Blue tool with Red's key; any other name
        // is a model's invention.
        return refuse(
            RefusalReason::ToolNotAllowed,
            format!("`{tool}` is not a red tool"),
            tool.kind().map(|_| Rule::WrongSide),
        );
    }

    let args = match request.parse_args() {
        Ok(args) => args,
        Err(ToolArgsError::UnknownTool { .. }) => {
            return refuse(
                RefusalReason::ToolNotAllowed,
                format!("`{tool}` is not a Blue tool"),
                None,
            );
        }
        Err(ToolArgsError::Invalid { message, .. }) => {
            return refuse(RefusalReason::InvalidArguments, message, None);
        }
    };

    match &args {
        ToolArgs::Scale(scale)
            if !(rules.min_replicas..=rules.max_replicas).contains(&scale.replicas) =>
        {
            return refuse(
                RefusalReason::OutOfBounds,
                format!(
                    "replicas must be between {} and {}",
                    rules.min_replicas, rules.max_replicas
                ),
                None,
            );
        }
        ToolArgs::SetMemoryLimit(memory)
            if !(1..=rules.max_memory_limit_mib).contains(&memory.limit_mib) =>
        {
            return refuse(
                RefusalReason::OutOfBounds,
                format!(
                    "limit_mib must be between 1 and {}",
                    rules.max_memory_limit_mib
                ),
                None,
            );
        }
        _ => {}
    }

    match (args, tool.kind()) {
        (ToolArgs::Declare(_), _) if budget.diagnoses.is_exhausted() => refuse(
            RefusalReason::AttemptsExhausted,
            format!(
                "the {} diagnosis attempts of the round are used",
                budget.diagnoses.limit
            ),
            Some(Rule::DiagnosisAttempts),
        ),
        (ToolArgs::Declare(diagnosis), _) => Decision::Grade(diagnosis),
        (_, Some(ToolKind::Action)) if budget.actions.is_exhausted() => refuse(
            RefusalReason::ActionLimitReached,
            format!("the {} actions of the round are used", budget.actions.limit),
            Some(Rule::ActionLimit),
        ),
        (_, Some(ToolKind::Action)) => Decision::Act,
        _ => Decision::Observe,
    }
}

/// Refuses an endpoint that belongs to `expected` when `side` is the other.
fn only(expected: Side, side: Side, what: &str) -> Result<(), Rejection> {
    if side == expected {
        return Ok(());
    }
    Err(Rejection::new(
        ErrorCode::WrongSide,
        Rule::WrongSide,
        format!("{what} belongs to {expected}"),
    ))
}

/// Refuses a request sent while the referee is not waiting for `side`.
fn check_turn(state: &mut RoundState, side: Side) -> Result<(), Rejection> {
    let phase = state.round.phase;
    if phase == Phase::Finished {
        return Err(finished(state, side));
    }
    if side_to_move(phase) != Some(side) {
        return Err(Rejection::new(
            ErrorCode::WrongPhase,
            Rule::OutOfTurn,
            format!("the round is in phase `{phase}`: it is not {side}'s turn"),
        ));
    }
    Ok(())
}

/// The answer to a request for a finished round. Being told once is how an
/// agent learns that the round ended; asking again breaks a rule.
fn finished(state: &mut RoundState, side: Side) -> Rejection {
    let already_told = std::mem::replace(&mut state.told_finished[index(side)], true);
    Rejection {
        code: ErrorCode::RoundFinished,
        message: format!("round {} is finished", state.round.number),
        rule: already_told.then_some(Rule::AfterRoundFinished),
    }
}

/// What identifies a request for the idempotency check: its path and body.
fn fingerprint<B: serde::Serialize>(path: &str, body: &B) -> String {
    format!("{path} {}", serde_json::to_string(body).unwrap_or_default())
}

fn transport(message: &str) -> RefereeError {
    RefereeError::Transport {
        source: message.into(),
        attempts: 1,
    }
}

struct Shared {
    state: Mutex<State>,
    /// Wakes the held `current_round` requests when anything changes.
    changed: Notify,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// An in-memory referee. See the [module documentation](self).
///
/// Cheap to clone: clones are the same referee.
#[derive(Clone)]
pub struct FakeReferee {
    shared: Arc<Shared>,
}

impl fmt::Debug for FakeReferee {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeReferee").finish_non_exhaustive()
    }
}

impl Default for FakeReferee {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeReferee {
    /// A referee with the default [`Rules`] and no round yet.
    #[must_use]
    pub fn new() -> Self {
        Self::with_rules(Rules::default())
    }

    /// A referee with these rules and no round yet.
    #[must_use]
    pub fn with_rules(rules: Rules) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State::new(rules)),
                changed: Notify::new(),
            }),
        }
    }

    /// The client of one side: what the agent under test is given, as if it
    /// held that side's key.
    #[must_use]
    pub fn client(&self, side: Side) -> FakeClient {
        FakeClient {
            shared: Arc::clone(&self.shared),
            side: Some(side),
        }
    }

    /// A client whose key belongs to neither side: every request is answered
    /// `unauthorized`.
    #[must_use]
    pub fn client_with_unknown_key(&self) -> FakeClient {
        FakeClient {
            shared: Arc::clone(&self.shared),
            side: None,
        }
    }

    /// Runs `change` on the state and wakes the held requests.
    fn script<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let value = change(&mut self.shared.lock());
        self.shared.changed.notify_waiters();
        value
    }

    fn read<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&self.shared.lock())
    }

    // Scripting.

    /// Opens a new round in phase `open`: nobody's turn yet. It becomes the
    /// current round, with fresh budgets.
    pub fn open_round(&self) -> RoundId {
        self.script(|state| state.start_round(Phase::Open, None, empty_briefing()))
    }

    /// Opens a new round that waits for Red's attack (phase `attack`), with
    /// the briefing Red will read. The attack is checked against the
    /// catalogue of that briefing.
    pub fn start_round_awaiting_attack(&self, briefing: RedBriefing) -> RoundId {
        self.script(|state| state.start_round(Phase::Attack, None, briefing))
    }

    /// Opens a new round whose fault is already active (phase
    /// `in_progress`): the scenario of a Blue test. `fault` is the answer
    /// sheet Blue's diagnoses are graded against.
    pub fn start_round_with_fault(&self, fault: Attack) -> RoundId {
        self.script(|state| state.start_round(Phase::InProgress, Some(fault), empty_briefing()))
    }

    /// Moves the current round to `phase`, as a transition or a timeout of
    /// the referee would.
    pub fn set_phase(&self, phase: Phase) {
        self.script(|state| state.set_phase(phase));
    }

    /// Ends the current round, as its last transition or a timeout would.
    /// Agents find out through their next request.
    pub fn finish_round(&self) {
        self.set_phase(Phase::Finished);
    }

    /// Replaces the briefing of the current round.
    pub fn set_briefing(&self, briefing: RedBriefing) {
        self.script(|state| {
            if let Some(current) = state.rounds.last_mut() {
                current.briefing = briefing;
            }
        });
    }

    /// Sets the deadline the current round reports for its phase. The fake
    /// reports none until a test sets one, and never acts on it.
    pub fn set_phase_deadline(&self, deadline: Option<Timestamp>) {
        self.script(|state| {
            if let Some(current) = state.rounds.last_mut() {
                current.phase_deadline = deadline;
            }
        });
    }

    /// Sets who plays `side`, as the status of the round tells that side
    /// only: the player of the tournament, from now on, the current round
    /// included. `None`, the default, is a referee that names no player.
    pub fn set_player(&self, side: Side, player: Option<Player>) {
        self.script(|state| state.players[index(side)] = player);
    }

    /// Sets the rules the status of the round tells both sides. `None`, the
    /// default, is a referee that does not tell.
    pub fn set_rules(&self, rules: Option<common::read_api::Rules>) {
        self.script(|state| state.game_rules = rules);
    }

    /// Sets the preventive defences the status of the round tells Blue.
    pub fn set_defences(&self, defences: Option<common::read_api::Defences>) {
        self.script(|state| state.defences = defences);
    }

    /// Sets the referee's clock: the `now` of its answers and the opening
    /// time of the rounds started afterwards. It starts at
    /// 2026-12-07T14:45:00Z and only moves when a test moves it.
    pub fn set_now(&self, now: Timestamp) {
        self.script(|state| state.now = now);
    }

    /// Sets what `tool` returns every time it is allowed, once the outputs
    /// queued with [`push_tool_output`](Self::push_tool_output) are used up.
    /// A `&str` or a `String` is an output of a tool that ran; see
    /// [`ToolOutput::failed`] for one that did not.
    pub fn set_tool_output(&self, tool: ToolName, output: impl Into<ToolOutput>) {
        let output = output.into();
        self.script(|state| state.scripts.entry(tool).or_default().standing = Some(output));
    }

    /// Queues what `tool` returns the next time it is allowed. Queued
    /// outputs are returned once each, in order.
    pub fn push_tool_output(&self, tool: ToolName, output: impl Into<ToolOutput>) {
        let output = output.into();
        self.script(|state| {
            state
                .scripts
                .entry(tool)
                .or_default()
                .once
                .push_back(output)
        });
    }

    /// Queues the grade of the next diagnosis, instead of the comparison with
    /// the fault of the round.
    pub fn push_diagnosis_outcome(&self, outcome: DiagnosisOutcome) {
        self.script(|state| state.outcomes.push_back(outcome));
    }

    /// Makes the next request fail before it reaches the referee: the agent
    /// gets a transport error and nothing happened.
    pub fn lose_next_request(&self) {
        self.script(|state| state.losses.push_back(Loss::Request));
    }

    /// Makes the next request succeed on the referee's side and its answer
    /// get lost: the agent gets a transport error although everything
    /// happened. Sending the request again with the same idempotency key
    /// returns the lost answer.
    pub fn lose_next_response(&self) {
        self.script(|state| state.losses.push_back(Loss::Response));
    }

    // Inspection. Round data is that of the current round.

    /// Every request received, in order, whatever its answer.
    #[must_use]
    pub fn requests(&self) -> Vec<Recorded> {
        self.read(|state| state.requests.clone())
    }

    /// The requests that broke a rule a correct agent never breaks.
    #[must_use]
    pub fn violations(&self) -> Vec<Violation> {
        self.read(|state| state.violations.clone())
    }

    /// Panics when a request broke a rule, listing the violations.
    ///
    /// # Panics
    ///
    /// When [`violations`](Self::violations) is not empty.
    pub fn assert_no_violations(&self) {
        let violations = self.violations();
        assert!(
            violations.is_empty(),
            "the agent broke the rules of the referee: {violations:#?}"
        );
    }

    /// The current round, if one was started.
    #[must_use]
    pub fn round(&self) -> Option<Round> {
        self.read(|state| state.rounds.last().map(|current| current.round.clone()))
    }

    /// The phase of the current round.
    #[must_use]
    pub fn phase(&self) -> Option<Phase> {
        self.round().map(|round| round.phase)
    }

    /// The fault of the current round: the one scripted, or the attack Red
    /// got accepted.
    #[must_use]
    pub fn attack(&self) -> Option<Attack> {
        self.read(|state| {
            state
                .rounds
                .last()
                .and_then(|current| current.attack.clone())
        })
    }

    /// The budget of `side` in the current round; all zeros before the first
    /// round.
    #[must_use]
    pub fn budget(&self, side: Side) -> Budget {
        self.read(|state| {
            state
                .rounds
                .last()
                .map(|current| current.budgets[index(side)])
                .unwrap_or_default()
        })
    }

    /// The tool calls the referee ruled on in the current round, refused
    /// ones included, in order. A diagnosis is a `declare` call.
    #[must_use]
    pub fn tool_calls(&self) -> Vec<ToolCall> {
        self.read(|state| {
            state
                .rounds
                .last()
                .map(|current| current.calls.clone())
                .unwrap_or_default()
        })
    }

    /// The results of the allowed tool calls of the current round.
    #[must_use]
    pub fn tool_results(&self) -> Vec<ToolResult> {
        self.read(|state| {
            state
                .rounds
                .last()
                .map(|current| current.results.clone())
                .unwrap_or_default()
        })
    }

    /// The graded diagnoses of the current round, in order.
    #[must_use]
    pub fn diagnoses(&self) -> Vec<GradedDiagnosis> {
        self.read(|state| {
            state
                .rounds
                .last()
                .map(|current| current.diagnoses.clone())
                .unwrap_or_default()
        })
    }

    /// The reasoning text accepted from `side` in the current round.
    #[must_use]
    pub fn text(&self, side: Side) -> String {
        self.read(|state| {
            state
                .rounds
                .last()
                .map(|current| current.texts[index(side)].text.clone())
                .unwrap_or_default()
        })
    }

    /// The usage records stored, one per model call, over every round.
    #[must_use]
    pub fn usages(&self) -> Vec<LlmUsage> {
        self.read(|state| state.usages.clone())
    }
}

/// The [`Referee`] of one side of a [`FakeReferee`].
///
/// Cheap to clone: clones talk to the same referee as the same side.
#[derive(Clone)]
pub struct FakeClient {
    shared: Arc<Shared>,
    /// `None` for a key that belongs to neither side.
    side: Option<Side>,
}

impl fmt::Debug for FakeClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeClient")
            .field("side", &self.side)
            .finish_non_exhaustive()
    }
}

impl FakeClient {
    /// Receives a request: applies a scripted loss, records the request,
    /// checks the key, lets `answer` serve it and records what it broke.
    fn serve<T>(
        &self,
        request: Request,
        answer: impl FnOnce(&mut State, Side) -> Result<(T, Option<Rule>), Rejection>,
    ) -> Result<T, RefereeError> {
        let mut state = self.shared.lock();

        let loss = state.losses.pop_front();
        if loss == Some(Loss::Request) {
            return Err(transport("the request was lost (scripted)"));
        }
        state.requests.push(Recorded {
            side: self.side,
            request: request.clone(),
        });

        let outcome = match self.side {
            Some(side) => answer(&mut state, side),
            None => Err(Rejection::new(
                ErrorCode::Unauthorized,
                Rule::UnknownKey,
                "the key belongs to neither side",
            )),
        };
        let (result, broken) = match outcome {
            Ok((value, broken)) => (Ok(value), broken),
            Err(rejection) => (
                Err(RefereeError::from_code(rejection.code, rejection.message)),
                rejection.rule,
            ),
        };
        if let Some(rule) = broken {
            state.violations.push(Violation {
                side: self.side,
                rule,
                request,
            });
        }
        drop(state);
        self.shared.changed.notify_waiters();

        match (result, loss) {
            (Ok(_), Some(Loss::Response)) => Err(transport("the response was lost (scripted)")),
            (result, _) => result,
        }
    }
}

#[async_trait]
impl Referee for FakeClient {
    async fn current_round(
        &self,
        after: Option<&Cursor>,
        wait: Duration,
    ) -> Result<CurrentRound, RefereeError> {
        let request = Request::CurrentRound {
            after: after.cloned(),
            wait,
        };
        let first = self.serve(request, |state, side| Ok((state.current(side), None)))?;
        let (Some(after), side) = (after, first.side) else {
            return Ok(first);
        };

        let deadline = Instant::now().checked_add(wait);
        loop {
            let changed = self.shared.changed.notified();
            tokio::pin!(changed);
            // Registered before the state is read, so that a change between
            // the read and the wait is not missed.
            changed.as_mut().enable();

            let current = self.shared.lock().current(side);
            if &current.cursor != after {
                return Ok(current);
            }
            match deadline {
                Some(deadline) => {
                    if tokio::time::timeout_at(deadline, changed).await.is_err() {
                        return Ok(self.shared.lock().current(side));
                    }
                }
                None => changed.await,
            }
        }
    }

    async fn briefing(&self, round: RoundId) -> Result<RedBriefing, RefereeError> {
        self.serve(Request::Briefing { round }, |state, side| {
            state.briefing(side, round).map(|briefing| (briefing, None))
        })
    }

    async fn submit_attack(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        attack: &Attack,
    ) -> Result<AttackResponse, RefereeError> {
        let request = Request::Attack {
            round,
            key,
            attack: attack.clone(),
        };
        self.serve(request, |state, side| {
            state
                .attack(side, round, key, attack)
                .map(|response| (response, None))
        })
    }

    async fn call_tool(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        request: &ToolRequest,
    ) -> Result<ToolResponse, RefereeError> {
        let recorded = Request::Tool {
            round,
            key,
            request: request.clone(),
        };
        self.serve(recorded, |state, side| {
            let fingerprint = fingerprint(&paths::tools(round), request);
            state.tool(side, round, key, fingerprint, request)
        })
    }

    async fn submit_diagnosis(
        &self,
        round: RoundId,
        key: IdempotencyKey,
        diagnosis: &Diagnosis,
    ) -> Result<ToolResponse, RefereeError> {
        let request = Request::Diagnosis {
            round,
            key,
            diagnosis: *diagnosis,
        };
        self.serve(request, |state, side| {
            state.diagnosis(side, round, key, *diagnosis)
        })
    }

    async fn send_text(&self, round: RoundId, chunk: &TextChunk) -> Result<TextAck, RefereeError> {
        let request = Request::Text {
            round,
            chunk: chunk.clone(),
        };
        self.serve(request, |state, side| {
            state.text(side, round, chunk).map(|ack| (ack, None))
        })
    }

    async fn report_usage(
        &self,
        key: IdempotencyKey,
        usage: &LlmUsage,
    ) -> Result<(), RefereeError> {
        let request = Request::Usage {
            key,
            usage: usage.clone(),
        };
        self.serve(request, |state, side| {
            state.usage(side, key, usage).map(|()| ((), None))
        })
    }
}

#[cfg(test)]
mod tests {
    use common::agent_api::{
        CatalogueEntry, IntensityBounds, LogsArgs, PodsArgs, RestartArgs, ScaleArgs,
        SetMemoryLimitArgs,
    };
    use common::{FaultKind, Service};
    use serde_json::json;

    use super::*;
    use crate::referee_client::new_idempotency_key as key;

    fn fault() -> Attack {
        Attack {
            kind: FaultKind::PacketLoss,
            target: Service::Notifier,
            intensity: Some(30),
            justification: "Scripted.".to_owned(),
            second: None,
        }
    }

    fn briefing() -> RedBriefing {
        RedBriefing {
            catalogue: vec![
                CatalogueEntry {
                    kind: FaultKind::NetworkLatency,
                    targets: vec![Service::Tasks, Service::Notifier],
                    intensity: Some(IntensityBounds {
                        unit: "ms".to_owned(),
                        min: 100,
                        max: 2000,
                    }),
                    available: true,
                    combinable: false,
                },
                CatalogueEntry {
                    kind: FaultKind::ScaleToZero,
                    targets: Service::ALL.to_vec(),
                    intensity: None,
                    available: true,
                    combinable: false,
                },
                CatalogueEntry {
                    kind: FaultKind::PodKill,
                    targets: Service::ALL.to_vec(),
                    intensity: None,
                    available: false,
                    combinable: false,
                },
            ],
            cluster_state: "all pods ready".to_owned(),
            history: Vec::new(),
            pair_rules: Vec::new(),
        }
    }

    fn latency(target: Service, intensity: Option<u32>) -> Attack {
        Attack {
            kind: FaultKind::NetworkLatency,
            target,
            intensity,
            justification: "Scripted.".to_owned(),
            second: None,
        }
    }

    fn pods() -> ToolRequest {
        ToolArgs::Pods(PodsArgs { service: None }).into()
    }

    fn restart() -> ToolRequest {
        ToolArgs::Restart(RestartArgs {
            service: Service::Tasks,
        })
        .into()
    }

    fn raw(tool: &str, args: serde_json::Value) -> ToolRequest {
        ToolRequest::new(tool, args.as_object().cloned().unwrap())
    }

    fn diagnosis(service: Service, kind: FaultKind) -> Diagnosis {
        Diagnosis { service, kind }
    }

    fn usage(round: RoundId, side: Side) -> LlmUsage {
        LlmUsage {
            round_id: round,
            side,
            model: "claude-opus-5-5".to_owned(),
            input_tokens: 3120,
            output_tokens: 240,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 1800,
            duration_ms: 2150,
            cost_micro_usd: 17640,
        }
    }

    fn chunk(seq: u64, text: &str) -> TextChunk {
        TextChunk {
            seq,
            text: text.to_owned(),
        }
    }

    /// A round with an active fault and the Blue client.
    fn blue_round(rules: Rules) -> (FakeReferee, FakeClient, RoundId) {
        let fake = FakeReferee::with_rules(rules);
        let round = fake.start_round_with_fault(fault());
        let blue = fake.client(Side::Blue);
        (fake, blue, round)
    }

    /// A round waiting for Red's attack and the Red client.
    fn red_round() -> (FakeReferee, FakeClient, RoundId) {
        let fake = FakeReferee::new();
        let round = fake.start_round_awaiting_attack(briefing());
        let red = fake.client(Side::Red);
        (fake, red, round)
    }

    fn reason(response: &ToolResponse) -> Option<RefusalReason> {
        response.refusal().map(|(reason, _)| reason)
    }

    fn rules_broken(fake: &FakeReferee) -> Vec<Rule> {
        fake.violations().iter().map(|broken| broken.rule).collect()
    }

    fn code(error: &RefereeError) -> Option<ErrorCode> {
        error.code().cloned()
    }

    #[test]
    fn default_rules_are_the_values_of_the_roadmap() {
        assert_eq!(
            Rules::default(),
            Rules {
                call_budget: 30,
                red_call_budget: 12,
                action_limit: 4,
                diagnosis_attempts: 3,
                min_replicas: 1,
                max_replicas: 5,
                max_memory_limit_mib: 1024,
                max_output_chars: 2000,
            }
        );
    }

    #[test]
    fn the_clock_starts_at_a_fixed_instant() {
        let expected: Timestamp = "2026-12-07T14:45:00Z".parse().unwrap();

        assert_eq!(default_now(), expected);
    }

    #[tokio::test]
    async fn before_the_first_round_there_is_nothing_to_play() {
        let fake = FakeReferee::new();

        let current = fake
            .client(Side::Red)
            .current_round(None, Duration::ZERO)
            .await
            .unwrap();

        assert_eq!(current.cursor, Cursor("idle".to_owned()));
        assert_eq!(current.side, Side::Red);
        assert_eq!(current.status, None);
        assert_eq!(fake.round(), None);
        assert_eq!(fake.phase(), None);
        assert_eq!(fake.budget(Side::Blue), Budget::default());
        assert!(fake.tool_calls().is_empty() && fake.text(Side::Blue).is_empty());
    }

    #[tokio::test]
    async fn each_side_sees_the_round_with_its_own_budget() {
        let (fake, blue, round) = blue_round(Rules::default());
        let deadline: Timestamp = "2026-12-07T14:50:00Z".parse().unwrap();
        fake.set_phase_deadline(Some(deadline));

        let seen_by_blue = blue.current_round(None, Duration::ZERO).await.unwrap();
        let seen_by_red = fake
            .client(Side::Red)
            .current_round(None, Duration::ZERO)
            .await
            .unwrap();

        let status = seen_by_blue.status.clone().unwrap();
        assert_eq!(status.round.id, round);
        assert_eq!(status.round.number, 1);
        assert_eq!(status.round.phase, Phase::InProgress);
        assert_eq!(status.round.opened_at, default_now());
        assert_eq!(status.phase_deadline, Some(deadline));
        assert_eq!(
            status.budget,
            Budget {
                calls: Quota { used: 0, limit: 30 },
                actions: Quota { used: 0, limit: 4 },
                diagnoses: Quota { used: 0, limit: 3 },
            }
        );
        assert_eq!(seen_by_blue.now, default_now());
        assert!(seen_by_blue.is_my_turn());

        assert_eq!(seen_by_red.cursor, seen_by_blue.cursor);
        assert_eq!(seen_by_red.side, Side::Red);
        assert!(!seen_by_red.is_my_turn());
        assert_eq!(
            seen_by_red.status.unwrap().budget,
            Budget {
                calls: Quota { used: 0, limit: 12 },
                actions: Quota::default(),
                diagnoses: Quota::default(),
            }
        );
    }

    #[tokio::test]
    async fn the_clock_moves_only_when_a_test_moves_it() {
        let fake = FakeReferee::new();
        let later: Timestamp = "2026-12-07T15:00:00Z".parse().unwrap();

        fake.set_now(later);
        fake.start_round_with_fault(fault());
        let current = fake
            .client(Side::Blue)
            .current_round(None, Duration::ZERO)
            .await
            .unwrap();

        assert_eq!(current.now, later);
        assert_eq!(current.status.unwrap().round.opened_at, later);
    }

    #[tokio::test(start_paused = true)]
    async fn a_held_request_returns_when_the_phase_changes() {
        let (fake, blue, _) = blue_round(Rules::default());
        let seen = blue.current_round(None, Duration::ZERO).await.unwrap();

        let waiter = blue.clone();
        let cursor = seen.cursor.clone();
        let started = Instant::now();
        let held = tokio::spawn(async move {
            waiter
                .current_round(Some(&cursor), Duration::from_secs(25))
                .await
                .unwrap()
        });
        tokio::time::sleep(Duration::from_secs(7)).await;
        assert!(!held.is_finished());
        fake.finish_round();
        let current = held.await.unwrap();

        assert_eq!(started.elapsed(), Duration::from_secs(7));
        assert_eq!(current.phase(), Some(Phase::Finished));
        assert_ne!(current.cursor, seen.cursor);
        let status = current.status.unwrap();
        assert_eq!(status.round.finished_at, Some(default_now()));
        assert_eq!(status.phase_deadline, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_held_request_returns_the_same_state_when_the_wait_is_over() {
        let (_fake, blue, _) = blue_round(Rules::default());
        let seen = blue.current_round(None, Duration::ZERO).await.unwrap();

        let started = Instant::now();
        let current = blue
            .current_round(Some(&seen.cursor), Duration::from_secs(25))
            .await
            .unwrap();

        assert_eq!(started.elapsed(), Duration::from_secs(25));
        assert_eq!(current, seen);
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_with_an_outdated_cursor_is_not_held() {
        let (_fake, blue, _) = blue_round(Rules::default());
        let outdated = Cursor("idle".to_owned());

        let started = Instant::now();
        let current = blue
            .current_round(Some(&outdated), Duration::from_secs(25))
            .await
            .unwrap();

        assert_eq!(started.elapsed(), Duration::ZERO);
        assert_eq!(current.phase(), Some(Phase::InProgress));
    }

    #[tokio::test]
    async fn an_allowed_tool_returns_its_scripted_output_and_spends_a_call() {
        let (fake, blue, round) = blue_round(Rules::default());
        fake.set_tool_output(ToolName::Pods, "tasks-1 Running");
        fake.push_tool_output(ToolName::Pods, "tasks-1 CrashLoopBackOff");

        let first = blue.call_tool(round, key(), &pods()).await.unwrap();
        let second = blue.call_tool(round, key(), &pods()).await.unwrap();
        let third = blue.call_tool(round, key(), &pods()).await.unwrap();

        let outputs: Vec<String> = [&first, &second, &third]
            .iter()
            .map(|response| response.result.clone().unwrap().output)
            .collect();
        assert_eq!(
            outputs,
            [
                "tasks-1 CrashLoopBackOff",
                "tasks-1 Running",
                "tasks-1 Running"
            ]
        );
        assert!(first.is_allowed());
        assert_eq!(first.call.side, Side::Blue);
        assert_eq!(first.call.tool, ToolName::Pods);
        assert_eq!(first.result.as_ref().unwrap().call_id, first.call.id);
        assert_ne!(first.call.id, second.call.id);
        assert_eq!(first.budget.calls, Quota { used: 1, limit: 30 });
        assert_eq!(third.budget.calls, Quota { used: 3, limit: 30 });
        assert_eq!(third.budget.actions.used, 0);

        assert_eq!(
            fake.tool_calls(),
            [first.call, second.call, third.call.clone()]
        );
        assert_eq!(fake.tool_results().len(), 3);
        assert_eq!(fake.budget(Side::Blue), third.budget);
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn a_tool_without_a_script_says_so() {
        let (_fake, blue, round) = blue_round(Rules::default());

        let response = blue.call_tool(round, key(), &pods()).await.unwrap();

        assert_eq!(
            response.result.unwrap().output,
            "(no output scripted for `pods`)"
        );
    }

    #[tokio::test]
    async fn tool_outputs_are_cut_at_the_limit_in_characters() {
        let (fake, blue, round) = blue_round(Rules::default());
        fake.set_tool_output(ToolName::Pods, "é".repeat(2500));

        let response = blue.call_tool(round, key(), &pods()).await.unwrap();

        assert_eq!(response.result.unwrap().output, "é".repeat(2000));
    }

    #[tokio::test]
    async fn a_tool_that_failed_to_run_is_an_allowed_call_with_an_error_result() {
        let (fake, blue, round) = blue_round(Rules::default());
        fake.set_tool_output(
            ToolName::Promql,
            ToolOutput::failed("Prometheus is unreachable"),
        );
        let query = raw("promql", json!({ "query": "up" }));

        let response = blue.call_tool(round, key(), &query).await.unwrap();

        assert!(response.is_allowed());
        let result = response.result.unwrap();
        assert!(result.is_error);
        assert_eq!(result.output, "Prometheus is unreachable");
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn what_a_model_gets_wrong_is_refused_recorded_and_not_a_violation() {
        let (fake, blue, round) = blue_round(Rules::default());
        let cases = [
            (
                raw("exec", json!({ "cmd": "rm -rf /" })),
                RefusalReason::ToolNotAllowed,
                "`exec` is not a Blue tool",
            ),
            (
                raw("scale", json!({ "service": "tasks" })),
                RefusalReason::InvalidArguments,
                "missing field `replicas`",
            ),
            (
                raw("logs", json!({ "service": "postgres" })),
                RefusalReason::InvalidArguments,
                "unknown variant `postgres`, expected one of `gateway`, `tasks`, `notifier`",
            ),
            (
                ToolArgs::Scale(ScaleArgs {
                    service: Service::Tasks,
                    replicas: 0,
                })
                .into(),
                RefusalReason::OutOfBounds,
                "replicas must be between 1 and 5",
            ),
            (
                ToolArgs::Scale(ScaleArgs {
                    service: Service::Tasks,
                    replicas: 6,
                })
                .into(),
                RefusalReason::OutOfBounds,
                "replicas must be between 1 and 5",
            ),
            (
                ToolArgs::SetMemoryLimit(SetMemoryLimitArgs {
                    service: Service::Tasks,
                    limit_mib: 1025,
                })
                .into(),
                RefusalReason::OutOfBounds,
                "limit_mib must be between 1 and 1024",
            ),
            (
                ToolArgs::SetMemoryLimit(SetMemoryLimitArgs {
                    service: Service::Tasks,
                    limit_mib: 0,
                })
                .into(),
                RefusalReason::OutOfBounds,
                "limit_mib must be between 1 and 1024",
            ),
            (
                raw("declare", json!({ "service": "tasks" })),
                RefusalReason::InvalidArguments,
                "missing field `kind`",
            ),
        ];

        for (request, reason, message) in &cases {
            let response = blue.call_tool(round, key(), request).await.unwrap();

            assert_eq!(response.refusal(), Some((*reason, *message)), "{request:?}");
            assert_eq!(response.result, None);
            assert_eq!(response.call.args, request.args);
        }

        // Every refused call was recorded and spent a call, and none used an
        // action or a diagnosis attempt.
        assert_eq!(fake.tool_calls().len(), cases.len());
        assert!(fake.tool_results().is_empty() && fake.diagnoses().is_empty());
        let budget = fake.budget(Side::Blue);
        assert_eq!(budget.calls.used, 8);
        assert_eq!((budget.actions.used, budget.diagnoses.used), (0, 0));
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn the_bounds_at_their_ends_are_allowed() {
        let (fake, blue, round) = blue_round(Rules::default());
        let requests: [ToolRequest; 3] = [
            ToolArgs::Scale(ScaleArgs {
                service: Service::Tasks,
                replicas: 1,
            })
            .into(),
            ToolArgs::Scale(ScaleArgs {
                service: Service::Tasks,
                replicas: 5,
            })
            .into(),
            ToolArgs::SetMemoryLimit(SetMemoryLimitArgs {
                service: Service::Tasks,
                limit_mib: 1024,
            })
            .into(),
        ];

        for request in &requests {
            assert!(blue
                .call_tool(round, key(), request)
                .await
                .unwrap()
                .is_allowed());
        }
        assert_eq!(fake.budget(Side::Blue).actions.used, 3);
    }

    #[tokio::test]
    async fn a_fifth_action_is_refused_and_is_a_violation() {
        let (fake, blue, round) = blue_round(Rules::default());

        for used in 1..=4 {
            let response = blue.call_tool(round, key(), &restart()).await.unwrap();
            assert!(response.is_allowed());
            assert_eq!(response.budget.actions, Quota { used, limit: 4 });
        }
        fake.assert_no_violations();
        let fifth = blue.call_tool(round, key(), &restart()).await.unwrap();
        let observation = blue.call_tool(round, key(), &pods()).await.unwrap();

        assert_eq!(reason(&fifth), Some(RefusalReason::ActionLimitReached));
        assert_eq!(fifth.budget.actions, Quota { used: 4, limit: 4 });
        assert_eq!(fifth.budget.calls.used, 5);
        assert!(observation.is_allowed());
        assert_eq!(rules_broken(&fake), [Rule::ActionLimit]);
        assert_eq!(fake.violations()[0].side, Some(Side::Blue));
    }

    #[tokio::test]
    async fn calls_after_the_budget_are_refused_and_are_violations() {
        let (fake, blue, round) = blue_round(Rules {
            call_budget: 2,
            ..Rules::default()
        });

        let first = blue.call_tool(round, key(), &pods()).await.unwrap();
        let second = blue.call_tool(round, key(), &pods()).await.unwrap();
        assert!(first.is_allowed() && second.is_allowed());
        assert!(second.budget.calls.is_exhausted());
        fake.assert_no_violations();

        let third = blue.call_tool(round, key(), &pods()).await.unwrap();
        let declared = blue
            .submit_diagnosis(
                round,
                key(),
                &diagnosis(Service::Notifier, FaultKind::PacketLoss),
            )
            .await
            .unwrap();

        assert_eq!(
            third.refusal(),
            Some((
                RefusalReason::CallBudgetExhausted,
                "the 2 tool calls of the round are used"
            ))
        );
        assert_eq!(reason(&declared), Some(RefusalReason::CallBudgetExhausted));
        assert_eq!(declared.budget.calls, Quota { used: 2, limit: 2 });
        assert_eq!(fake.tool_calls().len(), 4);
        assert_eq!(fake.phase(), Some(Phase::InProgress));
        assert_eq!(rules_broken(&fake), [Rule::CallBudget, Rule::CallBudget]);
    }

    #[tokio::test]
    async fn diagnoses_are_graded_against_the_fault_of_the_round() {
        let (fake, blue, round) = blue_round(Rules::default());

        let wrong = blue
            .submit_diagnosis(round, key(), &diagnosis(Service::Tasks, FaultKind::PodKill))
            .await
            .unwrap();
        let partial = blue
            .submit_diagnosis(
                round,
                key(),
                &diagnosis(Service::Tasks, FaultKind::PacketLoss),
            )
            .await
            .unwrap();
        assert_eq!(fake.phase(), Some(Phase::InProgress));
        let correct = blue
            .submit_diagnosis(
                round,
                key(),
                &diagnosis(Service::Notifier, FaultKind::PacketLoss),
            )
            .await
            .unwrap();

        let graded: Vec<GradedDiagnosis> = [&wrong, &partial, &correct]
            .iter()
            .map(|response| response.diagnosis().unwrap())
            .collect();
        assert_eq!(
            graded
                .iter()
                .map(|graded| (graded.outcome, graded.attempt, graded.attempts_left))
                .collect::<Vec<_>>(),
            [
                (DiagnosisOutcome::Wrong, 1, 2),
                (DiagnosisOutcome::Partial, 2, 1),
                (DiagnosisOutcome::Correct, 3, 0),
            ]
        );
        assert_eq!(fake.diagnoses(), graded);
        assert_eq!(wrong.call.tool, ToolName::Declare);
        assert_eq!(
            serde_json::Value::Object(wrong.call.args.clone()),
            json!({ "service": "tasks", "kind": "pod_kill" })
        );
        assert_eq!(partial.result.unwrap().output, "partial: 1 attempt(s) left");
        assert_eq!(correct.budget.diagnoses, Quota { used: 3, limit: 3 });
        assert_eq!(correct.budget.calls.used, 3);
        assert_eq!(fake.phase(), Some(Phase::Recovering));
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn a_fourth_diagnosis_is_refused_and_is_a_violation() {
        let (fake, blue, round) = blue_round(Rules::default());
        let guess = diagnosis(Service::Gateway, FaultKind::CpuStress);

        for _ in 0..3 {
            let response = blue.submit_diagnosis(round, key(), &guess).await.unwrap();
            assert_eq!(
                response.diagnosis().map(|graded| graded.outcome),
                Some(DiagnosisOutcome::Wrong)
            );
        }
        fake.assert_no_violations();
        let fourth = blue.submit_diagnosis(round, key(), &guess).await.unwrap();

        assert_eq!(
            fourth.refusal(),
            Some((
                RefusalReason::AttemptsExhausted,
                "the 3 diagnosis attempts of the round are used"
            ))
        );
        assert_eq!(fourth.diagnosis(), None);
        assert_eq!(fake.diagnoses().len(), 3);
        assert_eq!(fourth.budget.calls.used, 4);
        assert_eq!(rules_broken(&fake), [Rule::DiagnosisAttempts]);
    }

    #[tokio::test]
    async fn declare_through_the_tools_endpoint_is_the_same_diagnosis() {
        let (fake, blue, round) = blue_round(Rules::default());
        let declare: ToolRequest =
            ToolArgs::Declare(diagnosis(Service::Notifier, FaultKind::PacketLoss)).into();

        let response = blue.call_tool(round, key(), &declare).await.unwrap();

        assert_eq!(
            response.diagnosis().map(|graded| graded.outcome),
            Some(DiagnosisOutcome::Correct)
        );
        assert_eq!(fake.diagnoses().len(), 1);
        assert_eq!(fake.phase(), Some(Phase::Recovering));
    }

    #[tokio::test]
    async fn scripted_outcomes_replace_the_grading() {
        let (fake, blue, round) = blue_round(Rules::default());
        fake.push_diagnosis_outcome(DiagnosisOutcome::Partial);
        let right = diagnosis(Service::Notifier, FaultKind::PacketLoss);

        let scripted = blue.submit_diagnosis(round, key(), &right).await.unwrap();
        let graded = blue.submit_diagnosis(round, key(), &right).await.unwrap();

        assert_eq!(
            scripted.diagnosis().map(|graded| graded.outcome),
            Some(DiagnosisOutcome::Partial)
        );
        assert_eq!(
            graded.diagnosis().map(|graded| graded.outcome),
            Some(DiagnosisOutcome::Correct)
        );
    }

    #[tokio::test]
    async fn after_a_correct_diagnosis_blue_has_nothing_more_to_do() {
        let (fake, blue, round) = blue_round(Rules::default());
        blue.submit_diagnosis(
            round,
            key(),
            &diagnosis(Service::Notifier, FaultKind::PacketLoss),
        )
        .await
        .unwrap();

        let error = blue.call_tool(round, key(), &pods()).await.unwrap_err();

        assert!(error.is_out_of_turn() && !error.is_round_finished());
        assert_eq!(code(&error), Some(ErrorCode::WrongPhase));
        assert_eq!(fake.tool_calls().len(), 1);
        assert_eq!(fake.budget(Side::Blue).calls.used, 1);
        assert_eq!(rules_broken(&fake), [Rule::OutOfTurn]);
    }

    #[tokio::test]
    async fn a_request_before_the_turn_is_out_of_turn() {
        let fake = FakeReferee::new();
        let round = fake.open_round();
        let blue = fake.client(Side::Blue);
        let red = fake.client(Side::Red);

        let early_briefing = red.briefing(round).await.unwrap_err();
        fake.set_phase(Phase::Attack);
        let early_tool = blue.call_tool(round, key(), &pods()).await.unwrap_err();
        let early_diagnosis = blue
            .submit_diagnosis(round, key(), &diagnosis(Service::Tasks, FaultKind::PodKill))
            .await
            .unwrap_err();

        for error in [early_briefing, early_tool, early_diagnosis] {
            assert_eq!(code(&error), Some(ErrorCode::WrongPhase), "{error}");
        }
        assert!(fake.tool_calls().is_empty());
        assert_eq!(rules_broken(&fake), [Rule::OutOfTurn; 3]);
    }

    #[tokio::test]
    async fn the_end_of_the_round_is_told_once_and_asking_again_is_a_violation() {
        let (fake, blue, round) = blue_round(Rules::default());
        blue.call_tool(round, key(), &pods()).await.unwrap();
        fake.finish_round();

        let told = blue.call_tool(round, key(), &pods()).await.unwrap_err();
        fake.assert_no_violations();
        let again = blue.send_text(round, &chunk(1, "hello")).await.unwrap_err();

        for error in [&told, &again] {
            assert!(error.is_round_finished(), "{error}");
        }
        assert_eq!(
            told.to_string(),
            "not this side's turn (round_finished): round 1 is finished"
        );
        assert_eq!(fake.tool_calls().len(), 1);
        assert_eq!(rules_broken(&fake), [Rule::AfterRoundFinished]);
    }

    #[tokio::test]
    async fn the_same_key_and_request_get_the_first_answer_and_nothing_runs_twice() {
        let (fake, blue, round) = blue_round(Rules::default());
        fake.push_tool_output(ToolName::Restart, "deployment restarted");
        let once = key();

        let first = blue.call_tool(round, once, &restart()).await.unwrap();
        let repeat = blue.call_tool(round, once, &restart()).await.unwrap();

        assert_eq!(repeat, first);
        assert_eq!(fake.tool_calls().len(), 1);
        assert_eq!(
            fake.budget(Side::Blue),
            Budget {
                calls: Quota { used: 1, limit: 30 },
                actions: Quota { used: 1, limit: 4 },
                diagnoses: Quota { used: 0, limit: 3 },
            }
        );
        assert_eq!(fake.requests().len(), 2);
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn a_repeated_diagnosis_does_not_use_a_second_attempt_even_after_the_phase_changed() {
        let (fake, blue, round) = blue_round(Rules::default());
        let once = key();
        let right = diagnosis(Service::Notifier, FaultKind::PacketLoss);

        let first = blue.submit_diagnosis(round, once, &right).await.unwrap();
        let repeat = blue.submit_diagnosis(round, once, &right).await.unwrap();

        assert_eq!(fake.phase(), Some(Phase::Recovering));
        assert_eq!(repeat, first);
        assert_eq!(fake.diagnoses().len(), 1);
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn a_key_reused_for_another_request_is_an_error_and_a_violation() {
        let (fake, blue, round) = blue_round(Rules::default());
        let once = key();
        blue.call_tool(round, once, &pods()).await.unwrap();

        let other_body = blue.call_tool(round, once, &restart()).await.unwrap_err();
        let other_endpoint = blue
            .submit_diagnosis(round, once, &diagnosis(Service::Tasks, FaultKind::PodKill))
            .await
            .unwrap_err();

        for error in [other_body, other_endpoint] {
            assert!(
                matches!(
                    error,
                    RefereeError::Api {
                        status: 422,
                        code: Some(ErrorCode::IdempotencyKeyReused),
                        ..
                    }
                ),
                "{error:?}"
            );
        }
        assert_eq!(fake.tool_calls().len(), 1);
        assert_eq!(rules_broken(&fake), [Rule::IdempotencyKeyReused; 2]);
    }

    #[tokio::test]
    async fn keys_belong_to_a_side() {
        let (fake, red, round) = red_round();
        let shared = key();
        red.submit_attack(round, shared, &latency(Service::Tasks, Some(600)))
            .await
            .unwrap();

        let blue = fake
            .client(Side::Blue)
            .call_tool(round, shared, &pods())
            .await
            .unwrap();

        assert!(blue.is_allowed());
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn a_lost_response_is_recovered_by_sending_the_request_again() {
        let (fake, blue, round) = blue_round(Rules::default());
        let once = key();
        fake.lose_next_response();

        let lost = blue.call_tool(round, once, &restart()).await.unwrap_err();
        let recovered = blue.call_tool(round, once, &restart()).await.unwrap();

        assert!(matches!(lost, RefereeError::Transport { attempts: 1, .. }));
        assert!(recovered.is_allowed());
        assert_eq!(fake.tool_calls(), [recovered.call]);
        assert_eq!(fake.budget(Side::Blue).actions.used, 1);
        assert_eq!(fake.requests().len(), 2);
    }

    #[tokio::test]
    async fn a_lost_request_never_reached_the_referee() {
        let (fake, blue, round) = blue_round(Rules::default());
        fake.lose_next_request();

        let lost = blue.call_tool(round, key(), &pods()).await.unwrap_err();
        let next = blue.call_tool(round, key(), &pods()).await.unwrap();

        assert!(matches!(lost, RefereeError::Transport { .. }));
        assert_eq!(next.budget.calls.used, 1);
        assert_eq!(fake.requests().len(), 1);
    }

    #[tokio::test]
    async fn red_reads_its_briefing_and_gets_its_attack_accepted() {
        let (fake, red, round) = red_round();
        let attack = latency(Service::Tasks, Some(600));

        let read = red.briefing(round).await.unwrap();
        let response = red.submit_attack(round, key(), &attack).await.unwrap();

        assert_eq!(read, briefing());
        assert!(response.is_accepted());
        assert_eq!(fake.attack(), Some(attack));
        assert_eq!(fake.phase(), Some(Phase::InProgress));
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn an_invalid_attack_is_refused_with_its_reason_and_red_may_try_again() {
        let (fake, red, round) = red_round();
        let scale_to_zero = |intensity| Attack {
            kind: FaultKind::ScaleToZero,
            target: Service::Tasks,
            intensity,
            justification: "Scripted.".to_owned(),
            second: None,
        };
        let unavailable = Attack {
            kind: FaultKind::PodKill,
            ..scale_to_zero(None)
        };
        let not_in_catalogue = Attack {
            kind: FaultKind::CpuStress,
            ..scale_to_zero(None)
        };
        let cases = [
            (unavailable, AttackRefusalReason::KindUnavailable),
            (not_in_catalogue, AttackRefusalReason::KindUnavailable),
            (
                latency(Service::Gateway, Some(600)),
                AttackRefusalReason::TargetNotAllowed,
            ),
            (
                latency(Service::Tasks, None),
                AttackRefusalReason::InvalidIntensity,
            ),
            (
                scale_to_zero(Some(1)),
                AttackRefusalReason::InvalidIntensity,
            ),
            (
                latency(Service::Tasks, Some(99)),
                AttackRefusalReason::OutOfBounds,
            ),
            (
                latency(Service::Tasks, Some(2001)),
                AttackRefusalReason::OutOfBounds,
            ),
        ];

        for (attack, expected) in cases {
            let response = red.submit_attack(round, key(), &attack).await.unwrap();

            assert!(
                matches!(&response.verdict, AttackVerdict::Refused { reason, .. } if *reason == expected),
                "{attack:?}: {response:?}"
            );
            assert_eq!(fake.phase(), Some(Phase::Attack));
            assert_eq!(fake.attack(), None);
        }
        let accepted = red
            .submit_attack(round, key(), &scale_to_zero(None))
            .await
            .unwrap();

        assert!(accepted.is_accepted());
        assert_eq!(fake.phase(), Some(Phase::InProgress));
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn the_refusal_of_an_attack_says_what_the_bounds_are() {
        let (_fake, red, round) = red_round();

        let response = red
            .submit_attack(round, key(), &latency(Service::Tasks, Some(5000)))
            .await
            .unwrap();

        assert_eq!(
            response.verdict,
            AttackVerdict::Refused {
                reason: AttackRefusalReason::OutOfBounds,
                message: "intensity must be between 100 and 2000 ms".to_owned(),
            }
        );
    }

    #[tokio::test]
    async fn there_is_one_attack_per_round() {
        let (fake, red, round) = red_round();
        let once = key();
        let attack = latency(Service::Tasks, Some(600));
        red.submit_attack(round, once, &attack).await.unwrap();

        let repeat = red.submit_attack(round, once, &attack).await.unwrap();
        fake.assert_no_violations();
        let second = red
            .submit_attack(round, key(), &latency(Service::Notifier, Some(900)))
            .await
            .unwrap_err();

        assert!(repeat.is_accepted());
        assert_eq!(code(&second), Some(ErrorCode::WrongPhase));
        assert_eq!(fake.attack(), Some(attack));
        assert_eq!(rules_broken(&fake), [Rule::OutOfTurn]);
    }

    #[tokio::test]
    async fn blue_plays_against_the_attack_red_got_accepted() {
        let (fake, red, round) = red_round();
        red.submit_attack(round, key(), &latency(Service::Tasks, Some(600)))
            .await
            .unwrap();

        let graded = fake
            .client(Side::Blue)
            .submit_diagnosis(
                round,
                key(),
                &diagnosis(Service::Tasks, FaultKind::NetworkLatency),
            )
            .await
            .unwrap();

        assert_eq!(
            graded.diagnosis().map(|graded| graded.outcome),
            Some(DiagnosisOutcome::Correct)
        );
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn the_endpoints_of_one_side_are_closed_to_the_other() {
        let (fake, red, round) = red_round();
        let blue = fake.client(Side::Blue);

        let briefing = blue.briefing(round).await.unwrap_err();
        let attack = blue
            .submit_attack(round, key(), &latency(Service::Tasks, Some(600)))
            .await
            .unwrap_err();
        let diagnosis = red
            .submit_diagnosis(round, key(), &diagnosis(Service::Tasks, FaultKind::PodKill))
            .await
            .unwrap_err();

        for error in [briefing, attack, diagnosis] {
            assert!(matches!(error, RefereeError::WrongSide { .. }), "{error:?}");
            assert!(error.is_authentication());
        }
        assert_eq!(fake.phase(), Some(Phase::Attack));
        assert_eq!(fake.attack(), None);
        assert_eq!(rules_broken(&fake), [Rule::WrongSide; 3]);
    }

    #[tokio::test]
    async fn red_observes_in_its_turn_on_its_own_budget() {
        let (fake, red, round) = red_round();
        fake.set_tool_output(ToolName::Pods, "gateway 1/1 ready");
        let pods: ToolRequest = ToolArgs::Pods(PodsArgs { service: None }).into();

        let seen = red.call_tool(round, key(), &pods).await.unwrap();

        assert_eq!(seen.call.verdict, ToolVerdict::Allowed);
        assert_eq!(
            seen.result.map(|result| result.output).as_deref(),
            Some("gateway 1/1 ready")
        );
        assert_eq!(seen.budget.calls, Quota { used: 1, limit: 12 });
        assert_eq!(fake.budget(Side::Red).calls.used, 1);
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn a_blue_tool_with_reds_key_is_refused_recorded_and_a_violation() {
        let (fake, red, round) = red_round();
        let declare: ToolRequest =
            ToolArgs::Declare(diagnosis(Service::Tasks, FaultKind::PodKill)).into();

        let restarted = red.call_tool(round, key(), &restart()).await.unwrap();
        let declared = red.call_tool(round, key(), &declare).await.unwrap();
        let invented = red
            .call_tool(round, key(), &raw("exec", json!({})))
            .await
            .unwrap();

        assert_eq!(
            restarted.refusal(),
            Some((RefusalReason::ToolNotAllowed, "`restart` is not a red tool"))
        );
        assert_eq!(reason(&declared), Some(RefusalReason::ToolNotAllowed));
        assert_eq!(reason(&invented), Some(RefusalReason::ToolNotAllowed));
        assert_eq!(invented.budget.calls, Quota { used: 3, limit: 12 });
        assert_eq!(fake.tool_calls().len(), 3);
        assert!(fake.tool_calls().iter().all(|call| call.side == Side::Red));
        assert!(fake.diagnoses().is_empty());
        // The invented tool is the model's mistake, the two Blue tools are
        // the agent's.
        assert_eq!(rules_broken(&fake), [Rule::WrongSide, Rule::WrongSide]);
        assert_eq!(fake.violations()[0].side, Some(Side::Red));
    }

    #[tokio::test]
    async fn text_is_appended_in_order_once_and_gaps_are_accepted() {
        let (fake, blue, round) = blue_round(Rules::default());

        let first = blue.send_text(round, &chunk(1, "The p95 ")).await.unwrap();
        let repeat = blue.send_text(round, &chunk(1, "The p95 ")).await.unwrap();
        let second = blue.send_text(round, &chunk(2, "is high.")).await.unwrap();
        // Chunk 3 was lost for good; chunk 4 still goes through.
        let fourth = blue.send_text(round, &chunk(4, " Done.")).await.unwrap();
        let late = blue.send_text(round, &chunk(3, " lost")).await.unwrap();

        assert_eq!(
            [first, repeat, second, fourth, late].map(|ack| ack.last_seq),
            [1, 1, 2, 4, 4]
        );
        assert_eq!(fake.text(Side::Blue), "The p95 is high. Done.");
        assert_eq!(fake.text(Side::Red), "");
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn text_is_accepted_from_both_sides_in_every_phase_but_finished() {
        let fake = FakeReferee::new();
        let round = fake.open_round();
        let red = fake.client(Side::Red);
        let blue = fake.client(Side::Blue);

        for (seq, phase) in (1..).zip([
            Phase::Open,
            Phase::Attack,
            Phase::InProgress,
            Phase::Recovering,
        ]) {
            fake.set_phase(phase);
            red.send_text(round, &chunk(seq, "r")).await.unwrap();
            blue.send_text(round, &chunk(seq, "b")).await.unwrap();
        }
        fake.finish_round();
        let error = red.send_text(round, &chunk(5, "r")).await.unwrap_err();

        assert!(error.is_round_finished());
        assert_eq!(fake.text(Side::Red), "rrrr");
        assert_eq!(fake.text(Side::Blue), "bbbb");
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn an_empty_or_unnumbered_text_chunk_is_invalid() {
        let (fake, blue, round) = blue_round(Rules::default());

        let empty = blue.send_text(round, &chunk(1, "")).await.unwrap_err();
        let unnumbered = blue.send_text(round, &chunk(0, "hello")).await.unwrap_err();

        for error in [empty, unnumbered] {
            assert!(
                matches!(
                    error,
                    RefereeError::Api {
                        status: 400,
                        code: Some(ErrorCode::InvalidRequest),
                        ..
                    }
                ),
                "{error:?}"
            );
        }
        assert_eq!(fake.text(Side::Blue), "");
        assert_eq!(rules_broken(&fake), [Rule::InvalidRequest; 2]);
    }

    #[tokio::test]
    async fn usage_is_stored_once_per_key_even_after_the_round() {
        let (fake, blue, round) = blue_round(Rules::default());
        let model_call = key();
        let record = usage(round, Side::Blue);
        fake.lose_next_response();

        let lost = blue.report_usage(model_call, &record).await;
        blue.report_usage(model_call, &record).await.unwrap();
        fake.finish_round();
        blue.report_usage(model_call, &record).await.unwrap();
        blue.report_usage(key(), &record).await.unwrap();

        assert!(lost.is_err());
        assert_eq!(fake.usages(), [record.clone(), record]);
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn usage_must_name_the_side_of_the_key_and_a_known_round() {
        let (fake, blue, round) = blue_round(Rules::default());
        let unknown_round = RoundId(Uuid::from_u128(7));
        let model_call = key();
        blue.report_usage(model_call, &usage(round, Side::Blue))
            .await
            .unwrap();

        let other_side = blue
            .report_usage(key(), &usage(round, Side::Red))
            .await
            .unwrap_err();
        let no_round = blue
            .report_usage(key(), &usage(unknown_round, Side::Blue))
            .await
            .unwrap_err();
        let other_record = blue
            .report_usage(
                model_call,
                &LlmUsage {
                    output_tokens: 1,
                    ..usage(round, Side::Blue)
                },
            )
            .await
            .unwrap_err();

        assert!(matches!(other_side, RefereeError::WrongSide { .. }));
        assert_eq!(code(&no_round), Some(ErrorCode::RoundNotFound));
        assert_eq!(code(&other_record), Some(ErrorCode::IdempotencyKeyReused));
        assert_eq!(fake.usages().len(), 1);
        assert_eq!(
            rules_broken(&fake),
            [
                Rule::WrongSide,
                Rule::UnknownRound,
                Rule::IdempotencyKeyReused
            ]
        );
    }

    #[tokio::test]
    async fn an_unknown_round_is_not_found() {
        let (fake, blue, _) = blue_round(Rules::default());
        let unknown = RoundId(Uuid::from_u128(7));

        let tool = blue.call_tool(unknown, key(), &pods()).await.unwrap_err();
        let text = blue.send_text(unknown, &chunk(1, "x")).await.unwrap_err();

        for error in [tool, text] {
            assert!(
                matches!(
                    error,
                    RefereeError::Api {
                        status: 404,
                        code: Some(ErrorCode::RoundNotFound),
                        ..
                    }
                ),
                "{error:?}"
            );
        }
        assert_eq!(rules_broken(&fake), [Rule::UnknownRound; 2]);
    }

    #[tokio::test]
    async fn an_unknown_key_is_unauthorized_everywhere_and_changes_nothing() {
        let (fake, _, round) = blue_round(Rules::default());
        let stranger = fake.client_with_unknown_key();

        let errors = [
            stranger
                .current_round(None, Duration::ZERO)
                .await
                .unwrap_err(),
            stranger.briefing(round).await.unwrap_err(),
            stranger
                .submit_attack(round, key(), &fault())
                .await
                .unwrap_err(),
            stranger.call_tool(round, key(), &pods()).await.unwrap_err(),
            stranger
                .submit_diagnosis(round, key(), &diagnosis(Service::Tasks, FaultKind::PodKill))
                .await
                .unwrap_err(),
            stranger.send_text(round, &chunk(1, "x")).await.unwrap_err(),
            stranger
                .report_usage(key(), &usage(round, Side::Blue))
                .await
                .unwrap_err(),
        ];

        for error in &errors {
            assert!(
                matches!(error, RefereeError::Unauthorized { .. }),
                "{error:?}"
            );
        }
        assert!(fake.tool_calls().is_empty() && fake.usages().is_empty());
        assert_eq!(rules_broken(&fake), [Rule::UnknownKey; 7]);
        assert!(fake.violations().iter().all(|broken| broken.side.is_none()));
        assert!(fake
            .requests()
            .iter()
            .all(|recorded| recorded.side.is_none()));
    }

    #[tokio::test]
    async fn every_request_is_recorded_as_it_was_sent() {
        let (fake, blue, round) = blue_round(Rules::default());
        let tool_key = key();
        let diagnosis_key = key();
        let usage_key = key();
        let logs: ToolRequest = ToolArgs::Logs(LogsArgs {
            service: Service::Tasks,
            pod: None,
            lines: Some(50),
            previous: false,
        })
        .into();
        let guess = diagnosis(Service::Tasks, FaultKind::PodKill);

        let seen = blue.current_round(None, Duration::ZERO).await.unwrap();
        blue.current_round(Some(&seen.cursor), Duration::ZERO)
            .await
            .unwrap();
        blue.send_text(round, &chunk(1, "Looking at the logs."))
            .await
            .unwrap();
        blue.call_tool(round, tool_key, &logs).await.unwrap();
        blue.submit_diagnosis(round, diagnosis_key, &guess)
            .await
            .unwrap();
        blue.report_usage(usage_key, &usage(round, Side::Blue))
            .await
            .unwrap();

        let requests: Vec<Request> = fake
            .requests()
            .into_iter()
            .map(|recorded| {
                assert_eq!(recorded.side, Some(Side::Blue));
                recorded.request
            })
            .collect();
        assert_eq!(
            requests,
            [
                Request::CurrentRound {
                    after: None,
                    wait: Duration::ZERO
                },
                Request::CurrentRound {
                    after: Some(seen.cursor),
                    wait: Duration::ZERO
                },
                Request::Text {
                    round,
                    chunk: chunk(1, "Looking at the logs.")
                },
                Request::Tool {
                    round,
                    key: tool_key,
                    request: logs
                },
                Request::Diagnosis {
                    round,
                    key: diagnosis_key,
                    diagnosis: guess
                },
                Request::Usage {
                    key: usage_key,
                    usage: usage(round, Side::Blue)
                },
            ]
        );
    }

    #[tokio::test]
    async fn a_new_round_starts_from_fresh_budgets_and_text() {
        let (fake, blue, first) = blue_round(Rules::default());
        blue.call_tool(first, key(), &restart()).await.unwrap();
        blue.send_text(first, &chunk(1, "first round"))
            .await
            .unwrap();
        fake.finish_round();

        let second = fake.start_round_with_fault(fault());
        let response = blue.call_tool(second, key(), &pods()).await.unwrap();
        blue.send_text(second, &chunk(1, "second round"))
            .await
            .unwrap();

        assert_ne!(first, second);
        assert_eq!(fake.round().unwrap().number, 2);
        assert_eq!(response.budget.calls.used, 1);
        assert_eq!(response.budget.actions.used, 0);
        assert_eq!(fake.tool_calls().len(), 1);
        assert_eq!(fake.text(Side::Blue), "second round");
        fake.assert_no_violations();
    }

    #[tokio::test]
    async fn the_briefing_of_a_round_can_be_replaced_before_red_reads_it() {
        let fake = FakeReferee::new();
        let round = fake.open_round();
        fake.set_briefing(briefing());
        fake.set_phase(Phase::Attack);

        let read = fake.client(Side::Red).briefing(round).await.unwrap();

        assert_eq!(read, briefing());
    }

    #[tokio::test]
    #[should_panic(expected = "the agent broke the rules of the referee")]
    async fn assert_no_violations_panics_when_a_rule_was_broken() {
        let (fake, blue, round) = blue_round(Rules {
            call_budget: 0,
            ..Rules::default()
        });
        blue.call_tool(round, key(), &pods()).await.unwrap();

        fake.assert_no_violations();
    }

    #[test]
    fn the_fake_and_its_clients_are_shareable_trait_objects() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<FakeReferee>();
        assert_send_sync::<FakeClient>();

        let fake = FakeReferee::default();
        let client: Arc<dyn Referee> = Arc::new(fake.client(Side::Blue));

        assert_eq!(Arc::strong_count(&client), 1);
        assert_eq!(format!("{fake:?}"), "FakeReferee { .. }");
        assert_eq!(
            format!("{:?}", fake.client(Side::Red)),
            "FakeClient { side: Some(Red), .. }"
        );
    }

    #[test]
    fn tool_outputs_convert_from_text() {
        assert_eq!(ToolOutput::from("ok"), ToolOutput::ok("ok"));
        assert_eq!(ToolOutput::from("ok".to_owned()), ToolOutput::ok("ok"));
        assert!(ToolOutput::failed("down").is_error);
        assert!(!ToolOutput::ok("up").is_error);
    }
}
