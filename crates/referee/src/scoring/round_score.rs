//! Scoring one round from its events.
//!
//! The events are walked once, in `seq` order. Each event can settle lines
//! of points, and the score after each event is recorded: the score after
//! event `k` depends on the events up to `k` only, so scoring the first `k`
//! events live gives the same points as scoring the whole round later.

use std::collections::{BTreeMap, BTreeSet};

use chrono::TimeDelta;
use common::agent_api::ToolArgs;
use common::{
    Attack, DiagnosisOutcome, Event, EventPayload, Fault, GradedDiagnosis, Phase, RefusalReason,
    Round, RoundId, Score, Service, Side, Timestamp, ToolCall, ToolCallId, ToolKind, ToolResult,
    ToolVerdict,
};

use super::{ScoringRules, SloHealth};
use crate::round::Outcome;

/// The score of one round, with everything the scoring engine decided on
/// the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundScore {
    /// The points of the round so far: final once [`outcome`](Self::outcome)
    /// is set.
    pub score: Score,
    /// Every line that earned or cost points, in the order they were
    /// settled. Their points add up to [`score`](Self::score).
    pub lines: Vec<ScoreLine>,
    /// The score right after each event of the round, in `seq` order: the
    /// points of the replay at each step. Events of other rounds and
    /// repeated `seq` are left out.
    pub steps: Vec<ScoreStep>,
    /// How the round ended; `None` while it is played, and when it ended
    /// after `open` but neither the caller nor a `round.finished` said with
    /// which outcome.
    pub outcome: Option<Outcome>,
    /// When the attack was applied: where every duration starts.
    pub attack_applied_at: Option<Timestamp>,
    /// When the scoring engine counts the fault as detected by Blue: the
    /// first time Blue named the attacked service. For a combined attack,
    /// when the last of its two faults was detected.
    pub detected_at: Option<Timestamp>,
    /// From the attack being applied to the detection, in milliseconds.
    /// `None` when Blue has not detected the fault, or never did.
    pub detection_ms: Option<u64>,
    /// From the attack being applied to the end of the round, in
    /// milliseconds, for a `recovered` round only.
    pub recovery_ms: Option<u64>,
    /// The breach time while the fault was active, in milliseconds: what
    /// Red's points for the damage are counted on.
    pub breached_ms: u64,
    /// Whether the attack breached the SLOs long enough to count as
    /// effective. `Some(true)` as soon as it did; `Some(false)` only once the
    /// round is over; `None` while that is not known yet, and for a round
    /// without an attack.
    pub attack_effective: Option<bool>,
    /// The allowed actions of Blue counted as useless, in the order they
    /// were made.
    pub useless_calls: Vec<ToolCallId>,
    /// The events that were skipped, and why, in `seq` order.
    pub ignored: Vec<Ignored>,
}

impl RoundScore {
    /// How many of Blue's actions were useless: the `useless_actions` of the
    /// read API.
    #[must_use]
    pub fn useless_actions(&self) -> u32 {
        u32::try_from(self.useless_calls.len()).unwrap_or(u32::MAX)
    }

    /// Whether the tool call `call` was counted as a useless action: the
    /// `useless` flag of a replay step.
    #[must_use]
    pub fn is_useless(&self, call: ToolCallId) -> bool {
        self.useless_calls.contains(&call)
    }

    /// The score right after the event `seq`, or after the last event before
    /// it when `seq` is not an event of the round. Zero before the first
    /// event.
    ///
    /// A replay step that is a tool call shows the score after its result,
    /// or after the call when it has none.
    #[must_use]
    pub fn score_after(&self, seq: u64) -> Score {
        let after = self.steps.partition_point(|step| step.seq <= seq);

        after
            .checked_sub(1)
            .and_then(|last| self.steps.get(last))
            .map_or_else(Score::default, |step| step.score)
    }
}

/// One thing that earned or cost points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreLine {
    /// The event that settled it.
    pub seq: u64,
    /// When: the time of that event, or the end of the round.
    pub at: Timestamp,
    /// The side the points go to.
    pub side: Side,
    /// Why.
    pub reason: Reason,
    /// How many points; negative for a penalty.
    pub points: i32,
}

/// Why a [`ScoreLine`] earned or cost points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reason {
    /// Blue: the first time it named the attacked service; for a combined
    /// attack, once per fault.
    Detection {
        /// Time since the attack was applied; `None` when unknown.
        elapsed_ms: Option<u64>,
    },
    /// Blue: one of its declarations was graded.
    Diagnosis {
        /// Which attempt of the round, from 1.
        attempt: u8,
        /// The grade.
        outcome: DiagnosisOutcome,
    },
    /// Red: a declaration of Blue was graded `partial` or `wrong`.
    Misled {
        /// Which attempt of the round, from 1.
        attempt: u8,
        /// The grade.
        outcome: DiagnosisOutcome,
    },
    /// Blue: an allowed action that does not repair the fault.
    UselessAction {
        /// The tool call.
        call: ToolCallId,
    },
    /// Either side: a call the referee refused.
    RefusedCall {
        /// The tool call.
        call: ToolCallId,
        /// Why it was refused.
        reason: RefusalReason,
    },
    /// Red: more breach time while the fault was active.
    Breach {
        /// The breach time so far, in milliseconds.
        breached_ms: u64,
    },
    /// Blue: the round ended `recovered` after an effective attack.
    Recovery {
        /// The time to recovery; `None` when unknown.
        elapsed_ms: Option<u64>,
    },
    /// Blue: the round timed out in `in_progress`.
    Undiagnosed,
    /// Red: it won the round with an effective attack.
    Win,
    /// Red: its attack never breached the SLOs long enough.
    IneffectiveAttack,
    /// Red: it applied no attack in time.
    Forfeit,
}

/// The score of the round right after one of its events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoreStep {
    /// The event.
    pub seq: u64,
    /// The time of the event.
    pub at: Timestamp,
    /// The points of both sides right after it.
    pub score: Score,
}

/// An event the scoring engine skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ignored {
    /// The event.
    pub seq: u64,
    /// Why it was skipped.
    pub why: IgnoredBecause,
}

/// Why an event was skipped. None of these happens when the referee works
/// as specified; each is worth a warning in the logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IgnoredBecause {
    /// It belongs to another round.
    OtherRound,
    /// Another event of the round has the same `seq`.
    DuplicateSeq,
    /// It came after the end of the round.
    AfterEnd,
    /// The round already had an attack.
    SecondAttack,
    /// A call with the same id was already recorded.
    DuplicateCall,
    /// A result for a call that was never recorded, without a grade.
    ResultWithoutCall,
    /// A result for a refused call.
    ResultOfRefusedCall,
    /// The call already had a result.
    DuplicateResult,
    /// A grade for an attempt that was already graded.
    DuplicateAttempt,
    /// A grade after the correct one.
    AfterCorrectDiagnosis,
}

/// Scores one round from its events.
///
/// `events` are the events of the round in any order; only the events of
/// one round are scored (see the robustness rules of the
/// [module documentation](super)). `outcome` is how the round ended when the
/// caller knows it, which is the outcome of the state machine's transition
/// to `finished`. It is read at the end of the round only, and it is needed
/// only when the events cannot tell: a round that ended after `open` before
/// its `round.finished` was published. Pass `None` to score a round that is
/// still played, or the stored events of a finished round.
#[must_use]
pub fn score_round(events: &[Event], outcome: Option<Outcome>, rules: &ScoringRules) -> RoundScore {
    let mut ignored = Vec::new();
    let events = in_order(events, &mut ignored);

    let mut walk = Walk::new(rules, outcome, ignored);
    for event in events {
        walk.event(event);
    }
    walk.finish()
}

/// The events of the round, in `seq` order, each `seq` once.
fn in_order<'e>(events: &'e [Event], ignored: &mut Vec<Ignored>) -> Vec<&'e Event> {
    // The earliest `round.opened`, or else the earliest event.
    let round: Option<RoundId> = events
        .iter()
        .min_by_key(|event| {
            let opened = matches!(event.payload, EventPayload::RoundOpened(_));
            (!opened, event.seq)
        })
        .map(|event| event.round_id);

    let mut kept: Vec<&Event> = Vec::with_capacity(events.len());
    for event in events {
        if Some(event.round_id) == round {
            kept.push(event);
        } else {
            ignored.push(Ignored {
                seq: event.seq,
                why: IgnoredBecause::OtherRound,
            });
        }
    }
    kept.sort_by_key(|event| event.seq);

    let mut unique: Vec<&Event> = Vec::with_capacity(kept.len());
    for event in kept {
        if unique.last().is_some_and(|last| last.seq == event.seq) {
            ignored.push(Ignored {
                seq: event.seq,
                why: IgnoredBecause::DuplicateSeq,
            });
        } else {
            unique.push(event);
        }
    }
    unique
}

/// What the scoring engine remembers of a tool call.
#[derive(Debug, Clone)]
struct Call {
    allowed: bool,
    /// For an allowed action of Blue, the faults of the attack it repairs,
    /// by their index in the attack.
    repairs: Vec<usize>,
}

/// One fault of the attack, as the walk follows it.
#[derive(Debug, Clone, Copy)]
struct FaultState {
    fault: Fault,
    /// Named by a correct diagnosis, which lifted it when the referee lifts
    /// faults.
    lifted: bool,
    /// Repaired by an action of Blue.
    repaired: bool,
    /// Detected by Blue.
    detected: bool,
}

/// The state of the walk through the events of a round.
struct Walk<'r> {
    rules: &'r ScoringRules,
    told_outcome: Option<Outcome>,

    score: Score,
    lines: Vec<ScoreLine>,
    steps: Vec<ScoreStep>,
    ignored: Vec<Ignored>,
    /// The event being walked and its time.
    seq: u64,
    at: Timestamp,

    /// The furthest phase the round reached before `finished`.
    furthest: Phase,
    attack: Option<Attack>,
    /// The faults of the attack, once its `red.attack` is walked.
    faults: Vec<FaultState>,
    attack_at: Option<Timestamp>,
    /// When every fault was lifted: the round entered `recovering`.
    lifted_at: Option<Timestamp>,
    /// An attack that is not known was detected.
    unknown_detected: bool,
    ended_at: Option<Timestamp>,
    winner: Option<Side>,
    /// Whether a `round.finished` was walked: its winner, none included, is
    /// then known.
    announced: bool,
    outcome: Option<Outcome>,
    effective: Option<bool>,

    detected_at: Option<Timestamp>,
    calls: BTreeMap<ToolCallId, Call>,
    results: BTreeSet<ToolCallId>,
    attempts: BTreeSet<u8>,
    diagnosed: bool,
    refused: [u32; 2],
    useless: Vec<ToolCallId>,

    /// The latest reading of the SLO series and its time.
    reading: Option<(Timestamp, SloHealth)>,
    /// Up to when the time of the latest reading has been counted.
    counted_until: Option<Timestamp>,
    breached_active_ms: u64,
    breached_total_ms: u64,
    breach_points: i32,
}

impl<'r> Walk<'r> {
    fn new(rules: &'r ScoringRules, told_outcome: Option<Outcome>, ignored: Vec<Ignored>) -> Self {
        Self {
            rules,
            told_outcome,
            score: Score::default(),
            lines: Vec::new(),
            steps: Vec::new(),
            ignored,
            seq: 0,
            at: Timestamp::MIN_UTC,
            furthest: Phase::Open,
            attack: None,
            faults: Vec::new(),
            attack_at: None,
            lifted_at: None,
            unknown_detected: false,
            ended_at: None,
            winner: None,
            announced: false,
            outcome: None,
            effective: None,
            detected_at: None,
            calls: BTreeMap::new(),
            results: BTreeSet::new(),
            attempts: BTreeSet::new(),
            diagnosed: false,
            refused: [0; 2],
            useless: Vec::new(),
            reading: None,
            counted_until: None,
            breached_active_ms: 0,
            breached_total_ms: 0,
            breach_points: 0,
        }
    }

    fn event(&mut self, event: &Event) {
        self.seq = event.seq;
        self.at = match &event.payload {
            // Without a `round.phase` event before it, `round.finished` is
            // the end, and the round says when it ended.
            EventPayload::RoundFinished(round) if self.ended_at.is_none() => {
                round.finished_at.unwrap_or(event.at)
            }
            _ => event.at,
        };

        if self.ended_at.is_some() {
            self.after_end(&event.payload);
        } else {
            self.count_readings_until(self.at);
            self.during_round(&event.payload);
        }

        self.steps.push(ScoreStep {
            seq: event.seq,
            at: event.at,
            score: self.score,
        });
    }

    fn during_round(&mut self, payload: &EventPayload) {
        match payload {
            EventPayload::RoundOpened(_) => {}
            EventPayload::RoundPhase(change) => match change.phase {
                Phase::Open | Phase::Attack => self.reach(change.phase),
                Phase::InProgress => {
                    self.reach(Phase::InProgress);
                    self.attack_applied();
                }
                Phase::Recovering => {
                    self.reach(Phase::Recovering);
                    // When Blue repairs, `recovering` only means every fault
                    // is named: they act until Blue repairs them.
                    if self.rules.referee_repairs {
                        self.lift();
                    }
                }
                Phase::Finished => self.end(),
            },
            EventPayload::RoundFinished(round) => {
                self.winner = round.winner;
                self.announced = true;
                self.end();
            }
            EventPayload::RedAttack(attack) => self.on_attack(attack),
            EventPayload::ToolCall(call) => self.on_call(call),
            EventPayload::ToolResult(result) => self.on_result(result),
            EventPayload::SloSample(sample) => {
                let health = self.rules.thresholds.health(sample);
                self.reading = Some((self.at, health));
                // A reading dated before time already counted (clocks out of
                // step) only stands for what comes after that time: no
                // instant is ever counted twice.
                let counted = self
                    .counted_until
                    .map_or(self.at, |until| until.max(self.at));
                self.counted_until = Some(counted);
            }
            EventPayload::AgentText(_)
            | EventPayload::LlmUsage(_)
            | EventPayload::ScoreUpdated(_) => {}
        }
    }

    /// Nothing is scored after the end; `round.finished` may still say how
    /// a round that ended from `recovering` ended.
    fn after_end(&mut self, payload: &EventPayload) {
        match payload {
            EventPayload::RoundFinished(Round { winner, .. }) => {
                if self.outcome.is_none() {
                    self.winner = *winner;
                    self.announced = true;
                    self.settle();
                }
            }
            EventPayload::RoundOpened(_)
            | EventPayload::RoundPhase(_)
            | EventPayload::RedAttack(_)
            | EventPayload::ToolCall(_)
            | EventPayload::ToolResult(_) => self.ignore(IgnoredBecause::AfterEnd),
            // Samples taken during the cleanup, late usage reports and the
            // final score are expected after the end.
            EventPayload::SloSample(_)
            | EventPayload::AgentText(_)
            | EventPayload::LlmUsage(_)
            | EventPayload::ScoreUpdated(_) => {}
        }
    }

    fn reach(&mut self, phase: Phase) {
        if phase != Phase::Finished {
            self.furthest = self.furthest.max(phase);
        }
    }

    fn attack_applied(&mut self) {
        self.attack_at.get_or_insert(self.at);
    }

    fn lift(&mut self) {
        self.lifted_at.get_or_insert(self.at);
    }

    fn end(&mut self) {
        self.ended_at = Some(self.at);
        self.settle();
    }

    /// Whether Red's breach counts: the attack is applied and one of its
    /// faults is neither lifted nor repaired.
    fn breach_counts(&self) -> bool {
        if self.lifted_at.is_some() {
            return false;
        }
        // An attack that is not known cannot be repaired.
        self.faults.is_empty() || self.faults.iter().any(|state| !self.cleared(state))
    }

    /// Whether fault `index` of the attack is active: applied, not lifted,
    /// not repaired, and the round not over.
    fn fault_active(&self, index: usize) -> bool {
        self.attack_at.is_some()
            && self.lifted_at.is_none()
            && self.ended_at.is_none()
            && self
                .faults
                .get(index)
                .is_some_and(|state| !self.cleared(state))
    }

    /// Whether a fault no longer acts: repaired by Blue, or lifted by the
    /// referee on a correct diagnosis. When the referee does not lift faults
    /// ([`ScoringRules::referee_repairs`]), a fault Blue named still acts
    /// until Blue repairs it.
    fn cleared(&self, state: &FaultState) -> bool {
        state.repaired || (state.lifted && self.rules.referee_repairs)
    }

    fn on_attack(&mut self, attack: &Attack) {
        if self.attack.is_some() {
            self.ignore(IgnoredBecause::SecondAttack);
            return;
        }
        self.attack = Some(attack.clone());
        self.faults = attack
            .faults()
            .into_iter()
            .map(|fault| FaultState {
                fault,
                lifted: false,
                repaired: false,
                detected: false,
            })
            .collect();
        self.reach(Phase::InProgress);
        self.attack_applied();
    }

    fn on_call(&mut self, call: &ToolCall) {
        if self.calls.contains_key(&call.id) {
            self.ignore(IgnoredBecause::DuplicateCall);
            return;
        }

        let mut repairs = Vec::new();
        match &call.verdict {
            ToolVerdict::Refused { reason, .. } => {
                let (points, counted) = match call.side {
                    Side::Red => (
                        self.rules.table.red.refused_call,
                        self.rules.table.red.refused_calls_counted,
                    ),
                    Side::Blue => (
                        self.rules.table.blue.refused_call,
                        self.rules.table.blue.refused_calls_counted,
                    ),
                };
                let refused = &mut self.refused[side_index(call.side)];
                *refused = refused.saturating_add(1);
                if *refused <= counted {
                    let reason = Reason::RefusedCall {
                        call: call.id,
                        reason: *reason,
                    };
                    self.add(call.side, reason, points);
                }
            }
            ToolVerdict::Allowed
                if call.side == Side::Blue && call.tool.kind() == Some(ToolKind::Action) =>
            {
                repairs = self.repaired_by(call);
                if !repairs.is_empty() {
                    for index in repairs.clone() {
                        self.detect(Some(index));
                    }
                } else {
                    self.useless.push(call.id);
                    let points = self.rules.table.blue.useless_action;
                    self.add(Side::Blue, Reason::UselessAction { call: call.id }, points);
                }
            }
            ToolVerdict::Allowed => {}
        }

        let allowed = call.verdict.is_allowed();
        self.calls.insert(call.id, Call { allowed, repairs });
    }

    /// The faults `call`, an allowed action of Blue, repairs, by index: each
    /// is active, the action is on its service, and the catalogue lists the
    /// tool as a repair of its kind. Empty for a useless action.
    fn repaired_by(&self, call: &ToolCall) -> Vec<usize> {
        let target = action_target(call);
        (0..self.faults.len())
            .filter(|index| self.fault_active(*index))
            .filter(|index| {
                let fault = self.faults[*index].fault;
                target == Some(fault.target)
                    && self
                        .rules
                        .catalogue
                        .spec(fault.kind)
                        .is_some_and(|spec| spec.repairs.contains(&call.tool))
            })
            .collect()
    }

    fn on_result(&mut self, result: &ToolResult) {
        if self.results.contains(&result.call_id) {
            self.ignore(IgnoredBecause::DuplicateResult);
            return;
        }
        let call = self.calls.get(&result.call_id).cloned();
        match call {
            None if result.diagnosis.is_none() => {
                self.ignore(IgnoredBecause::ResultWithoutCall);
                return;
            }
            Some(Call { allowed: false, .. }) => {
                self.ignore(IgnoredBecause::ResultOfRefusedCall);
                return;
            }
            _ => {}
        }
        self.results.insert(result.call_id);

        if let Some(graded) = &result.diagnosis {
            // The grade comes from the diagnosis endpoint: it counts even
            // when its call was not seen.
            self.on_grade(graded);
        } else if let Some(call) = call.filter(|_| !result.is_error) {
            for index in call.repairs {
                if let Some(state) = self.faults.get_mut(index) {
                    state.repaired = true;
                }
            }
        }
    }

    fn on_grade(&mut self, graded: &GradedDiagnosis) {
        if self.diagnosed {
            self.ignore(IgnoredBecause::AfterCorrectDiagnosis);
            return;
        }
        if !self.attempts.insert(graded.attempt) {
            self.ignore(IgnoredBecause::DuplicateAttempt);
            return;
        }

        let blue = self.rules.table.blue;
        let red = self.rules.table.red;
        let (attempt, outcome) = (graded.attempt, graded.outcome);
        let graded_line = Reason::Diagnosis { attempt, outcome };
        let misled = Reason::Misled { attempt, outcome };

        match outcome {
            DiagnosisOutcome::Correct => {
                let named = self.named_fault(graded);
                self.detect(named);
                self.add(Side::Blue, graded_line, blue.correct_diagnosis);
                if let Some(state) = named.and_then(|index| self.faults.get_mut(index)) {
                    state.lifted = true;
                }
                if self.faults.iter().all(|state| state.lifted) {
                    self.diagnosed = true;
                    self.reach(Phase::Recovering);
                    if self.rules.referee_repairs {
                        self.lift();
                    }
                }
            }
            DiagnosisOutcome::Partial => {
                if let Some(index) = self.half_named_fault(graded) {
                    self.detect(Some(index));
                }
                self.add(Side::Blue, graded_line, blue.partial_diagnosis);
                self.add(Side::Red, misled, red.misled_partial);
            }
            DiagnosisOutcome::Wrong => {
                self.add(Side::Blue, graded_line, blue.wrong_diagnosis);
                self.add(Side::Red, misled, red.misled_wrong);
            }
        }
    }

    /// The fault a correct diagnosis names: the first fault not lifted yet
    /// with its service and its kind, or else the first fault not lifted
    /// yet (events that do not match their answer sheet). `None` when the
    /// attack is not known.
    fn named_fault(&self, graded: &GradedDiagnosis) -> Option<usize> {
        let open = |state: &FaultState| !state.lifted;
        self.faults
            .iter()
            .position(|state| {
                open(state)
                    && state.fault.target == graded.diagnosis.service
                    && state.fault.kind == graded.diagnosis.kind
            })
            .or_else(|| self.faults.iter().position(open))
    }

    /// The fault a `partial` diagnosis detects: a fault not lifted yet on
    /// the service it names, when no fault of that service was detected
    /// before. Naming a service tells where a fault is, once.
    fn half_named_fault(&self, graded: &GradedDiagnosis) -> Option<usize> {
        let service = graded.diagnosis.service;
        let on_service = |state: &&FaultState| state.fault.target == service;
        if self
            .faults
            .iter()
            .filter(on_service)
            .any(|state| state.detected)
        {
            return None;
        }
        self.faults
            .iter()
            .position(|state| state.fault.target == service && !state.lifted)
    }

    /// Counts the detection of fault `index` of the attack (`None` for an
    /// attack that is not known), the first time Blue names its service.
    /// Each fault of a combined attack earns its own detection points; the
    /// round counts as detected once every fault is.
    fn detect(&mut self, index: Option<usize>) {
        let unknown = self.faults.is_empty();
        match index.and_then(|index| self.faults.get_mut(index)) {
            Some(state) if state.detected => return,
            Some(state) => state.detected = true,
            None if unknown && !self.unknown_detected => self.unknown_detected = true,
            None => return,
        }

        let elapsed_ms = self.attack_at.map(|attack_at| millis(attack_at, self.at));
        let points = self.rules.table.blue.detection.points(elapsed_ms);
        self.add(Side::Blue, Reason::Detection { elapsed_ms }, points);

        let every_fault = if self.faults.is_empty() {
            self.unknown_detected
        } else {
            self.faults.iter().all(|state| state.detected)
        };
        if every_fault {
            self.detected_at.get_or_insert(self.at);
        }
    }

    /// Counts the time the latest reading stands for, up to `until`: until
    /// the next reading, at most the hold of a reading. Only red readings
    /// after the attack count, and only those while the fault is active
    /// (not lifted, not repaired) earn Red points.
    fn count_readings_until(&mut self, until: Timestamp) {
        let (Some((read_at, health)), Some(from)) = (self.reading, self.counted_until) else {
            return;
        };
        if until <= from {
            return;
        }
        self.counted_until = Some(until);

        let Some(attack_at) = self.attack_at.filter(|_| health == SloHealth::Red) else {
            return;
        };
        let start = from.max(attack_at);
        let end = until.min(plus_millis(read_at, self.rules.table.readings.hold_ms));
        if end <= start {
            return;
        }

        let breached = millis(start, end);
        self.breached_total_ms = self.breached_total_ms.saturating_add(breached);
        if !self.breach_counts() {
            return;
        }
        self.breached_active_ms = self.breached_active_ms.saturating_add(breached);

        let points = self
            .rules
            .table
            .red
            .breach
            .points_for(self.breached_active_ms);
        let earned = points.saturating_sub(self.breach_points);
        self.breach_points = points;
        let reason = Reason::Breach {
            breached_ms: self.breached_active_ms,
        };
        self.add(Side::Red, reason, earned);
    }

    fn breached_enough(&self) -> bool {
        self.breached_total_ms >= self.rules.table.readings.effective_breach_ms
    }

    /// Settles how the round ended, once the end is reached and the outcome
    /// is known.
    fn settle(&mut self) {
        if self.outcome.is_some() || self.ended_at.is_none() {
            return;
        }
        let Some(outcome) = self.told_outcome.or_else(|| self.derived_outcome()) else {
            return;
        };
        self.outcome = Some(outcome);

        let blue = self.rules.table.blue;
        let red = self.rules.table.red;
        // A stopped round was cut short: its attack is not judged, whatever
        // it had time to do.
        let attacked = matches!(
            outcome,
            Outcome::Recovered
                | Outcome::InProgressTimedOut
                | Outcome::RecoveringTimedOut
                | Outcome::Parried
        );
        let effective = attacked
            .then(|| self.attack_at.map(|_| self.breached_enough()))
            .flatten();
        self.effective = effective;

        if effective == Some(false) {
            self.add(Side::Red, Reason::IneffectiveAttack, red.ineffective_attack);
        }
        match outcome {
            Outcome::Recovered => {
                if effective == Some(true) {
                    let elapsed_ms = self.recovery_ms();
                    let points = blue.recovery.points(elapsed_ms);
                    self.add(Side::Blue, Reason::Recovery { elapsed_ms }, points);
                }
            }
            Outcome::OpenTimedOut => {}
            Outcome::AttackTimedOut => self.add(Side::Red, Reason::Forfeit, red.forfeit),
            Outcome::InProgressTimedOut => {
                self.add(Side::Blue, Reason::Undiagnosed, blue.undiagnosed);
                if effective == Some(true) {
                    self.add(Side::Red, Reason::Win, red.win);
                }
            }
            Outcome::RecoveringTimedOut => {
                if effective == Some(true) {
                    self.add(Side::Red, Reason::Win, red.win);
                }
            }
            // Nobody won or lost: the points earned until the stop stand,
            // and the end adds none.
            Outcome::Stopped => {}
            // The defences absorbed the fault: Blue wins the round, and an
            // attack that did no harm is scored like any ineffective one.
            Outcome::Parried => {}
        }
    }

    /// The outcome the events tell, if they do.
    ///
    /// A round that ended in `open` timed out there; a round stopped there
    /// scores the same, nothing. After `open` the winner of `round.finished`
    /// tells: it is the winner of the timeout of the furthest phase, or none
    /// for a round the operator stopped. Until it is walked nothing is
    /// settled.
    fn derived_outcome(&self) -> Option<Outcome> {
        if self.furthest == Phase::Open {
            return Some(Outcome::OpenTimedOut);
        }
        if !self.announced {
            return None;
        }
        let Some(winner) = self.winner else {
            return Some(Outcome::Stopped);
        };
        match self.furthest {
            Phase::Open => Some(Outcome::OpenTimedOut),
            Phase::Attack => Some(Outcome::AttackTimedOut),
            Phase::InProgress => match winner {
                Side::Blue => Some(Outcome::Parried),
                Side::Red => Some(Outcome::InProgressTimedOut),
            },
            Phase::Recovering => match winner {
                Side::Blue => Some(Outcome::Recovered),
                Side::Red => Some(Outcome::RecoveringTimedOut),
            },
            Phase::Finished => None,
        }
    }

    fn recovery_ms(&self) -> Option<u64> {
        let (attack_at, ended_at) = (self.attack_at?, self.ended_at?);
        (self.outcome == Some(Outcome::Recovered)).then(|| millis(attack_at, ended_at))
    }

    fn add(&mut self, side: Side, reason: Reason, points: i32) {
        if points == 0 {
            return;
        }
        let total = match side {
            Side::Red => &mut self.score.red,
            Side::Blue => &mut self.score.blue,
        };
        *total = total.saturating_add(points);
        self.lines.push(ScoreLine {
            seq: self.seq,
            at: self.at,
            side,
            reason,
            points,
        });
    }

    fn ignore(&mut self, why: IgnoredBecause) {
        self.ignored.push(Ignored { seq: self.seq, why });
    }

    fn finish(mut self) -> RoundScore {
        self.ignored
            .sort_by_key(|ignored| (ignored.seq, ignored.why));

        let attack_effective = match self.outcome {
            Some(_) => self.effective,
            None => (self.attack_at.is_some() && self.breached_enough()).then_some(true),
        };
        let detection_ms = self
            .attack_at
            .zip(self.detected_at)
            .map(|(attack_at, detected_at)| millis(attack_at, detected_at));

        RoundScore {
            score: self.score,
            recovery_ms: self.recovery_ms(),
            lines: self.lines,
            steps: self.steps,
            outcome: self.outcome,
            attack_applied_at: self.attack_at,
            detected_at: self.detected_at,
            detection_ms,
            breached_ms: self.breached_active_ms,
            attack_effective,
            useless_calls: self.useless,
            ignored: self.ignored,
        }
    }
}

/// The service an action is applied to, or `None` when the call is not an
/// action with readable arguments.
fn action_target(call: &ToolCall) -> Option<Service> {
    match ToolArgs::parse(&call.tool, &call.args).ok()? {
        ToolArgs::Restart(args) => Some(args.service),
        ToolArgs::Scale(args) => Some(args.service),
        ToolArgs::Rollback(args) => Some(args.service),
        ToolArgs::SetMemoryLimit(args) => Some(args.service),
        _ => None,
    }
}

const fn side_index(side: Side) -> usize {
    match side {
        Side::Red => 0,
        Side::Blue => 1,
    }
}

/// Milliseconds from `from` to `to`; zero when `to` is earlier.
fn millis(from: Timestamp, to: Timestamp) -> u64 {
    u64::try_from((to - from).num_milliseconds()).unwrap_or_default()
}

/// `at` plus `ms` milliseconds, or the latest instant when that is too far.
fn plus_millis(at: Timestamp, ms: u64) -> Timestamp {
    i64::try_from(ms)
        .ok()
        .and_then(TimeDelta::try_milliseconds)
        .and_then(|delta| at.checked_add_signed(delta))
        .unwrap_or(Timestamp::MAX_UTC)
}
