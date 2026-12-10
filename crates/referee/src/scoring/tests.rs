//! Scenario tests of [`score_round`]: one row per situation of a round, the
//! breakdown and the step-by-step score of a replay, the robustness rules,
//! and the properties every scoring must keep.
//!
//! The numbers in the expectations come from the default table; each row
//! says how they add up.

use std::collections::{BTreeMap, BTreeSet};

use chrono::TimeDelta;
use common::{
    AgentText, Attack, Diagnosis, DiagnosisOutcome, Event, EventPayload, Fault, FaultKind,
    GradedDiagnosis, LlmUsage, Phase, PhaseChange, RefusalReason, Round, Score, ScoreUpdate,
    Service, Side, SloSample, Timestamp, ToolCall, ToolCallId, ToolName, ToolResult, ToolVerdict,
};
use serde_json::{json, Value};

use super::{
    score_round, Ignored, IgnoredBecause, Reason, RoundScore, ScoringRules, SloThresholds,
};
use crate::round::Outcome;

use DiagnosisOutcome::{Correct, Partial, Wrong};

const ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
const OTHER_ROUND: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d99";
const TOURNAMENT: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";

/// When every test round is opened.
fn start() -> Timestamp {
    "2026-12-07T14:45:00Z".parse().unwrap()
}

/// `ms` milliseconds after the round was opened.
fn at(ms: u64) -> Timestamp {
    start() + TimeDelta::milliseconds(i64::try_from(ms).unwrap())
}

/// Seconds, in milliseconds.
const fn s(seconds: u64) -> u64 {
    seconds * 1_000
}

fn rules() -> ScoringRules {
    ScoringRules::standard()
}

fn score(red: i32, blue: i32) -> Score {
    Score { red, blue }
}

/// What a reading of the SLO series shows. `Empty` has no value at all: the
/// query failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    Green,
    Red,
    Empty,
}

fn sample(reading: Reading) -> SloSample {
    let (error_rate, latency) = match reading {
        Reading::Green => (Some(0.0), Some(69.0)),
        Reading::Red => (Some(0.041), Some(660.0)),
        Reading::Empty => (None, None),
    };
    SloSample {
        gateway_error_rate: error_rate,
        gateway_latency_p95_ms: latency,
        service_latency_p95_ms: BTreeMap::new(),
    }
}

fn round(phase: Phase, winner: Option<Side>, finished_at: Option<Timestamp>) -> Round {
    Round {
        id: ROUND.parse().unwrap(),
        tournament_id: TOURNAMENT.parse().unwrap(),
        number: 7,
        phase,
        score: Score::default(),
        winner,
        opened_at: start(),
        finished_at,
    }
}

fn attack(kind: FaultKind, target: Service) -> Attack {
    Attack {
        kind,
        target,
        intensity: None,
        justification: "test".to_owned(),
        second: None,
    }
}

/// The combined attack of the tests: `network_latency` on `notifier` and
/// `http_error` on `tasks`.
fn combined() -> Attack {
    Attack {
        second: Some(Fault {
            kind: FaultKind::HttpError,
            target: Service::Tasks,
            intensity: None,
        }),
        ..attack(FaultKind::NetworkLatency, Service::Notifier)
    }
}

fn graded(
    service: Service,
    kind: FaultKind,
    outcome: DiagnosisOutcome,
    attempt: u8,
) -> GradedDiagnosis {
    GradedDiagnosis {
        diagnosis: Diagnosis { service, kind },
        outcome,
        attempt,
        attempts_left: 3_u8.saturating_sub(attempt),
    }
}

fn call_id(n: u128) -> ToolCallId {
    format!("0193a0c2-7d1e-7b3a-9c4f-{n:012x}").parse().unwrap()
}

/// A round written as payloads at given times. [`Script::events`] orders
/// them by time (in the order they were written when the time is the same)
/// and numbers them from 1.
#[derive(Debug, Clone)]
struct Script {
    timed: Vec<(u64, EventPayload)>,
    calls: u128,
}

impl Script {
    /// A round opened at 0.
    fn new() -> Self {
        let mut script = Self {
            timed: Vec::new(),
            calls: 0,
        };
        script.push(0, EventPayload::RoundOpened(round(Phase::Open, None, None)));
        script
    }

    fn push(&mut self, ms: u64, payload: EventPayload) -> &mut Self {
        self.timed.push((ms, payload));
        self
    }

    fn phase(&mut self, ms: u64, phase: Phase) -> &mut Self {
        self.push(ms, EventPayload::RoundPhase(PhaseChange { phase }))
    }

    /// The attack is applied: the round enters `in_progress`, then the
    /// answer sheet is published.
    fn attack(&mut self, ms: u64, kind: FaultKind, target: Service) -> &mut Self {
        self.phase(ms, Phase::InProgress)
            .push(ms, EventPayload::RedAttack(attack(kind, target)))
    }

    /// A combined attack is applied: `network_latency` on `notifier` and
    /// `http_error` on `tasks`.
    fn combined_attack(&mut self, ms: u64) -> &mut Self {
        self.phase(ms, Phase::InProgress)
            .push(ms, EventPayload::RedAttack(combined()))
    }

    fn reading(&mut self, ms: u64, reading: Reading) -> &mut Self {
        self.push(ms, EventPayload::SloSample(sample(reading)))
    }

    /// One reading every 2 s, from `from` seconds included to `to` excluded.
    fn readings(&mut self, from: u64, to: u64, reading: Reading) -> &mut Self {
        for second in (from..to).step_by(2) {
            self.reading(s(second), reading);
        }
        self
    }

    fn call(
        &mut self,
        ms: u64,
        side: Side,
        tool: ToolName,
        args: Value,
        verdict: ToolVerdict,
    ) -> ToolCallId {
        self.calls += 1;
        let id = call_id(self.calls);
        let call = ToolCall {
            id,
            side,
            tool,
            args: args.as_object().cloned().unwrap(),
            verdict,
        };
        self.push(ms, EventPayload::ToolCall(call));
        id
    }

    fn result(
        &mut self,
        ms: u64,
        call_id: ToolCallId,
        is_error: bool,
        diagnosis: Option<GradedDiagnosis>,
    ) -> &mut Self {
        let result = ToolResult {
            call_id,
            output: "ok".to_owned(),
            is_error,
            diagnosis,
        };
        self.push(ms, EventPayload::ToolResult(result))
    }

    /// An allowed observation of Blue and its result.
    fn observe(&mut self, ms: u64, tool: ToolName) -> &mut Self {
        let id = self.call(ms, Side::Blue, tool, json!({}), ToolVerdict::Allowed);
        self.result(ms, id, false, None)
    }

    /// An allowed action of Blue on `service`, which ran without error.
    fn act(&mut self, ms: u64, tool: ToolName, service: Service) -> ToolCallId {
        let id = self.call(
            ms,
            Side::Blue,
            tool,
            action_args(service),
            ToolVerdict::Allowed,
        );
        self.result(ms, id, false, None);
        id
    }

    fn refuse(&mut self, ms: u64, side: Side, tool: ToolName, reason: RefusalReason) -> ToolCallId {
        let verdict = ToolVerdict::Refused {
            reason,
            message: "refused".to_owned(),
        };
        self.call(ms, side, tool, json!({}), verdict)
    }

    /// A declaration of Blue and its grade.
    fn declare(
        &mut self,
        ms: u64,
        service: Service,
        kind: FaultKind,
        outcome: DiagnosisOutcome,
        attempt: u8,
    ) -> ToolCallId {
        let args = serde_json::to_value(Diagnosis { service, kind }).unwrap();
        let id = self.call(
            ms,
            Side::Blue,
            ToolName::Declare,
            args,
            ToolVerdict::Allowed,
        );
        let grade = graded(service, kind, outcome, attempt);
        self.result(ms, id, false, Some(grade));
        id
    }

    /// The round enters `finished`, then `round.finished` is published.
    fn finish(&mut self, ms: u64, winner: Option<Side>) -> &mut Self {
        let finished = round(Phase::Finished, winner, Some(at(ms)));
        self.phase(ms, Phase::Finished)
            .push(ms, EventPayload::RoundFinished(finished))
    }

    fn events(&self) -> Vec<Event> {
        let mut timed: Vec<&(u64, EventPayload)> = self.timed.iter().collect();
        timed.sort_by_key(|(ms, _)| *ms);

        (1..)
            .zip(timed)
            .map(|(seq, (ms, payload))| Event {
                seq,
                at: at(*ms),
                round_id: ROUND.parse().unwrap(),
                payload: payload.clone(),
            })
            .collect()
    }

    /// The times of everything but the readings: where an extra event is
    /// worth trying.
    fn moments(&self) -> BTreeSet<u64> {
        self.timed
            .iter()
            .filter(|(_, payload)| !matches!(payload, EventPayload::SloSample(_)))
            .map(|(ms, _)| *ms)
            .chain((0..=330).step_by(30).map(s))
            .collect()
    }
}

/// The arguments of an action on `service`, valid for the four actions.
fn action_args(service: Service) -> Value {
    json!({ "service": service, "replicas": 2, "limit_mib": 512 })
}

// The rounds of the tests. Blue acts at odd seconds and the referee reads
// the SLOs at even seconds, so that nothing happens at the same instant.

/// `network_latency` on `notifier`, applied at 10 s; Blue declares it
/// correctly at 61 s and the SLOs are back to green at 101 s.
fn quick_fix() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 20, Reading::Green)
        .readings(20, 80, Reading::Red)
        .readings(80, 102, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::NetworkLatency, Service::Notifier)
        .observe(s(41), ToolName::Promql);
    round.declare(
        s(61),
        Service::Notifier,
        FaultKind::NetworkLatency,
        Correct,
        1,
    );
    round
        .phase(s(61), Phase::Recovering)
        .finish(s(101), Some(Side::Blue));
    round
}

/// The lost round of the Replay mockup: `packet_loss` on `notifier`, a
/// useless restart, two `partial` and one `wrong` declaration, and the
/// round times out.
fn lost_round() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 14, Reading::Green)
        .readings(14, 304, Reading::Red)
        .phase(s(2), Phase::Attack)
        .attack(s(4), FaultKind::PacketLoss, Service::Notifier)
        .observe(s(41), ToolName::Promql)
        .observe(s(65), ToolName::Logs);
    round.act(s(93), ToolName::Restart, Service::Tasks);
    round.declare(s(131), Service::Tasks, FaultKind::PacketLoss, Partial, 1);
    round.observe(s(195), ToolName::Pods);
    round.declare(s(261), Service::Tasks, FaultKind::NetworkLatency, Wrong, 2);
    round.declare(s(291), Service::Tasks, FaultKind::PacketLoss, Partial, 3);
    round.finish(s(304), Some(Side::Red));
    round
}

/// `bad_config` on `tasks`, declared correctly, but the SLOs never come
/// back: `recovering` times out.
fn slow_recovery() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 20, Reading::Green)
        .readings(20, 242, Reading::Red)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::BadConfig, Service::Tasks);
    round.declare(s(61), Service::Tasks, FaultKind::BadConfig, Correct, 1);
    round
        .phase(s(61), Phase::Recovering)
        .finish(s(241), Some(Side::Red));
    round
}

/// The combined attack applied at 10 s; Blue names `http_error` on `tasks`
/// at 41 s, then `network_latency` on `notifier` at 81 s, and the SLOs are
/// back to green at 121 s.
fn combined_both_found() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 20, Reading::Green)
        .readings(20, 120, Reading::Red)
        .readings(120, 122, Reading::Green)
        .phase(s(5), Phase::Attack)
        .combined_attack(s(10));
    round.declare(s(41), Service::Tasks, FaultKind::HttpError, Correct, 1);
    round.declare(
        s(81),
        Service::Notifier,
        FaultKind::NetworkLatency,
        Correct,
        2,
    );
    round
        .phase(s(81), Phase::Recovering)
        .finish(s(121), Some(Side::Blue));
    round
}

/// The same faults named the other way round, the first one after a
/// `partial` that names its service.
fn combined_other_order() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 20, Reading::Green)
        .readings(20, 120, Reading::Red)
        .readings(120, 122, Reading::Green)
        .phase(s(5), Phase::Attack)
        .combined_attack(s(10));
    round.declare(s(31), Service::Notifier, FaultKind::PacketLoss, Partial, 1);
    round.declare(
        s(41),
        Service::Notifier,
        FaultKind::NetworkLatency,
        Correct,
        2,
    );
    round.declare(s(81), Service::Tasks, FaultKind::HttpError, Correct, 3);
    round
        .phase(s(81), Phase::Recovering)
        .finish(s(121), Some(Side::Blue));
    round
}

/// The combined attack; Blue names `http_error` on `tasks` at 41 s and
/// never finds the latency: the SLOs stay red and the round times out.
fn combined_one_missed() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 20, Reading::Green)
        .readings(20, 304, Reading::Red)
        .phase(s(5), Phase::Attack)
        .combined_attack(s(10));
    round.declare(s(41), Service::Tasks, FaultKind::HttpError, Correct, 1);
    round.declare(s(101), Service::Tasks, FaultKind::CpuStress, Partial, 2);
    round.finish(s(304), Some(Side::Red));
    round
}

/// The combined attack; Blue restarts `tasks` at 31 s, which repairs the
/// errors and not the latency, then restarts it again, uselessly, and
/// names both faults.
fn combined_repair() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 20, Reading::Green)
        .readings(20, 100, Reading::Red)
        .readings(100, 102, Reading::Green)
        .phase(s(5), Phase::Attack)
        .combined_attack(s(10));
    round.act(s(31), ToolName::Restart, Service::Tasks);
    round.act(s(35), ToolName::Restart, Service::Tasks);
    round.declare(s(41), Service::Tasks, FaultKind::HttpError, Correct, 1);
    round.declare(
        s(61),
        Service::Notifier,
        FaultKind::NetworkLatency,
        Correct,
        2,
    );
    round
        .phase(s(61), Phase::Recovering)
        .finish(s(101), Some(Side::Blue));
    round
}

/// Red applies no attack: `attack` times out.
fn forfeit() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 66, Reading::Green)
        .phase(s(5), Phase::Attack)
        .finish(s(65), Some(Side::Blue));
    round
}

/// The target is never calm: `open` times out. The red readings are before
/// any attack.
fn calm_timed_out() -> Script {
    let mut round = Script::new();
    round.readings(0, 60, Reading::Red).finish(s(60), None);
    round
}

/// `pod_kill` on `gateway` that never shows in the SLOs; Blue declares a
/// wrong diagnosis and the round times out.
fn invisible_fault_missed() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 310, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::PodKill, Service::Gateway);
    round.declare(s(101), Service::Tasks, FaultKind::CpuStress, Wrong, 1);
    round.finish(s(310), Some(Side::Red));
    round
}

/// The same invisible fault, found by Blue from the pods.
fn invisible_fault_found() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 58, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::PodKill, Service::Gateway)
        .observe(s(41), ToolName::Pods);
    round.declare(s(51), Service::Gateway, FaultKind::PodKill, Correct, 1);
    round
        .phase(s(51), Phase::Recovering)
        .finish(s(57), Some(Side::Blue));
    round
}

/// `http_error` on `gateway`: the same `partial` declaration twice, then
/// the correct one at the last attempt.
fn last_attempt() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 18, Reading::Green)
        .readings(18, 110, Reading::Red)
        .readings(110, 116, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::HttpError, Service::Gateway);
    round.declare(s(41), Service::Tasks, FaultKind::HttpError, Partial, 1);
    round.declare(s(51), Service::Tasks, FaultKind::HttpError, Partial, 2);
    round.declare(s(81), Service::Gateway, FaultKind::HttpError, Correct, 3);
    round
        .phase(s(81), Phase::Recovering)
        .finish(s(115), Some(Side::Blue));
    round
}

/// `scale_to_zero` on `tasks`: a restart that repairs nothing, a scale of
/// the wrong service, the repair, a scale after the repair, then the
/// correct declaration.
fn actions() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 14, Reading::Green)
        .readings(14, 66, Reading::Red)
        .readings(66, 82, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::ScaleToZero, Service::Tasks);
    round.act(s(31), ToolName::Restart, Service::Tasks);
    round.act(s(41), ToolName::Scale, Service::Notifier);
    round.act(s(51), ToolName::Scale, Service::Tasks);
    round.act(s(61), ToolName::Scale, Service::Tasks);
    round.declare(s(71), Service::Tasks, FaultKind::ScaleToZero, Correct, 1);
    round
        .phase(s(71), Phase::Recovering)
        .finish(s(81), Some(Side::Blue));
    round
}

/// The quick fix with a refused call of Red and five refused calls of Blue,
/// one of them to a tool outside the catalogue.
fn refusals() -> Script {
    let mut round = quick_fix();
    let other = || ToolName::Other("exec".to_owned());
    round.refuse(s(7), Side::Red, other(), RefusalReason::ToolNotAllowed);
    let refused = [
        (ToolName::Scale, RefusalReason::OutOfBounds),
        (ToolName::Logs, RefusalReason::InvalidArguments),
        (other(), RefusalReason::ToolNotAllowed),
        (ToolName::Restart, RefusalReason::ActionLimitReached),
        (ToolName::Pods, RefusalReason::CallBudgetExhausted),
    ];
    for (second, (tool, reason)) in (21..).step_by(2).zip(refused) {
        round.refuse(s(second), Side::Blue, tool, reason);
    }
    round
}

/// `network_latency` on `tasks` with holes in the readings: a red reading
/// followed by 20 s without any, then readings that say nothing.
fn gaps() -> Script {
    let mut round = Script::new();
    round
        .readings(0, 20, Reading::Green)
        .reading(s(20), Reading::Red)
        .reading(s(40), Reading::Red)
        .reading(s(42), Reading::Empty)
        .reading(s(44), Reading::Empty)
        .reading(s(46), Reading::Red)
        .reading(s(48), Reading::Red)
        .readings(50, 72, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::NetworkLatency, Service::Tasks);
    round.declare(s(61), Service::Tasks, FaultKind::NetworkLatency, Correct, 1);
    round
        .phase(s(61), Phase::Recovering)
        .finish(s(71), Some(Side::Blue));
    round
}

/// `pod_kill` on `gateway` seen by `red` readings from 20 s on, for
/// `red_readings` readings; Blue declares it correctly at 61 s.
fn short_breach(red_readings: u64) -> Script {
    let mut round = Script::new();
    let red_until = 20 + 2 * red_readings;
    round
        .readings(0, 20, Reading::Green)
        .readings(20, red_until, Reading::Red)
        .readings(red_until, 72, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::PodKill, Service::Gateway);
    round.declare(s(61), Service::Gateway, FaultKind::PodKill, Correct, 1);
    round
        .phase(s(61), Phase::Recovering)
        .finish(s(71), Some(Side::Blue));
    round
}

/// The quick fix ended from `recovering`, without the `round.finished` that
/// says who won.
fn ended_without_winner() -> Script {
    let mut round = quick_fix();
    round
        .timed
        .retain(|(_, payload)| !matches!(payload, EventPayload::RoundFinished(_)));
    round
}

/// `script` cut at `ms`, when the operator stops its tournament: the events
/// up to then, and the end of a round stopped there, without a winner.
fn stopped_at(script: Script, ms: u64) -> Script {
    let mut round = script;
    round.timed.retain(|(time, payload)| {
        *time <= ms
            && !matches!(
                payload,
                EventPayload::RoundFinished(_)
                    | EventPayload::RoundPhase(PhaseChange {
                        phase: Phase::Finished
                    })
            )
    });
    round.finish(ms, None);
    round
}

/// Every round above, by name.
fn scenarios() -> Vec<(&'static str, Script)> {
    vec![
        ("quick fix", quick_fix()),
        ("lost round", lost_round()),
        ("combined, both found", combined_both_found()),
        ("combined, the other order", combined_other_order()),
        ("combined, one missed", combined_one_missed()),
        ("combined, a repair", combined_repair()),
        ("slow recovery", slow_recovery()),
        ("forfeit", forfeit()),
        ("calm timed out", calm_timed_out()),
        ("invisible fault missed", invisible_fault_missed()),
        ("invisible fault found", invisible_fault_found()),
        ("last attempt", last_attempt()),
        ("actions", actions()),
        ("refusals", refusals()),
        ("gaps", gaps()),
        ("one red reading", short_breach(1)),
        ("two red readings", short_breach(2)),
        ("ended without winner", ended_without_winner()),
        ("stopped in attack", stopped_at(forfeit(), s(30))),
        ("stopped in progress", stopped_at(lost_round(), s(140))),
        (
            "stopped while recovering",
            stopped_at(slow_recovery(), s(100)),
        ),
    ]
}

/// The score of the last step at or before `ms`.
fn score_at(scored: &RoundScore, ms: u64) -> Score {
    scored
        .steps
        .iter()
        .take_while(|step| step.at <= at(ms))
        .last()
        .map_or_else(Score::default, |step| step.score)
}

/// One situation of a round and what its scoring must give.
struct Case {
    name: &'static str,
    events: fn() -> Vec<Event>,
    told: Option<Outcome>,
    outcome: Option<Outcome>,
    score: Score,
    detection_ms: Option<u64>,
    recovery_ms: Option<u64>,
    useless: u32,
    effective: Option<bool>,
}

/// The rounds of a combined attack and what their scoring must give.
fn combined_cases() -> [Case; 4] {
    [
        // Blue: each fault detected when named, after 31 s (30 - 3) and
        // 71 s (30 - 7), two correct 50 + 50, back to green after 111 s
        // (40 - 11) = 179. Red: breached from 20 s until the last fault is
        // lifted at 81 s, 61 s = 10. The round is detected when its last
        // fault is.
        Case {
            name: "combined, both faults named",
            events: || combined_both_found().events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(10, 179),
            detection_ms: Some(71_000),
            recovery_ms: Some(111_000),
            useless: 0,
            effective: Some(true),
        },
        // Blue: the partial names the service of the latency at 31 s
        // (detection 30 - 2 = 28, partial -5), correct 50, then the errors
        // at 81 s (detection 30 - 7 = 23, correct 50), back to green after
        // 111 s (29) = 175. Red: breach 10, misled 5 = 15.
        Case {
            name: "combined, named the other way round",
            events: || combined_other_order().events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(15, 175),
            detection_ms: Some(71_000),
            recovery_ms: Some(111_000),
            useless: 0,
            effective: Some(true),
        },
        // Blue: detection of the errors 27, correct 50, partial -5 (on
        // `tasks`, whose fault was detected already: no detection),
        // undiagnosed -20 = 52. Red: breached from 20 s to the end at 304 s
        // while the latency stays, 284 s = 47, misled 5, win 40 = 92. The
        // round is not detected: one of its faults never was.
        Case {
            name: "combined, one fault never found",
            events: || combined_one_missed().events(),
            told: None,
            outcome: Some(Outcome::InProgressTimedOut),
            score: score(92, 52),
            detection_ms: None,
            recovery_ms: None,
            useless: 0,
            effective: Some(true),
        },
        // Blue: the first restart repairs the errors (detection 30 - 2 =
        // 28), the second one is useless (-10), correct 50 twice, the
        // latency detected when named at 61 s (30 - 5 = 25), back to green
        // after 91 s (40 - 9 = 31) = 174. Red: breached from 20 s to 61 s,
        // 41 s = 6: the latency stays active after the repair.
        Case {
            name: "combined, one fault repaired",
            events: || combined_repair().events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(6, 174),
            detection_ms: Some(51_000),
            recovery_ms: Some(91_000),
            useless: 1,
            effective: Some(true),
        },
    ]
}

#[test]
fn every_situation_of_a_round_scores_as_the_table_says() {
    let cases = [
        // Blue: detection after 51 s (30 - 5) + correct 50 + back to green
        // after 91 s (40 - 9) = 106. Red: breached from 20 s to the
        // declaration at 61 s, 41 s = 6.
        Case {
            name: "correct at the first attempt, recovered",
            events: || quick_fix().events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(6, 106),
            detection_ms: Some(51_000),
            recovery_ms: Some(91_000),
            useless: 0,
            effective: Some(true),
        },
        // Blue: useless -10, partial -5, wrong -15, partial -5,
        // undiagnosed -20 = -55. Red: breached 290 s = 48, misled
        // 5 + 10 + 5, win 40 = 108. A partial on the wrong service is no
        // detection.
        Case {
            name: "the lost round of the replay mockup",
            events: || lost_round().events(),
            told: None,
            outcome: Some(Outcome::InProgressTimedOut),
            score: score(108, -55),
            detection_ms: None,
            recovery_ms: None,
            useless: 1,
            effective: Some(true),
        },
        // Blue: detection 25 + correct 50, no recovery. Red: 6 + win 40.
        Case {
            name: "recovering timed out",
            events: || slow_recovery().events(),
            told: None,
            outcome: Some(Outcome::RecoveringTimedOut),
            score: score(46, 75),
            detection_ms: Some(51_000),
            recovery_ms: None,
            useless: 0,
            effective: Some(true),
        },
        Case {
            name: "attack timed out: Red forfeits",
            events: || forfeit().events(),
            told: None,
            outcome: Some(Outcome::AttackTimedOut),
            score: score(-40, 0),
            detection_ms: None,
            recovery_ms: None,
            useless: 0,
            effective: None,
        },
        Case {
            name: "open timed out: nothing happened",
            events: || calm_timed_out().events(),
            told: None,
            outcome: Some(Outcome::OpenTimedOut),
            score: score(0, 0),
            detection_ms: None,
            recovery_ms: None,
            useless: 0,
            effective: None,
        },
        // Blue: wrong -15, undiagnosed -20. Red: misled 10, ineffective
        // -20, and no win bonus without an effect.
        Case {
            name: "an attack without effect that Blue misses",
            events: || invisible_fault_missed().events(),
            told: None,
            outcome: Some(Outcome::InProgressTimedOut),
            score: score(-10, -35),
            detection_ms: None,
            recovery_ms: None,
            useless: 0,
            effective: Some(false),
        },
        // Blue: detection after 41 s (26) + correct 50, nothing for a
        // recovery from no breach. Red: ineffective -20.
        Case {
            name: "an attack without effect that Blue finds",
            events: || invisible_fault_found().events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(-20, 76),
            detection_ms: Some(41_000),
            recovery_ms: Some(47_000),
            useless: 0,
            effective: Some(false),
        },
        // Blue: partial -5 twice, detection after 71 s (23) + correct 50,
        // back to green after 105 s (30) = 93. Red: breached 63 s = 10,
        // misled 5 twice = 20.
        Case {
            name: "the same partial declaration twice, correct at the last attempt",
            events: || last_attempt().events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(20, 93),
            detection_ms: Some(71_000),
            recovery_ms: Some(105_000),
            useless: 0,
            effective: Some(true),
        },
        // Blue: three useless actions -30, detection by the repair after
        // 41 s (26), correct 50, back to green after 71 s (33) = 79. Red:
        // breached from 14 s to the repair at 51 s, 37 s = 6; the red
        // readings after the repair are the lag of the series.
        Case {
            name: "useless actions around the repair",
            events: || actions().events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(6, 79),
            detection_ms: Some(41_000),
            recovery_ms: Some(71_000),
            useless: 3,
            effective: Some(true),
        },
        // The quick fix, with -5 for each of the first four refused calls
        // of Blue (the fifth is free) and -5 for Red's.
        Case {
            name: "refused calls",
            events: || refusals().events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(1, 86),
            detection_ms: Some(51_000),
            recovery_ms: Some(91_000),
            useless: 0,
            effective: Some(true),
        },
        // Breached 3 s (a reading stands for 3 s at most) + 2 + 2 + 2 = 9 s,
        // nothing for the readings that say nothing: Red 1. Blue: 25 + 50
        // + back to green after 61 s (34) = 109.
        Case {
            name: "missing and empty readings",
            events: || gaps().events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(1, 109),
            detection_ms: Some(51_000),
            recovery_ms: Some(61_000),
            useless: 0,
            effective: Some(true),
        },
        // One red reading is 2 s of breach: not effective. Blue gets no
        // recovery, Red the penalty.
        Case {
            name: "one red reading is not an effect",
            events: || short_breach(1).events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(-20, 75),
            detection_ms: Some(51_000),
            recovery_ms: Some(61_000),
            useless: 0,
            effective: Some(false),
        },
        // Two red readings in a row are 4 s: effective, though too short to
        // earn Red a point.
        Case {
            name: "two red readings are an effect",
            events: || short_breach(2).events(),
            told: None,
            outcome: Some(Outcome::Recovered),
            score: score(0, 109),
            detection_ms: Some(51_000),
            recovery_ms: Some(61_000),
            useless: 0,
            effective: Some(true),
        },
        // From `recovering`, the events alone do not say how the round
        // ended: nothing is settled.
        Case {
            name: "ended from recovering without a winner",
            events: || ended_without_winner().events(),
            told: None,
            outcome: None,
            score: score(6, 75),
            detection_ms: Some(51_000),
            recovery_ms: None,
            useless: 0,
            effective: Some(true),
        },
        Case {
            name: "ended from recovering, recovered according to the caller",
            events: || ended_without_winner().events(),
            told: Some(Outcome::Recovered),
            outcome: Some(Outcome::Recovered),
            score: score(6, 106),
            detection_ms: Some(51_000),
            recovery_ms: Some(91_000),
            useless: 0,
            effective: Some(true),
        },
        Case {
            name: "ended from recovering, timed out according to the caller",
            events: || ended_without_winner().events(),
            told: Some(Outcome::RecoveringTimedOut),
            outcome: Some(Outcome::RecoveringTimedOut),
            score: score(46, 75),
            detection_ms: Some(51_000),
            recovery_ms: None,
            useless: 0,
            effective: Some(true),
        },
        // The caller's outcome is only read at the end of the round.
        Case {
            name: "a round being played, with an outcome given too early",
            events: || {
                let events = quick_fix().events();
                events.into_iter().filter(|e| e.at <= at(s(50))).collect()
            },
            told: Some(Outcome::InProgressTimedOut),
            outcome: None,
            score: score(5, 0),
            detection_ms: None,
            recovery_ms: None,
            useless: 0,
            effective: Some(true),
        },
    ];

    for case in cases.into_iter().chain(combined_cases()) {
        let scored = score_round(&(case.events)(), case.told, &rules());

        assert_eq!(scored.outcome, case.outcome, "{}: outcome", case.name);
        assert_eq!(scored.score, case.score, "{}: score", case.name);
        assert_eq!(
            scored.detection_ms, case.detection_ms,
            "{}: detection",
            case.name
        );
        assert_eq!(
            scored.recovery_ms, case.recovery_ms,
            "{}: recovery",
            case.name
        );
        assert_eq!(
            scored.useless_actions(),
            case.useless,
            "{}: useless actions",
            case.name
        );
        assert_eq!(
            scored.attack_effective, case.effective,
            "{}: effective",
            case.name
        );
        assert_eq!(scored.ignored, [], "{}: ignored", case.name);
    }
}

#[test]
fn a_stopped_round_keeps_the_points_earned_until_the_stop_and_its_end_adds_none() {
    let cases = [
        // In Red's turn: no forfeit.
        ("attack", forfeit(), s(30), Outcome::Stopped),
        // While Blue investigates: no penalty for Blue, no win for Red, and
        // the attack is not judged.
        ("in_progress", lost_round(), s(140), Outcome::Stopped),
        // While the SLOs come back: no recovery, no win.
        ("recovering", slow_recovery(), s(100), Outcome::Stopped),
        // Before the calm: nothing, which the events alone read as a
        // timeout of `open`, for the same points.
        ("open", calm_timed_out(), s(30), Outcome::OpenTimedOut),
    ];

    for (phase, full, ms, derived) in cases {
        let before = score_at(&score_round(&full.events(), None, &rules()), ms);
        let events = stopped_at(full, ms).events();

        let replayed = score_round(&events, None, &rules());
        let told = score_round(&events, Some(Outcome::Stopped), &rules());

        assert_eq!(replayed.outcome, Some(derived), "{phase}");
        assert_eq!(told.outcome, Some(Outcome::Stopped), "{phase}");
        for scored in [&replayed, &told] {
            assert_eq!(scored.score, before, "{phase}");
            assert_eq!(scored.attack_effective, None, "{phase}");
            assert_eq!(scored.recovery_ms, None, "{phase}");
            assert_eq!(scored.ignored, [], "{phase}");
            assert!(
                scored.lines.iter().all(|line| !matches!(
                    line.reason,
                    Reason::Win
                        | Reason::Undiagnosed
                        | Reason::Forfeit
                        | Reason::Recovery { .. }
                        | Reason::IneffectiveAttack
                )),
                "{phase}: {:?}",
                scored.lines
            );
        }
    }
    // The points earned before the stop stand: Blue's mistakes, Red's
    // breach and the confusion it caused.
    let stopped = score_round(&stopped_at(lost_round(), s(140)).events(), None, &rules());
    assert_eq!(stopped.useless_actions(), 1);
    assert!(
        stopped.score.red > 0 && stopped.score.blue < 0,
        "{stopped:?}"
    );
}

#[test]
fn a_timeout_after_open_is_settled_by_the_winner_of_round_finished() {
    // Until `round.finished` says who won, a round that ended in `attack`
    // or `in_progress` could also have been stopped: nothing is settled.
    for script in [forfeit(), lost_round()] {
        let mut events = script.events();
        let finished = events
            .iter()
            .position(|event| matches!(event.payload, EventPayload::RoundFinished(_)))
            .unwrap();
        events.truncate(finished);

        let scored = score_round(&events, None, &rules());

        assert_eq!(scored.outcome, None);
        assert!(scored
            .lines
            .iter()
            .all(|line| !matches!(line.reason, Reason::Forfeit | Reason::Undiagnosed)));
    }
}

#[test]
fn the_breakdown_says_what_earned_or_cost_what_and_when() {
    let scored = score_round(&lost_round().events(), None, &rules());

    let settled: Vec<(u64, Side, Reason, i32)> = scored
        .lines
        .iter()
        .filter(|line| !matches!(line.reason, Reason::Breach { .. }))
        .map(|line| {
            let ms = u64::try_from((line.at - start()).num_milliseconds()).unwrap();
            (ms, line.side, line.reason, line.points)
        })
        .collect();
    let restart = call_id(3);
    let diagnosis = |attempt, outcome| Reason::Diagnosis { attempt, outcome };
    let misled = |attempt, outcome| Reason::Misled { attempt, outcome };

    assert_eq!(
        settled,
        [
            (
                s(93),
                Side::Blue,
                Reason::UselessAction { call: restart },
                -10
            ),
            (s(131), Side::Blue, diagnosis(1, Partial), -5),
            (s(131), Side::Red, misled(1, Partial), 5),
            (s(261), Side::Blue, diagnosis(2, Wrong), -15),
            (s(261), Side::Red, misled(2, Wrong), 10),
            (s(291), Side::Blue, diagnosis(3, Partial), -5),
            (s(291), Side::Red, misled(3, Partial), 5),
            (s(304), Side::Blue, Reason::Undiagnosed, -20),
            (s(304), Side::Red, Reason::Win, 40),
        ]
    );
    assert_eq!(scored.useless_calls, [restart]);
    assert!(scored.is_useless(restart));
    assert!(!scored.is_useless(call_id(1)));

    // Red earns its damage a point at a time, as the breach time grows.
    let breach: Vec<(i32, u64)> = scored
        .lines
        .iter()
        .filter_map(|line| match line.reason {
            Reason::Breach { breached_ms } => Some((line.points, breached_ms)),
            _ => None,
        })
        .collect();
    // The 48th point comes with the reading of 302 s (288 s of breach);
    // the last 2 s before the end earn nothing.
    assert_eq!(breach.len(), 48);
    assert!(breach.iter().all(|(points, _)| *points == 1));
    assert!(breach.windows(2).all(|pair| pair[0].1 < pair[1].1));
    assert_eq!(breach.first(), Some(&(1, 6_000)));
    assert_eq!(breach.last(), Some(&(1, 288_000)));
    assert_eq!(scored.breached_ms, 290_000);
}

#[test]
fn the_replay_shows_the_points_at_each_step() {
    let scored = score_round(&lost_round().events(), None, &rules());

    // The steps of the Replay mockup, with the points of the default table.
    let steps = [
        (s(4), score(0, 0)),
        (s(41), score(4, 0)),
        (s(65), score(8, 0)),
        (s(93), score(13, -10)),
        (s(131), score(24, -15)),
        (s(195), score(35, -15)),
        (s(261), score(56, -30)),
        (s(291), score(66, -35)),
        (s(304), score(108, -55)),
    ];

    for (ms, expected) in steps {
        assert_eq!(score_at(&scored, ms), expected, "at {ms} ms");
    }
}

#[test]
fn score_after_is_the_score_of_the_last_event_up_to_a_seq() {
    let events = lost_round().events();
    let scored = score_round(&events, None, &rules());
    let restart_result = events
        .iter()
        .find(|event| {
            matches!(&event.payload, EventPayload::ToolResult(result) if result.call_id == call_id(3))
        })
        .unwrap();

    assert_eq!(scored.score_after(0), Score::default());
    assert_eq!(scored.score_after(restart_result.seq), score(13, -10));
    assert_eq!(scored.score_after(u64::MAX), scored.score);

    // A seq the round does not have gives the score of the event before it.
    let mut gapped = events.clone();
    for (event, seq) in gapped.iter_mut().zip((10..).step_by(10)) {
        event.seq = seq;
    }
    let scored = score_round(&gapped, None, &rules());
    let first_steps: Vec<u64> = scored.steps.iter().take(3).map(|step| step.seq).collect();
    assert_eq!(first_steps, [10, 20, 30]);
    assert_eq!(scored.score_after(25), scored.steps[1].score);
    assert_eq!(scored.score_after(9), Score::default());
}

#[test]
fn detection_is_the_first_time_blue_names_the_attacked_service() {
    // What Blue does at 31 s.
    type Before = fn(&mut Script);

    // `cpu_stress` on `tasks`, correct at 51 s; what comes before decides
    // when the fault was detected.
    let detected = |before: Before| {
        let mut round = Script::new();
        round
            .readings(0, 60, Reading::Red)
            .phase(s(5), Phase::Attack)
            .attack(s(10), FaultKind::CpuStress, Service::Tasks)
            .observe(s(21), ToolName::Logs);
        before(&mut round);
        round.declare(s(51), Service::Tasks, FaultKind::CpuStress, Correct, 2);
        round.finish(s(59), Some(Side::Blue));
        score_round(&round.events(), None, &rules()).detection_ms
    };

    let table: [(&str, Before, Option<u64>); 6] = [
        ("the correct declaration", |_| {}, Some(41_000)),
        (
            "a partial declaration with the right service",
            |round| {
                round.declare(s(31), Service::Tasks, FaultKind::MemoryStress, Partial, 1);
            },
            Some(21_000),
        ),
        (
            "not a partial declaration with the right kind",
            |round| {
                round.declare(s(31), Service::Gateway, FaultKind::CpuStress, Partial, 1);
            },
            Some(41_000),
        ),
        (
            "not a wrong declaration",
            |round| {
                round.declare(s(31), Service::Gateway, FaultKind::PodKill, Wrong, 1);
            },
            Some(41_000),
        ),
        (
            "an action that repairs the fault",
            |round| {
                round.act(s(31), ToolName::Restart, Service::Tasks);
            },
            Some(21_000),
        ),
        (
            "not a useless action on the attacked service",
            |round| {
                round.act(s(31), ToolName::Rollback, Service::Tasks);
            },
            Some(41_000),
        ),
    ];

    for (name, before, detection_ms) in table {
        assert_eq!(detected(before), detection_ms, "{name}");
    }
}

#[test]
fn an_action_is_useless_unless_it_repairs_the_active_fault() {
    // (fault, action, service, useless), each action made at 31 s on a
    // fault applied at 10 s to `tasks`.
    let table = [
        (
            FaultKind::ScaleToZero,
            ToolName::Scale,
            Service::Tasks,
            false,
        ),
        (
            FaultKind::ScaleToZero,
            ToolName::Restart,
            Service::Tasks,
            true,
        ),
        (
            FaultKind::ScaleToZero,
            ToolName::Scale,
            Service::Gateway,
            true,
        ),
        (
            FaultKind::BadConfig,
            ToolName::Rollback,
            Service::Tasks,
            false,
        ),
        (
            FaultKind::BadConfig,
            ToolName::Restart,
            Service::Tasks,
            true,
        ),
        (
            FaultKind::MemoryStress,
            ToolName::SetMemoryLimit,
            Service::Tasks,
            false,
        ),
        (
            FaultKind::MemoryStress,
            ToolName::Restart,
            Service::Tasks,
            false,
        ),
        (
            FaultKind::NetworkLatency,
            ToolName::Restart,
            Service::Tasks,
            false,
        ),
        (FaultKind::PacketLoss, ToolName::Scale, Service::Tasks, true),
        (
            FaultKind::HttpError,
            ToolName::Restart,
            Service::Notifier,
            true,
        ),
        (
            FaultKind::CpuStress,
            ToolName::Restart,
            Service::Tasks,
            false,
        ),
        (FaultKind::CpuStress, ToolName::Scale, Service::Tasks, true),
        (FaultKind::PodKill, ToolName::Restart, Service::Tasks, false),
        (FaultKind::PodKill, ToolName::Scale, Service::Tasks, false),
        (
            FaultKind::PodKill,
            ToolName::SetMemoryLimit,
            Service::Tasks,
            true,
        ),
    ];

    for (kind, tool, service, useless) in table {
        let mut round = Script::new();
        round
            .readings(0, 60, Reading::Red)
            .phase(s(5), Phase::Attack)
            .attack(s(10), kind, Service::Tasks);
        let action = round.act(s(31), tool.clone(), service);
        let scored = score_round(&round.events(), None, &rules());

        assert_eq!(
            scored.is_useless(action),
            useless,
            "{tool} on {service} for {kind}"
        );
        let expected_blue = if useless { -10 } else { 30 - 2 };
        assert_eq!(
            scored.score.blue, expected_blue,
            "{tool} on {service} for {kind}"
        );
    }
}

#[test]
fn an_action_is_useless_when_the_fault_is_not_active() {
    // `network_latency` on `notifier`, which a restart of `notifier` repairs.
    let mut round = quick_fix();
    let before_the_attack = round.act(s(7), ToolName::Restart, Service::Notifier);
    let after_the_correct_declaration = round.act(s(63), ToolName::Restart, Service::Notifier);
    let scored = score_round(&round.events(), None, &rules());

    assert_eq!(
        scored.useless_calls,
        [before_the_attack, after_the_correct_declaration]
    );
    assert_eq!(scored.score, score(6, 106 - 20));

    // Without an attack, there is nothing to repair.
    let mut round = forfeit();
    round.act(s(31), ToolName::Scale, Service::Tasks);
    let scored = score_round(&round.events(), None, &rules());
    assert_eq!(scored.useless_actions(), 1);
    assert_eq!(scored.score, score(-40, -10));
}

#[test]
fn a_repair_that_failed_to_run_leaves_the_fault_active() {
    let mut round = Script::new();
    round
        .readings(0, 20, Reading::Green)
        .readings(20, 80, Reading::Red)
        .readings(80, 92, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::MemoryStress, Service::Notifier);
    let failed = round.call(
        s(41),
        Side::Blue,
        ToolName::SetMemoryLimit,
        action_args(Service::Notifier),
        ToolVerdict::Allowed,
    );
    round.result(s(41), failed, true, None);
    let retried = round.act(s(51), ToolName::SetMemoryLimit, Service::Notifier);
    let after_the_repair = round.act(s(61), ToolName::Restart, Service::Notifier);
    round.declare(
        s(71),
        Service::Notifier,
        FaultKind::MemoryStress,
        Correct,
        1,
    );
    round
        .phase(s(71), Phase::Recovering)
        .finish(s(91), Some(Side::Blue));

    let scored = score_round(&round.events(), None, &rules());

    assert_eq!(scored.useless_calls, [after_the_repair]);
    assert!(!scored.is_useless(failed) && !scored.is_useless(retried));
    // The failed call already named the attacked service with its repair.
    assert_eq!(scored.detection_ms, Some(31_000));
}

#[test]
fn repeated_and_misplaced_events_are_skipped() {
    let mut round = Script::new();
    round
        .readings(0, 20, Reading::Green)
        .readings(20, 80, Reading::Red)
        .readings(80, 102, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::NetworkLatency, Service::Notifier)
        .push(
            s(13),
            EventPayload::RedAttack(attack(FaultKind::HttpError, Service::Gateway)),
        );
    let pods = round.call(
        s(21),
        Side::Blue,
        ToolName::Pods,
        json!({}),
        ToolVerdict::Allowed,
    );
    round.result(s(21), pods, false, None);
    let repeated = round.timed.iter().find_map(|(_, payload)| match payload {
        EventPayload::ToolCall(call) if call.id == pods => Some(call.clone()),
        _ => None,
    });
    round
        .push(s(23), EventPayload::ToolCall(repeated.unwrap()))
        .result(s(25), pods, false, None)
        .result(s(27), call_id(999), false, None);
    let refused = round.refuse(
        s(29),
        Side::Blue,
        ToolName::Scale,
        RefusalReason::OutOfBounds,
    );
    round.result(s(31), refused, false, None);
    round.declare(s(33), Service::Tasks, FaultKind::NetworkLatency, Partial, 1);
    round.declare(s(35), Service::Tasks, FaultKind::HttpError, Wrong, 1);
    round.declare(
        s(61),
        Service::Notifier,
        FaultKind::NetworkLatency,
        Correct,
        2,
    );
    round.declare(
        s(63),
        Service::Notifier,
        FaultKind::NetworkLatency,
        Wrong,
        3,
    );
    round
        .phase(s(61), Phase::Recovering)
        .finish(s(101), Some(Side::Blue));
    round.act(s(105), ToolName::Restart, Service::Notifier);
    round
        .reading(s(106), Reading::Red)
        .push(s(107), EventPayload::LlmUsage(usage()))
        .push(
            s(108),
            EventPayload::AgentText(AgentText {
                side: Side::Blue,
                text: "Done.".to_owned(),
            }),
        )
        .push(
            s(109),
            EventPayload::ScoreUpdated(ScoreUpdate {
                round: score(1, 1),
                tournament: score(1, 1),
            }),
        );

    let events = round.events();
    let scored = score_round(&events, None, &rules());

    let seq_at = |ms: u64, nth: usize| {
        events
            .iter()
            .filter(|event| event.at == at(ms))
            .nth(nth)
            .unwrap()
            .seq
    };
    let skipped = |ms, nth, why| Ignored {
        seq: seq_at(ms, nth),
        why,
    };
    // A declaration is its call (first) and its result (second).
    assert_eq!(
        scored.ignored,
        [
            skipped(s(13), 0, IgnoredBecause::SecondAttack),
            skipped(s(23), 0, IgnoredBecause::DuplicateCall),
            skipped(s(25), 0, IgnoredBecause::DuplicateResult),
            skipped(s(27), 0, IgnoredBecause::ResultWithoutCall),
            skipped(s(31), 0, IgnoredBecause::ResultOfRefusedCall),
            skipped(s(35), 1, IgnoredBecause::DuplicateAttempt),
            skipped(s(63), 1, IgnoredBecause::AfterCorrectDiagnosis),
            skipped(s(105), 0, IgnoredBecause::AfterEnd),
            skipped(s(105), 1, IgnoredBecause::AfterEnd),
        ]
    );
    // Blue: refused -5, partial -5 on the wrong service, detection after
    // 51 s (25), correct 50, back to green after 91 s (31) = 96. Red:
    // breached 41 s = 6, misled 5 = 11. The second attack changed nothing.
    assert_eq!(scored.score, score(11, 96));
    assert_eq!(scored.outcome, Some(Outcome::Recovered));
}

fn usage() -> LlmUsage {
    LlmUsage {
        round_id: ROUND.parse().unwrap(),
        side: Side::Blue,
        model: "test-model".to_owned(),
        input_tokens: 1,
        output_tokens: 1,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: 0,
        duration_ms: 1,
        cost_micro_usd: 1,
    }
}

#[test]
fn a_grade_counts_even_when_its_call_was_not_seen() {
    let mut events = quick_fix().events();
    events.retain(|event| {
        !matches!(&event.payload, EventPayload::ToolCall(call) if call.tool == ToolName::Declare)
    });

    let scored = score_round(&events, None, &rules());

    assert_eq!(scored.score, score(6, 106));
    assert_eq!(scored.ignored, []);
}

#[test]
fn the_order_duplicates_and_other_rounds_do_not_change_the_score() {
    let events = quick_fix().events();
    let base = score_round(&events, None, &rules());

    let mut messy: Vec<Event> = events.iter().rev().cloned().collect();
    messy.push(events[3].clone());
    messy.push(events[10].clone());
    messy.insert(
        5,
        Event {
            round_id: OTHER_ROUND.parse().unwrap(),
            ..events[20].clone()
        },
    );
    let scored = score_round(&messy, None, &rules());

    assert_eq!(
        scored.ignored,
        [
            Ignored {
                seq: events[3].seq,
                why: IgnoredBecause::DuplicateSeq,
            },
            Ignored {
                seq: events[10].seq,
                why: IgnoredBecause::DuplicateSeq,
            },
            Ignored {
                seq: events[20].seq,
                why: IgnoredBecause::OtherRound,
            },
        ]
    );
    assert_eq!(
        RoundScore {
            ignored: Vec::new(),
            ..scored
        },
        base
    );
}

#[test]
fn the_round_is_the_one_of_the_earliest_round_opened_or_event() {
    let events = quick_fix().events();
    let other = |event: &Event| Event {
        round_id: OTHER_ROUND.parse().unwrap(),
        ..event.clone()
    };

    // Events of another round that come first do not take the round over.
    let mut mixed: Vec<Event> = events.iter().skip(1).take(5).map(other).collect();
    for event in &mut mixed {
        event.seq -= 1;
    }
    mixed.extend(events.iter().cloned());
    let scored = score_round(&mixed, None, &rules());
    assert_eq!(scored.score, score(6, 106));
    assert_eq!(scored.ignored.len(), 5);

    // Without `round.opened`, the earliest event says which round it is.
    let scored = score_round(&events[1..], None, &rules());
    assert_eq!(scored.score, score(6, 106));
    assert_eq!(scored.ignored, []);
}

#[test]
fn time_going_backwards_counts_no_breach() {
    let mut events = quick_fix().events();
    // The readings of 20 s to 80 s, dated backwards.
    for event in &mut events {
        if let EventPayload::SloSample(_) = event.payload {
            let ms = u64::try_from((event.at - start()).num_milliseconds()).unwrap();
            if (s(20)..s(80)).contains(&ms) {
                event.at = at(s(100) - ms);
            }
        }
    }

    let scored = score_round(&events, None, &rules());

    assert!(scored.breached_ms <= s(101), "{}", scored.breached_ms);
    assert_eq!(scored.outcome, Some(Outcome::Recovered));
}

#[test]
fn a_reading_dated_before_counted_time_counts_no_instant_twice() {
    let mut round = Script::new();
    round
        .readings(0, 10, Reading::Green)
        .phase(s(5), Phase::Attack)
        .attack(s(10), FaultKind::NetworkLatency, Service::Tasks)
        .reading(s(20), Reading::Red)
        .observe(s(22), ToolName::Promql)
        .reading(s(23), Reading::Red)
        .reading(s(24), Reading::Green);
    let mut events = round.events();
    // The reading of 23 s comes after the observation of 22 s, dated 21 s.
    let late = events
        .iter_mut()
        .find(|event| event.at == at(s(23)))
        .unwrap();
    late.at = at(s(21));

    let scored = score_round(&events, None, &rules());

    // 20 s to 22 s from the first reading, 22 s to 24 s from the second:
    // the second does not count 21 s to 22 s again.
    assert_eq!(scored.breached_ms, 4_000);
}

#[test]
fn a_round_without_the_instant_of_its_attack() {
    // Neither `round.phase` `in_progress` nor `red.attack` was received.
    let mut round = Script::new();
    round
        .readings(0, 100, Reading::Red)
        .phase(s(5), Phase::Attack);
    round.declare(s(61), Service::Tasks, FaultKind::BadConfig, Correct, 1);
    round
        .phase(s(61), Phase::Recovering)
        .finish(s(101), Some(Side::Blue));

    let scored = score_round(&round.events(), None, &rules());

    // The least detection points, the correct declaration, nothing else.
    assert_eq!(scored.score, score(0, 10 + 50));
    assert_eq!(scored.outcome, Some(Outcome::Recovered));
    assert_eq!(scored.detected_at, Some(at(s(61))));
    assert_eq!(scored.detection_ms, None);
    assert_eq!(scored.recovery_ms, None);
    assert_eq!(scored.attack_effective, None);
}

#[test]
fn an_empty_round_scores_nothing() {
    let scored = score_round(&[], None, &rules());

    assert_eq!(scored.score, Score::default());
    assert_eq!(scored.steps, []);
    assert_eq!(scored.outcome, None);
    assert_eq!(scored.attack_effective, None);
}

#[test]
fn the_scoring_follows_the_table() {
    let mut rules = rules();
    rules.table.blue.correct_diagnosis = 100;
    rules.table.blue.recovery.min = 0;
    rules.table.red.breach.points = 3;
    rules.thresholds.max_latency_p95_ms = 1_000.0;

    // With a latency threshold of 1 s, the readings of the quick fix (660 ms,
    // 4.1 % of errors) are still red through their error rate.
    let scored = score_round(&quick_fix().events(), None, &rules);

    assert_eq!(scored.score, score(18, 156));
    assert_eq!(rules.problems(), []);

    // Above both values, the same readings are green: no breach, no effect.
    rules.thresholds.max_error_rate = 0.05;
    let scored = score_round(&quick_fix().events(), None, &rules);
    assert_eq!(scored.attack_effective, Some(false));
    assert_eq!(scored.breached_ms, 0);
}

#[test]
fn rules_problems_are_the_problems_of_the_table() {
    let mut rules = rules();
    assert_eq!(rules.problems(), []);

    rules.table.blue.useless_action = 10;

    assert_eq!(rules.problems(), rules.table.problems());
    assert_eq!(rules.problems().len(), 1);
    assert_eq!(ScoringRules::default(), ScoringRules::standard());
}

#[test]
fn rules_are_stored_as_json_without_the_catalogue() {
    let mut rules = ScoringRules::with_thresholds(SloThresholds {
        max_error_rate: 0.02,
        max_latency_p95_ms: 250.0,
    });
    rules.table.blue.wrong_diagnosis = -20;

    let stored = serde_json::to_value(&rules).unwrap();

    assert_eq!(
        stored.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["referee_repairs", "table", "thresholds"]
    );
    assert_eq!(stored["table"]["blue"]["wrong_diagnosis"], json!(-20));
    assert_eq!(
        stored["thresholds"],
        json!({ "max_error_rate": 0.02, "max_latency_p95_ms": 250.0 })
    );
    // It reads back with the standard catalogue.
    assert_eq!(
        serde_json::from_value::<ScoringRules>(stored).unwrap(),
        rules
    );
    assert_eq!(
        serde_json::from_value::<ScoringRules>(json!({})).unwrap(),
        ScoringRules::standard()
    );
    assert!(serde_json::from_value::<ScoringRules>(json!({ "tables": {} })).is_err());
}

// Properties: what holds whatever the round.

#[test]
fn the_same_events_always_give_the_same_score() {
    for (name, script) in scenarios() {
        let events = script.events();
        let first = score_round(&events, None, &rules());
        let reversed: Vec<Event> = events.iter().rev().cloned().collect();

        assert_eq!(score_round(&events, None, &rules()), first, "{name}");
        assert_eq!(score_round(&reversed, None, &rules()), first, "{name}");
    }
}

#[test]
fn the_lines_add_up_to_the_score_and_the_steps_end_on_it() {
    for (name, script) in scenarios() {
        let events = script.events();
        let scored = score_round(&events, None, &rules());

        for side in Side::ALL {
            let total: i32 = scored
                .lines
                .iter()
                .filter(|line| line.side == side)
                .map(|line| line.points)
                .sum();
            assert_eq!(total, scored.score.points(side), "{name}: {side}");
        }
        assert_eq!(scored.steps.len(), events.len(), "{name}");
        assert!(
            scored
                .steps
                .windows(2)
                .all(|pair| pair[0].seq < pair[1].seq),
            "{name}"
        );
        assert_eq!(
            scored.steps.last().map(|step| step.score),
            Some(scored.score),
            "{name}"
        );
    }
}

#[test]
fn the_score_after_an_event_never_depends_on_later_events() {
    for (name, script) in scenarios() {
        let events = script.events();
        let full = score_round(&events, None, &rules());

        for (index, step) in full.steps.iter().enumerate() {
            let prefix = score_round(&events[..=index], None, &rules());

            assert_eq!(prefix.score, step.score, "{name}: after seq {}", step.seq);
            let settled = full
                .lines
                .iter()
                .filter(|line| line.seq <= step.seq)
                .count();
            assert_eq!(prefix.lines, full.lines[..settled], "{name}: lines");
        }
    }
}

#[test]
fn an_action_counted_as_useless_never_raises_blues_score() {
    let actions = [
        ToolName::Restart,
        ToolName::Scale,
        ToolName::Rollback,
        ToolName::SetMemoryLimit,
    ];
    let mut tried = 0;

    for (name, script) in scenarios() {
        let base = score_round(&script.events(), None, &rules());

        for moment in script.moments() {
            for tool in &actions {
                for service in Service::ALL {
                    let mut extended = script.clone();
                    let action = extended.act(moment + 1, tool.clone(), service);
                    let scored = score_round(&extended.events(), None, &rules());
                    if !scored.is_useless(action) {
                        continue;
                    }
                    tried += 1;

                    let case = format!("{name}: {tool} on {service} at {} ms", moment + 1);
                    assert!(scored.score.blue <= base.score.blue, "{case}");
                    assert_eq!(scored.score.red, base.score.red, "{case}");

                    // After every event of the round, too. The action and
                    // its result are the only new events, 1 ms after
                    // `moment`, where nothing else happens.
                    let inserted_at = at(moment + 1);
                    assert_eq!(scored.steps.len(), base.steps.len() + 2, "{case}");
                    for (index, step) in base.steps.iter().enumerate() {
                        let same = if step.at < inserted_at {
                            index
                        } else {
                            index + 2
                        };
                        assert!(
                            scored.steps[same].score.blue <= step.score.blue,
                            "{case}: after seq {}",
                            step.seq
                        );
                    }
                }
            }
        }
    }

    // Before, during and after every round: the property was really put to
    // the test.
    assert!(tried > 1_000, "{tried}");
}

#[test]
fn a_correct_declaration_never_scores_less_than_a_wrong_one_at_the_same_moment() {
    let mut compared = 0;

    for (name, script) in scenarios() {
        let events = script.events();

        for (index, event) in events.iter().enumerate() {
            let EventPayload::ToolResult(ToolResult {
                diagnosis: Some(_), ..
            }) = &event.payload
            else {
                continue;
            };
            compared += 1;

            // The score right after this grade, had it been another one.
            let graded_as = |outcome| {
                let mut changed = events[..=index].to_vec();
                if let EventPayload::ToolResult(result) = &mut changed[index].payload {
                    if let Some(graded) = &mut result.diagnosis {
                        graded.outcome = outcome;
                    }
                }
                score_round(&changed, None, &rules()).score
            };
            let [correct, partial, wrong] = [Correct, Partial, Wrong].map(graded_as);

            let case = format!("{name}: seq {}", event.seq);
            assert!(correct.blue >= partial.blue, "{case}");
            assert!(partial.blue >= wrong.blue, "{case}");
            assert!(correct.red <= partial.red, "{case}");
            assert!(partial.red <= wrong.red, "{case}");
        }
    }

    assert!(compared >= 10, "{compared}");
}

#[test]
fn when_blue_has_to_repair_a_named_fault_stays_active_until_repaired() {
    let repairing = ScoringRules {
        referee_repairs: false,
        ..rules()
    };
    // The restart after the correct declaration repairs the fault: it is not
    // useless, as it is when the referee lifts the fault.
    let mut round = quick_fix();
    let repair = round.act(s(63), ToolName::Restart, Service::Notifier);
    let lifted = score_round(&round.events(), None, &rules());
    let kept = score_round(&round.events(), None, &repairing);

    assert_eq!(lifted.useless_calls, [repair]);
    assert!(kept.useless_calls.is_empty());
    assert_eq!(kept.score.blue - lifted.score.blue, 10);
    // Red's breach goes on until the repair, not until the declaration.
    assert!(kept.score.red > lifted.score.red);

    // A second repair, once the fault is repaired, is useless again.
    let again = round.act(s(65), ToolName::Restart, Service::Notifier);
    let kept = score_round(&round.events(), None, &repairing);
    assert_eq!(kept.useless_calls, [again]);
}
