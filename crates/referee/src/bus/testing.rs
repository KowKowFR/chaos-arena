//! Values the unit tests of the bus and of the live endpoint share.

use common::{
    AgentText, EventPayload, Phase, PhaseChange, Round, RoundId, Score, Side, Timestamp, ToolCall,
    ToolCallId, ToolName, ToolVerdict, TournamentId,
};
use sqlx::types::Uuid;

pub(crate) fn round_id(n: u32) -> RoundId {
    RoundId(Uuid::from_u128(
        0x0193_a0c2_7d1e_7b3a_9c4f_0001_0000_0000 + u128::from(n),
    ))
}

pub(crate) fn at(rfc_3339: &str) -> Timestamp {
    rfc_3339.parse().unwrap()
}

/// `round.opened` of round `number`.
pub(crate) fn opened(number: u32) -> EventPayload {
    EventPayload::RoundOpened(Round {
        id: round_id(number),
        tournament_id: TournamentId(Uuid::from_u128(7)),
        number,
        phase: Phase::Open,
        score: Score::default(),
        winner: None,
        opened_at: at("2026-12-07T14:45:00Z"),
        finished_at: None,
    })
}

/// `round.finished` of round `number`, won by Blue.
pub(crate) fn finished(number: u32) -> EventPayload {
    EventPayload::RoundFinished(Round {
        id: round_id(number),
        tournament_id: TournamentId(Uuid::from_u128(7)),
        number,
        phase: Phase::Finished,
        score: Score { red: 5, blue: 40 },
        winner: Some(Side::Blue),
        opened_at: at("2026-12-07T14:45:00Z"),
        finished_at: Some(at("2026-12-07T14:55:00Z")),
    })
}

pub(crate) fn phase(phase: Phase) -> EventPayload {
    EventPayload::RoundPhase(PhaseChange { phase })
}

pub(crate) fn text(side: Side, text: &str) -> EventPayload {
    EventPayload::AgentText(AgentText {
        side,
        text: text.to_owned(),
    })
}

/// An allowed call to `pods` by `side`.
pub(crate) fn tool_call(side: Side) -> EventPayload {
    EventPayload::ToolCall(ToolCall {
        id: ToolCallId(Uuid::from_u128(42)),
        side,
        tool: ToolName::Pods,
        args: serde_json::Map::new(),
        verdict: ToolVerdict::Allowed,
    })
}
