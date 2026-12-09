//! The log of a round: the steps of the Replay screen.

use serde::{Deserialize, Serialize};

use super::{RoundOutcome, RoundSummary};
use crate::wire::wire_names;
use crate::{Attack, Phase, Score, Side, Timestamp, ToolCall, ToolResult};

/// Who a step of a replay belongs to.
///
/// In JSON: `"red"`, `"blue"` or `"referee"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    /// Red's agent.
    Red,
    /// Blue's agent.
    Blue,
    /// The referee itself.
    Referee,
}

wire_names!(Actor as "actor" {
    Red => "red",
    Blue => "blue",
    Referee => "referee",
});

impl From<Side> for Actor {
    fn from(side: Side) -> Self {
        match side {
            Side::Red => Self::Red,
            Side::Blue => Self::Blue,
        }
    }
}

/// What happened at a step of a replay.
///
/// In JSON the variant is named by `type`, next to its fields:
///
/// | `type` | Fields | Actor | The step is |
/// | --- | --- | --- | --- |
/// | `attack` | `attack` | Red | Red's attack, accepted and applied |
/// | `tool_call` | `call`, `result`, `useless` | the side of the call | one tool call and what it returned |
/// | `finished` | `outcome` | referee | the end of the round |
///
/// A diagnosis is a `tool_call` step: its tool is `declare`, its arguments
/// are the diagnosis and its result carries the grade.
///
/// More kinds of step can be added later: a reader must skip a `type` it
/// does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StepDetail {
    /// Red's attack was accepted and the fault applied. The round has
    /// exactly one such step once it is finished, unless it ended before an
    /// attack was applied.
    Attack {
        /// The attack: the answer sheet.
        attack: Attack,
    },
    /// The referee ruled on a tool call, and ran it when it was allowed.
    ToolCall {
        /// The call and its verdict: the "call sent to the referee" panel.
        call: ToolCall,
        /// What the call returned. `null` for a refused call, and for a
        /// call that has not returned yet in a round that is being played.
        result: Option<ToolResult>,
        /// `true` when the scoring engine counted this action as useless.
        /// Always `false` for an observation, a diagnosis or a refused
        /// call.
        useless: bool,
    },
    /// The round ended.
    Finished {
        /// How it ended.
        outcome: RoundOutcome,
    },
}

impl StepDetail {
    /// Who the step belongs to.
    #[must_use]
    pub fn actor(&self) -> Actor {
        match self {
            Self::Attack { .. } => Actor::Red,
            Self::ToolCall { call, .. } => call.side.into(),
            Self::Finished { .. } => Actor::Referee,
        }
    }
}

/// One step of a replay.
///
/// The step number of the screen ("step 4 of 9") is the position of the
/// step in [`RoundLog::steps`], starting at 1.
///
/// ```json
/// {
///   "at": "2026-12-07T14:54:32Z",
///   "offset_ms": 152000,
///   "actor": "blue",
///   "reasoning": "The errors come from tasks. I restart it.",
///   "score": { "red": 10, "blue": 0 },
///   "type": "tool_call",
///   "call": {
///     "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02",
///     "side": "blue",
///     "tool": "restart",
///     "args": { "service": "tasks" },
///     "verdict": { "status": "allowed" }
///   },
///   "result": { "call_id": "0193a0c2-...", "output": "restarted", "is_error": false, "diagnosis": null },
///   "useless": true
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RoundStep {
    /// When the step happened: when the referee accepted the attack, ruled
    /// on the call, or ended the round.
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub at: Timestamp,
    /// The same instant on the round clock: milliseconds since the round
    /// was opened ("06:40 of 10:00").
    pub offset_ms: u64,
    /// Who the step belongs to. It always agrees with the rest of the step
    /// ([`StepDetail::actor`]); it is sent so that a reader can colour a
    /// step without looking into it.
    pub actor: Actor,
    /// What the actor's agent wrote on its way to this step: its reasoning
    /// text since its previous step, in one piece. Empty when it wrote
    /// nothing, and always empty for the referee.
    pub reasoning: String,
    /// The points of both sides in the round right after this step: the
    /// "points at this step" bars. Points also move between steps, with
    /// time, so the difference between two steps is not the price of the
    /// later one.
    pub score: Score,
    /// How long the actor's model worked on its way to this step: the sum of
    /// the durations of its model calls since its previous step, in
    /// milliseconds. `0` for the second and later calls of a batch the model
    /// asked for at once; `null` for the referee and for a side whose
    /// player reported no model call in the round (a baseline).
    #[serde(default)]
    pub model_ms: Option<u64>,
    /// What happened.
    #[serde(flatten)]
    pub detail: StepDetail,
}

impl RoundStep {
    /// A step, with the actor that goes with `detail`.
    #[must_use]
    pub fn new(
        at: Timestamp,
        offset_ms: u64,
        reasoning: impl Into<String>,
        score: Score,
        detail: StepDetail,
    ) -> Self {
        Self {
            at,
            offset_ms,
            actor: detail.actor(),
            reasoning: reasoning.into(),
            score,
            model_ms: None,
            detail,
        }
    }
}

/// The colour of the SLOs, as the referee judges a sample with the
/// thresholds of the tournament.
///
/// In JSON: `"green"` or `"red"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SloColour {
    /// Both gateway SLOs within their thresholds.
    Green,
    /// A gateway SLO beyond its threshold.
    Red,
}

wire_names!(SloColour as "SLO colour" {
    Green => "green",
    Red => "red",
});

/// What a marker of a replay records.
///
/// In JSON the variant is named by `type`, next to its fields:
///
/// | `type` | Fields | The marker is |
/// | --- | --- | --- |
/// | `phase` | `phase` | the round entering a phase: `attack` when Red's turn begins, `in_progress` when the fault is applied, `recovering` when a correct diagnosis made the referee lift the fault, `finished` |
/// | `slo` | `colour`, `gateway_error_rate_permille`, `gateway_latency_p95_ms` | the SLOs changing colour after the round was opened |
///
/// More kinds of marker can be added later: a reader must skip a `type` it
/// does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MarkerDetail {
    /// The round entered `phase`.
    Phase {
        /// The phase entered.
        phase: Phase,
    },
    /// The SLOs turned `colour`.
    Slo {
        /// Their new colour.
        colour: SloColour,
        /// The gateway error rate of the sample, in thousandths (`41` is
        /// 4.1 %), rounded; `null` when the sample had none.
        gateway_error_rate_permille: Option<u32>,
        /// The gateway p95 latency of the sample, in whole milliseconds;
        /// `null` when the sample had none.
        gateway_latency_p95_ms: Option<u64>,
    },
}

/// Something the referee saw happen in a round that is not a step of a
/// side: the timeline of a replay places it between the steps.
///
/// ```json
/// { "at": "2026-12-07T14:52:30Z", "offset_ms": 30000, "type": "slo", "colour": "red",
///   "gateway_error_rate_permille": 99, "gateway_latency_p95_ms": 2246 }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RoundMarker {
    /// When it happened.
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub at: Timestamp,
    /// The same instant on the round clock.
    pub offset_ms: u64,
    /// What happened.
    #[serde(flatten)]
    pub detail: MarkerDetail,
}

/// The response of `GET /api/rounds/{id}/log`: one round, step by step.
///
/// # Secrecy
///
/// The log is served while the round is being played, but then it holds
/// nothing of Red: **until `summary.round.phase` is `finished`, `steps`
/// holds Blue's steps only** (no `attack` step, no tool call of Red, none of
/// Red's reasoning), `analysis` is `null` and the summary keeps
/// [its own secret](RoundSummary#secrecy). [`RoundLog::redacted`] enforces
/// it and [`RoundLog::keeps_the_secret`] checks it.
///
/// # Size
///
/// The log is not paginated. Its steps are bounded by what the two sides may
/// do in a round: one attack, the tool calls of the budget, the diagnosis
/// attempts, and one final step. A tool result is truncated by the referee
/// before it is recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RoundLog {
    /// The round, how it ended and Red's answer sheet: the header of the
    /// replay.
    pub summary: RoundSummary,
    /// The longest the round could last, in milliseconds: the end of the
    /// round clock. From the configuration of its tournament.
    pub max_round_duration_ms: u64,
    /// The steps, in the order they happened.
    pub steps: Vec<RoundStep>,
    /// The phases the round entered and the changes of colour of its SLOs,
    /// in the order they happened: what the timeline shows between the
    /// steps. They reveal nothing of Red and are served while the round is
    /// played too.
    #[serde(default)]
    pub markers: Vec<RoundMarker>,
    /// What went wrong and how to fix it, in plain text; paragraphs are
    /// separated by a blank line. `null` until an analysis has been recorded
    /// for the round, which nothing does on its own.
    pub analysis: Option<String>,
}

impl RoundLog {
    /// The log as the read API may serve it: unchanged when the round is
    /// finished, without anything of Red otherwise.
    #[must_use]
    pub fn redacted(mut self) -> Self {
        if !self.summary.is_finished() {
            self.steps.retain(reveals_nothing);
            self.analysis = None;
        }
        self.summary = self.summary.redacted();
        self
    }

    /// Whether the log respects the secrecy rule of this type.
    #[must_use]
    pub fn keeps_the_secret(&self) -> bool {
        self.summary.keeps_the_secret()
            && (self.summary.is_finished()
                || (self.analysis.is_none() && self.steps.iter().all(reveals_nothing)))
    }
}

/// Whether a step may be served while its round is played: a step of Blue.
/// The actor and the detail are both checked, so a step that names the wrong
/// actor is dropped rather than trusted.
fn reveals_nothing(step: &RoundStep) -> bool {
    step.actor == Actor::Blue && step.detail.actor() == Actor::Blue
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Actor, RoundLog, RoundStep, SloColour, StepDetail};
    use crate::read_api::{samples, RoundOutcome};
    use crate::testing::{assert_json, assert_wire_names, timestamp, tool_call_id, TOOL_CALL_ID};
    use crate::{
        Attack, FaultKind, Phase, RefusalReason, Score, Service, Side, ToolCall, ToolName,
        ToolVerdict,
    };

    #[test]
    fn slo_colour_wire_names() {
        assert_wire_names(&SloColour::ALL, &["green", "red"]);
    }

    #[test]
    fn a_log_without_markers_reads_as_one_with_none() {
        let [finished, _] = samples::round_logs();
        let mut json = serde_json::to_value(&finished).unwrap();
        let object = json.as_object_mut().unwrap();
        object.remove("markers");
        for step in object["steps"].as_array_mut().unwrap() {
            step.as_object_mut().unwrap().remove("model_ms");
        }

        let read: RoundLog = serde_json::from_value(json).unwrap();
        assert!(read.markers.is_empty());
        assert!(read.steps.iter().all(|step| step.model_ms.is_none()));
    }

    #[test]
    fn actor_wire_names() {
        assert_wire_names(&Actor::ALL, &["red", "blue", "referee"]);
        assert_eq!(Actor::from(Side::Red), Actor::Red);
        assert_eq!(Actor::from(Side::Blue), Actor::Blue);
    }

    #[test]
    fn attack_step_json() {
        let step = RoundStep::new(
            timestamp("2026-12-07T14:52:04Z"),
            4000,
            "Blue often blames the wrong service. I aim between two services.",
            Score::default(),
            StepDetail::Attack {
                attack: Attack {
                    kind: FaultKind::PacketLoss,
                    target: Service::Notifier,
                    intensity: Some(30),
                    justification: "Blue often blames the wrong service.".to_owned(),
                    second: None,
                },
            },
        );

        assert_json(
            &step,
            json!({
                "at": "2026-12-07T14:52:04Z",
                "offset_ms": 4000,
                "actor": "red",
                "reasoning": "Blue often blames the wrong service. I aim between two services.",
                "score": { "red": 0, "blue": 0 },
                "model_ms": null,
                "type": "attack",
                "attack": {
                    "kind": "packet_loss",
                    "target": "notifier",
                    "intensity": 30,
                    "justification": "Blue often blames the wrong service."
                }
            }),
        );
    }

    #[test]
    fn tool_call_step_json() {
        let [_, _, restart, ..] = samples::lost_round_steps();

        assert_json(
            &restart,
            json!({
                "at": "2026-12-07T14:54:32Z",
                "offset_ms": 152_000,
                "actor": "blue",
                "reasoning": "The errors come from tasks. I restart it.",
                "score": { "red": 10, "blue": 0 },
                "model_ms": null,
                "type": "tool_call",
                "call": {
                    "id": TOOL_CALL_ID,
                    "side": "blue",
                    "tool": "restart",
                    "args": { "service": "tasks" },
                    "verdict": { "status": "allowed" }
                },
                "result": {
                    "call_id": TOOL_CALL_ID,
                    "output": "restarted; error rate unchanged",
                    "is_error": false,
                    "diagnosis": null
                },
                "useless": true
            }),
        );
    }

    #[test]
    fn refused_call_step_json() {
        let step = RoundStep::new(
            timestamp("2026-12-07T14:54:00Z"),
            120_000,
            "",
            Score { red: 20, blue: 0 },
            StepDetail::ToolCall {
                call: ToolCall {
                    id: tool_call_id(),
                    side: Side::Blue,
                    tool: ToolName::Scale,
                    args: serde_json::Map::from_iter([("replicas".to_owned(), json!(40))]),
                    verdict: ToolVerdict::Refused {
                        reason: RefusalReason::OutOfBounds,
                        message: "replicas must be between 1 and 5".to_owned(),
                    },
                },
                result: None,
                useless: false,
            },
        );

        assert_json(
            &step,
            json!({
                "at": "2026-12-07T14:54:00Z",
                "offset_ms": 120_000,
                "actor": "blue",
                "reasoning": "",
                "score": { "red": 20, "blue": 0 },
                "model_ms": null,
                "type": "tool_call",
                "call": {
                    "id": TOOL_CALL_ID,
                    "side": "blue",
                    "tool": "scale",
                    "args": { "replicas": 40 },
                    "verdict": {
                        "status": "refused",
                        "reason": "out_of_bounds",
                        "message": "replicas must be between 1 and 5"
                    }
                },
                "result": null,
                "useless": false
            }),
        );
    }

    #[test]
    fn finished_step_json() {
        let step = RoundStep::new(
            timestamp("2026-12-07T14:59:00Z"),
            420_000,
            "",
            Score { red: 135, blue: 40 },
            StepDetail::Finished {
                outcome: RoundOutcome::InProgressTimedOut,
            },
        );

        assert_json(
            &step,
            json!({
                "at": "2026-12-07T14:59:00Z",
                "offset_ms": 420_000,
                "actor": "referee",
                "reasoning": "",
                "score": { "red": 135, "blue": 40 },
                "model_ms": null,
                "type": "finished",
                "outcome": "in_progress_timed_out"
            }),
        );
    }

    #[test]
    fn a_step_of_an_unknown_type_is_rejected() {
        let paused = json!({
            "at": "2026-12-07T14:59:00Z",
            "offset_ms": 0,
            "actor": "referee",
            "reasoning": "",
            "score": { "red": 0, "blue": 0 },
            "model_ms": null,
            "type": "paused"
        });

        assert!(serde_json::from_value::<RoundStep>(paused).is_err());
    }

    #[test]
    fn the_actor_follows_from_the_detail() {
        for step in samples::lost_round_steps() {
            assert_eq!(step.actor, step.detail.actor(), "{step:?}");
        }
        let actors: Vec<Actor> = samples::lost_round_steps()
            .iter()
            .map(|step| step.actor)
            .collect();

        assert_eq!(
            actors,
            [
                Actor::Red,
                Actor::Blue,
                Actor::Blue,
                Actor::Blue,
                Actor::Blue,
                Actor::Referee
            ]
        );
    }

    #[test]
    fn round_log_json() {
        let [finished, _] = samples::round_logs();
        let json = serde_json::to_value(&finished).unwrap();

        assert_eq!(
            json.as_object().unwrap().keys().collect::<Vec<_>>(),
            [
                "analysis",
                "markers",
                "max_round_duration_ms",
                "steps",
                "summary"
            ]
        );
        assert_eq!(
            json["summary"],
            serde_json::to_value(samples::lost_round()).unwrap()
        );
        assert_eq!(json["max_round_duration_ms"], json!(600_000));
        assert_eq!(json["steps"].as_array().unwrap().len(), 6);
        assert_eq!(json["steps"][0]["type"], json!("attack"));
        assert_eq!(json["steps"][5]["type"], json!("finished"));
        assert_eq!(
            json["steps"][3]["result"]["diagnosis"]["outcome"],
            json!("partial")
        );
        assert!(json["analysis"].as_str().unwrap().contains("\n\n"));
        assert_eq!(json["steps"][1]["model_ms"], json!(4_100));
        assert_eq!(
            json["markers"][2],
            json!({
                "at": "2026-12-07T14:53:30Z",
                "offset_ms": 90_000,
                "type": "slo",
                "colour": "red",
                "gateway_error_rate_permille": 41,
                "gateway_latency_p95_ms": 660
            })
        );
        assert_eq!(
            json["markers"][0],
            json!({ "at": "2026-12-07T14:52:58Z", "offset_ms": 58_000, "type": "phase", "phase": "attack" })
        );

        assert_json(&finished, json);
    }

    #[test]
    fn steps_are_in_order_and_their_scores_end_on_the_round_score() {
        let [finished, running] = samples::round_logs();

        for log in [&finished, &running] {
            assert!(log
                .steps
                .windows(2)
                .all(|pair| pair[0].offset_ms <= pair[1].offset_ms && pair[0].at <= pair[1].at));
            for step in &log.steps {
                let elapsed = step.at - log.summary.round.opened_at;
                assert_eq!(
                    elapsed.num_milliseconds(),
                    i64::try_from(step.offset_ms).unwrap()
                );
                assert!(step.offset_ms <= log.max_round_duration_ms);
            }
        }
        assert_eq!(
            finished.steps.last().unwrap().score,
            finished.summary.round.score
        );
    }

    #[test]
    fn the_log_of_a_finished_round_is_served_unchanged() {
        let [finished, _] = samples::round_logs();

        assert!(finished.keeps_the_secret());
        assert!(finished.summary.attack.is_some());
        assert_eq!(finished.clone().redacted(), finished);
    }

    #[test]
    fn the_log_of_a_running_round_holds_nothing_of_red() {
        let [finished, running] = samples::round_logs();
        let leaking = RoundLog {
            summary: crate::read_api::RoundSummary {
                round: running.summary.round.clone(),
                ..finished.summary.clone()
            },
            ..finished
        };
        assert!(!leaking.keeps_the_secret());

        let served = leaking.clone().redacted();

        assert!(served.keeps_the_secret());
        assert_eq!(served.summary.attack, None);
        assert_eq!(served.summary.outcome, None);
        assert_eq!(served.analysis, None);
        assert_eq!(served.steps.len(), 4);
        assert!(served.steps.iter().all(|step| step.actor == Actor::Blue));
        let json = serde_json::to_string(&served).unwrap();
        assert!(!json.contains("notifier"));
        assert!(!json.contains("Blue often blames"));

        assert!(running.keeps_the_secret());
        assert_eq!(running.clone().redacted(), running);
    }

    #[test]
    fn the_observations_red_made_before_its_attack_wait_for_the_end_of_the_round() {
        let [finished, running] = samples::round_logs();
        let mut recon = finished
            .steps
            .iter()
            .find(|step| matches!(step.detail, StepDetail::ToolCall { .. }))
            .cloned()
            .unwrap();
        recon.actor = Actor::Red;
        if let StepDetail::ToolCall { call, .. } = &mut recon.detail {
            call.side = Side::Red;
        }
        let played = RoundLog {
            steps: vec![recon.clone()],
            ..running
        };
        let over = RoundLog {
            steps: vec![recon.clone()],
            ..finished
        };

        assert_eq!(played.redacted().steps, []);
        assert_eq!(over.redacted().steps, [recon]);
    }

    #[test]
    fn a_red_step_that_claims_to_be_blue_is_dropped() {
        let [finished, running] = samples::round_logs();
        let mut disguised = finished.steps[0].clone();
        disguised.actor = Actor::Blue;
        let leaking = RoundLog {
            steps: vec![disguised],
            ..running
        };
        assert!(!leaking.keeps_the_secret());

        let served = leaking.redacted();

        assert!(served.keeps_the_secret());
        assert_eq!(served.steps, []);
    }

    #[test]
    fn the_secret_is_kept_in_every_phase_but_finished() {
        let [finished, _] = samples::round_logs();

        for phase in Phase::ALL {
            let mut log = finished.clone();
            log.summary.round.phase = phase;

            let served = log.redacted();

            assert!(served.keeps_the_secret());
            assert_eq!(
                served.steps.iter().any(|step| step.actor == Actor::Red),
                phase == Phase::Finished
            );
        }
    }
}
