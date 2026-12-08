//! Rounds and their phases.

use serde::{Deserialize, Serialize};

use crate::wire::wire_names;
use crate::{RoundId, Score, Side, Timestamp, TournamentId};

/// The state of a round in the referee's state machine.
///
/// A round moves through the phases in declaration order:
/// `open → attack → in_progress → recovering → finished`. The legal
/// transitions, their conditions and their timeouts belong to the referee's
/// state machine, not to this crate.
///
/// In JSON: `"open"`, `"attack"`, `"in_progress"`, `"recovering"` or
/// `"finished"`.
///
/// # Phases and the six-segment timeline of the UI
///
/// The Live screen draws six segments. They are a presentation of these five
/// phases, not six states:
///
/// | UI segment    | Phase         |
/// | ------------- | ------------- |
/// | Calm          | `open`        |
/// | Attack        | `attack`      |
/// | Detection     | `in_progress` |
/// | Repair        | `in_progress` |
/// | Back to green | `recovering`  |
/// | Reveal        | `finished`    |
///
/// The boundary between Detection and Repair is not a state of the round: the
/// UI derives it from the other events of the stream while the round is
/// `in_progress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// The round exists and the target application is calm: no fault is
    /// active yet.
    Open,
    /// Red's turn: it submits its attack and the referee applies the fault.
    Attack,
    /// The fault is active. Blue investigates, acts and declares its
    /// diagnosis.
    InProgress,
    /// Blue's diagnosis was correct and the fault has been lifted; the referee
    /// waits for the SLOs to come back to green.
    Recovering,
    /// The round is over and its score is final. Red's answer sheet can be
    /// revealed.
    Finished,
}

wire_names!(Phase as "phase" {
    Open => "open",
    Attack => "attack",
    InProgress => "in_progress",
    Recovering => "recovering",
    Finished => "finished",
});

/// One round of a tournament: Red injects one fault, Blue has to detect,
/// diagnose and fix it.
///
/// A `Round` never contains Red's [`Attack`](crate::Attack). The answer sheet
/// is secret while the round is played, and this type is safe to hand to
/// either side at any time, **except its score**: the score so far follows
/// from the answer sheet (a useless action costs Blue at once). The referee
/// serves the agents a round whose score is zero until it is finished, and
/// its final score once it is; the live score is for spectators.
///
/// ```json
/// {
///   "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
///   "tournament_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
///   "number": 7,
///   "phase": "in_progress",
///   "score": { "red": 15, "blue": 20 },
///   "winner": null,
///   "opened_at": "2026-12-07T14:45:00Z",
///   "finished_at": null
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Round {
    /// Identifier of the round.
    pub id: RoundId,
    /// The tournament this round belongs to.
    pub tournament_id: TournamentId,
    /// Position of the round in its tournament, starting at 1 ("Round 07").
    pub number: u32,
    /// Current phase.
    pub phase: Phase,
    /// Points earned by each side in this round so far. Final once the phase
    /// is [`Phase::Finished`]. Always zero, for both sides, in what the
    /// agents are served before the round is finished.
    pub score: Score,
    /// The side that won the round. `null` until the round is finished.
    pub winner: Option<Side>,
    /// When the round entered [`Phase::Open`]. The round clock starts here.
    #[cfg_attr(test, ts(as = "String"))]
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]
    pub opened_at: Timestamp,
    /// When the round entered [`Phase::Finished`]. `null` until then.
    #[cfg_attr(test, ts(as = "Option<String>"))]
    #[cfg_attr(
        feature = "openapi",
        schema(value_type = Option<String>, format = DateTime)
    )]
    pub finished_at: Option<Timestamp>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Phase, Round};
    use crate::testing::{
        assert_json, assert_wire_names, round_id, timestamp, tournament_id, ROUND_ID, TOURNAMENT_ID,
    };
    use crate::{Score, Side};

    #[test]
    fn phase_wire_names() {
        assert_wire_names(
            &Phase::ALL,
            &["open", "attack", "in_progress", "recovering", "finished"],
        );
    }

    #[test]
    fn phases_are_ordered_like_the_state_machine() {
        let mut sorted = Phase::ALL;
        sorted.reverse();
        sorted.sort();

        assert_eq!(sorted, Phase::ALL);
        assert!(Phase::Open < Phase::Finished);
    }

    #[test]
    fn running_round_json() {
        let round = Round {
            id: round_id(),
            tournament_id: tournament_id(),
            number: 7,
            phase: Phase::InProgress,
            score: Score { red: 15, blue: 20 },
            winner: None,
            opened_at: timestamp("2026-12-07T14:45:00Z"),
            finished_at: None,
        };

        assert_json(
            &round,
            json!({
                "id": ROUND_ID,
                "tournament_id": TOURNAMENT_ID,
                "number": 7,
                "phase": "in_progress",
                "score": { "red": 15, "blue": 20 },
                "winner": null,
                "opened_at": "2026-12-07T14:45:00Z",
                "finished_at": null
            }),
        );
    }

    #[test]
    fn finished_round_json() {
        let round = Round {
            id: round_id(),
            tournament_id: tournament_id(),
            number: 7,
            phase: Phase::Finished,
            score: Score {
                red: 135,
                blue: -10,
            },
            winner: Some(Side::Red),
            opened_at: timestamp("2026-12-07T14:45:00Z"),
            finished_at: Some(timestamp("2026-12-07T14:55:00Z")),
        };

        assert_json(
            &round,
            json!({
                "id": ROUND_ID,
                "tournament_id": TOURNAMENT_ID,
                "number": 7,
                "phase": "finished",
                "score": { "red": 135, "blue": -10 },
                "winner": "red",
                "opened_at": "2026-12-07T14:45:00Z",
                "finished_at": "2026-12-07T14:55:00Z"
            }),
        );
    }

    #[test]
    fn optional_fields_may_be_omitted_on_input() {
        let round: Round = serde_json::from_value(json!({
            "id": ROUND_ID,
            "tournament_id": TOURNAMENT_ID,
            "number": 1,
            "phase": "open",
            "score": { "red": 0, "blue": 0 },
            "opened_at": "2026-12-07T14:45:00Z"
        }))
        .unwrap();

        assert_eq!(round.winner, None);
        assert_eq!(round.finished_at, None);
    }
}
