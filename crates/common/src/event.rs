//! Events of the live stream.

use serde::{Deserialize, Serialize};

use crate::{
    Attack, LlmUsage, Phase, Round, RoundId, ScoreUpdate, Side, SloSample, Timestamp, ToolCall,
    ToolResult,
};

/// One event of a round, as the referee persists it and streams it to the UI.
///
/// Every event has the same envelope (`seq`, `at`, `round_id`) around a
/// [`EventPayload`], whose `type` and `data` sit next to the envelope fields:
///
/// ```json
/// {
///   "seq": 42,
///   "at": "2026-12-07T14:45:08Z",
///   "round_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
///   "type": "round.phase",
///   "data": { "phase": "in_progress" }
/// }
/// ```
///
/// # Secrecy
///
/// The stream is meant for spectators. It carries Red's answer sheet in the
/// `red.attack` event as soon as the attack is applied, and the UI masks it
/// until the round is finished. Events must therefore never be served to
/// Blue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Event {
    /// Position of the event in the stream. Assigned by the referee when the
    /// event is persisted; strictly increasing, so a client that reconnects
    /// can ask for everything after the last `seq` it has seen.
    pub seq: u64,
    /// When the event happened.
    #[cfg_attr(test, ts(as = "String"))]
    pub at: Timestamp,
    /// The round the event belongs to.
    pub round_id: RoundId,
    /// What happened.
    #[serde(flatten)]
    pub payload: EventPayload,
}

/// What an [`Event`] reports.
///
/// In JSON the variant is named by `type`, a dotted event name, and its
/// content is under `data`:
///
/// | `type`           | `data`           | Emitted when                                    |
/// | ---------------- | ---------------- | ----------------------------------------------- |
/// | `round.opened`   | [`Round`]        | a round is created, in phase `open`             |
/// | `round.phase`    | [`PhaseChange`]  | the round enters another phase                  |
/// | `round.finished` | [`Round`]        | the round is over; scores and winner are final  |
/// | `red.attack`     | [`Attack`]       | Red's attack has been accepted and applied      |
/// | `agent.text`     | [`AgentText`]    | an agent produced more reasoning text           |
/// | `tool.call`      | [`ToolCall`]     | the referee ruled on a tool call                |
/// | `tool.result`    | [`ToolResult`]   | an allowed tool call returned                   |
/// | `llm.usage`      | [`LlmUsage`]     | an agent reported the usage of a model call     |
/// | `slo.sample`     | [`SloSample`]    | the referee read the SLO series                 |
/// | `score.updated`  | [`ScoreUpdate`]  | the score of either side changed                |
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "type", content = "data")]
pub enum EventPayload {
    /// A round was created. Carries the round in phase `open`.
    #[serde(rename = "round.opened")]
    RoundOpened(Round),
    /// The round entered another phase. Emitted for every transition after
    /// `open`, the one to `finished` included.
    #[serde(rename = "round.phase")]
    RoundPhase(PhaseChange),
    /// The round is over. Carries the round with its final score, its winner
    /// and its end time.
    #[serde(rename = "round.finished")]
    RoundFinished(Round),
    /// Red's attack was accepted and applied. Carries the full answer sheet;
    /// see the secrecy note on [`Event`].
    #[serde(rename = "red.attack")]
    RedAttack(Attack),
    /// An agent produced reasoning text.
    #[serde(rename = "agent.text")]
    AgentText(AgentText),
    /// The referee ruled on a tool call, allowed or refused.
    #[serde(rename = "tool.call")]
    ToolCall(ToolCall),
    /// An allowed tool call returned.
    #[serde(rename = "tool.result")]
    ToolResult(ToolResult),
    /// An agent reported the usage of one model call.
    #[serde(rename = "llm.usage")]
    LlmUsage(LlmUsage),
    /// The referee read the SLO series.
    #[serde(rename = "slo.sample")]
    SloSample(SloSample),
    /// The score of either side changed.
    #[serde(rename = "score.updated")]
    ScoreUpdated(ScoreUpdate),
}

impl EventPayload {
    /// The dotted name of the event: the value of `type` in JSON, e.g.
    /// `"round.phase"`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::RoundOpened(_) => "round.opened",
            Self::RoundPhase(_) => "round.phase",
            Self::RoundFinished(_) => "round.finished",
            Self::RedAttack(_) => "red.attack",
            Self::AgentText(_) => "agent.text",
            Self::ToolCall(_) => "tool.call",
            Self::ToolResult(_) => "tool.result",
            Self::LlmUsage(_) => "llm.usage",
            Self::SloSample(_) => "slo.sample",
            Self::ScoreUpdated(_) => "score.updated",
        }
    }
}

/// Payload of the `round.phase` event: the phase the round has just entered.
///
/// ```json
/// { "phase": "recovering" }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PhaseChange {
    /// The new phase of the round.
    pub phase: Phase,
}

/// Payload of the `agent.text` event: a piece of an agent's reasoning.
///
/// `text` is a delta. The reasoning of a side is the concatenation of its
/// deltas in stream order; the referee batches them, so one event can hold
/// anything from a few characters to several sentences.
///
/// ```json
/// { "side": "blue", "text": "The p95 is above 300 ms. Which service is slow?" }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AgentText {
    /// The side whose agent is reasoning.
    pub side: Side,
    /// The text to append to what this side has already written.
    pub text: String,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{json, Value};

    use super::{AgentText, Event, EventPayload, PhaseChange};
    use crate::testing::{
        assert_json, round_id, timestamp, tool_call_id, tournament_id, ROUND_ID, TOOL_CALL_ID,
        TOURNAMENT_ID,
    };
    use crate::{
        Attack, FaultKind, LlmUsage, Phase, RefusalReason, Round, Score, ScoreUpdate, Service,
        Side, SloSample, ToolCall, ToolName, ToolResult, ToolVerdict,
    };

    fn round(phase: Phase) -> Round {
        Round {
            id: round_id(),
            tournament_id: tournament_id(),
            number: 7,
            phase,
            score: Score::default(),
            winner: None,
            opened_at: timestamp("2026-12-07T14:45:00Z"),
            finished_at: None,
        }
    }

    fn round_json(phase: &str) -> Value {
        json!({
            "id": ROUND_ID,
            "tournament_id": TOURNAMENT_ID,
            "number": 7,
            "phase": phase,
            "score": { "red": 0, "blue": 0 },
            "winner": null,
            "opened_at": "2026-12-07T14:45:00Z",
            "finished_at": null
        })
    }

    /// One payload per variant, with the `type` and `data` it must produce.
    fn payloads() -> Vec<(EventPayload, &'static str, Value)> {
        vec![
            (
                EventPayload::RoundOpened(round(Phase::Open)),
                "round.opened",
                round_json("open"),
            ),
            (
                EventPayload::RoundPhase(PhaseChange {
                    phase: Phase::Recovering,
                }),
                "round.phase",
                json!({ "phase": "recovering" }),
            ),
            (
                EventPayload::RoundFinished(round(Phase::Finished)),
                "round.finished",
                round_json("finished"),
            ),
            (
                EventPayload::RedAttack(Attack {
                    kind: FaultKind::PacketLoss,
                    target: Service::Notifier,
                    intensity: Some(30),
                    justification: "Blue often blames the wrong service.".to_owned(),
                    second: None,
                }),
                "red.attack",
                json!({
                    "kind": "packet_loss",
                    "target": "notifier",
                    "intensity": 30,
                    "justification": "Blue often blames the wrong service."
                }),
            ),
            (
                EventPayload::AgentText(AgentText {
                    side: Side::Blue,
                    text: "Which service is slow?".to_owned(),
                }),
                "agent.text",
                json!({ "side": "blue", "text": "Which service is slow?" }),
            ),
            (
                EventPayload::ToolCall(ToolCall {
                    id: tool_call_id(),
                    side: Side::Blue,
                    tool: ToolName::Pods,
                    args: serde_json::Map::new(),
                    verdict: ToolVerdict::Allowed,
                }),
                "tool.call",
                json!({
                    "id": TOOL_CALL_ID,
                    "side": "blue",
                    "tool": "pods",
                    "args": {},
                    "verdict": { "status": "allowed" }
                }),
            ),
            (
                EventPayload::ToolResult(ToolResult {
                    call_id: tool_call_id(),
                    output: "5/5 Running".to_owned(),
                    is_error: false,
                    diagnosis: None,
                }),
                "tool.result",
                json!({
                    "call_id": TOOL_CALL_ID,
                    "output": "5/5 Running",
                    "is_error": false,
                    "diagnosis": null
                }),
            ),
            (
                EventPayload::LlmUsage(LlmUsage {
                    round_id: round_id(),
                    side: Side::Red,
                    model: "claude-sonnet-5-5".to_owned(),
                    input_tokens: 2210,
                    output_tokens: 180,
                    cache_creation_input_tokens: 0,
                    cache_read_input_tokens: 0,
                    duration_ms: 1840,
                    cost_micro_usd: 6220,
                }),
                "llm.usage",
                json!({
                    "round_id": ROUND_ID,
                    "side": "red",
                    "model": "claude-sonnet-5-5",
                    "input_tokens": 2210,
                    "output_tokens": 180,
                    "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 0,
                    "duration_ms": 1840,
                    "cost_micro_usd": 6220
                }),
            ),
            (
                EventPayload::SloSample(SloSample {
                    gateway_error_rate: Some(0.002),
                    gateway_latency_p95_ms: Some(120.5),
                    service_latency_p95_ms: BTreeMap::from([(Service::Tasks, 98.0)]),
                }),
                "slo.sample",
                json!({
                    "gateway_error_rate": 0.002,
                    "gateway_latency_p95_ms": 120.5,
                    "service_latency_p95_ms": { "tasks": 98.0 }
                }),
            ),
            (
                EventPayload::ScoreUpdated(ScoreUpdate {
                    round: Score { red: 5, blue: 20 },
                    tournament: Score {
                        red: 417,
                        blue: 558,
                    },
                }),
                "score.updated",
                json!({
                    "round": { "red": 5, "blue": 20 },
                    "tournament": { "red": 417, "blue": 558 }
                }),
            ),
        ]
    }

    #[test]
    fn every_payload_is_tagged_with_its_dotted_name() {
        for (payload, name, data) in payloads() {
            assert_json(&payload, json!({ "type": name, "data": data }));
        }
    }

    #[test]
    fn name_is_the_json_type_of_every_variant() {
        let names: Vec<&str> = payloads()
            .iter()
            .map(|(payload, name, _)| {
                assert_eq!(payload.name(), *name);
                payload.name()
            })
            .collect();

        assert_eq!(
            names,
            [
                "round.opened",
                "round.phase",
                "round.finished",
                "red.attack",
                "agent.text",
                "tool.call",
                "tool.result",
                "llm.usage",
                "slo.sample",
                "score.updated",
            ]
        );
    }

    #[test]
    fn every_event_has_the_envelope_next_to_type_and_data() {
        for (seq, (payload, name, data)) in (1..).zip(payloads()) {
            let event = Event {
                seq,
                at: timestamp("2026-12-07T14:45:08.250Z"),
                round_id: round_id(),
                payload,
            };

            assert_json(
                &event,
                json!({
                    "seq": seq,
                    "at": "2026-12-07T14:45:08.250Z",
                    "round_id": ROUND_ID,
                    "type": name,
                    "data": data
                }),
            );
        }
    }

    #[test]
    fn event_is_one_flat_json_object_in_a_stable_field_order() {
        let event = Event {
            seq: 42,
            at: timestamp("2026-12-07T14:45:08Z"),
            round_id: round_id(),
            payload: EventPayload::RoundPhase(PhaseChange {
                phase: Phase::InProgress,
            }),
        };

        assert_eq!(
            serde_json::to_string(&event).unwrap(),
            concat!(
                r#"{"seq":42,"at":"2026-12-07T14:45:08Z","#,
                r#""round_id":"0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01","#,
                r#""type":"round.phase","data":{"phase":"in_progress"}}"#,
            )
        );
    }

    #[test]
    fn refused_call_to_an_unknown_tool_survives_the_envelope() {
        let event = Event {
            seq: 7,
            at: timestamp("2026-12-07T14:45:08Z"),
            round_id: round_id(),
            payload: EventPayload::ToolCall(ToolCall {
                id: tool_call_id(),
                side: Side::Red,
                tool: ToolName::Other("exec".to_owned()),
                args: serde_json::Map::new(),
                verdict: ToolVerdict::Refused {
                    reason: RefusalReason::ToolNotAllowed,
                    message: "exec is not a Red tool".to_owned(),
                },
            }),
        };

        assert_json(
            &event,
            json!({
                "seq": 7,
                "at": "2026-12-07T14:45:08Z",
                "round_id": ROUND_ID,
                "type": "tool.call",
                "data": {
                    "id": TOOL_CALL_ID,
                    "side": "red",
                    "tool": "exec",
                    "args": {},
                    "verdict": {
                        "status": "refused",
                        "reason": "tool_not_allowed",
                        "message": "exec is not a Red tool"
                    }
                }
            }),
        );
    }

    #[test]
    fn unknown_event_types_are_rejected() {
        let event = json!({
            "seq": 1,
            "at": "2026-12-07T14:45:08Z",
            "round_id": ROUND_ID,
            "type": "round.paused",
            "data": {}
        });

        assert!(serde_json::from_value::<Event>(event).is_err());
    }

    #[test]
    fn events_without_an_envelope_field_are_rejected() {
        let event = json!({
            "at": "2026-12-07T14:45:08Z",
            "round_id": ROUND_ID,
            "type": "round.phase",
            "data": { "phase": "attack" }
        });

        assert!(serde_json::from_value::<Event>(event).is_err());
    }

    #[test]
    fn phase_change_json() {
        assert_json(
            &PhaseChange {
                phase: Phase::Attack,
            },
            json!({ "phase": "attack" }),
        );
    }

    #[test]
    fn agent_text_json() {
        assert_json(
            &AgentText {
                side: Side::Red,
                text: "Choice made. ".to_owned(),
            },
            json!({ "side": "red", "text": "Choice made. " }),
        );
    }
}
