//! What an agent sees of the round being played, and its budgets.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::read_api::{AiPlayer, BluePlayer, RedPlayer, Rules};
use crate::{Phase, Round, RoundId, Side, Timestamp};

/// Marks a state of the game an agent has already seen, so that the next
/// `GET /agents/rounds/current` can wait for something else.
///
/// The value is opaque: the agent sends back, in the `after` query parameter,
/// the cursor of the last [`CurrentRound`] it received, and never builds or
/// inspects one. The referee changes it exactly when the round or its phase
/// changes. It is derived from the state and not from a counter, so it stays
/// valid across a restart of the referee.
///
/// In JSON it is a string.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Cursor(pub String);

impl Cursor {
    /// The cursor as text, for the `after` query parameter.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The answer to `GET /agents/rounds/current`: the round being played, as the
/// calling side may see it.
///
/// This is how an agent learns which round is running, in which phase, and
/// whether it is its turn, without polling in a loop and without the referee
/// calling it: the request is held until [`cursor`](Self::cursor) differs
/// from the `after` parameter, or until `wait_ms` has passed.
///
/// ```json
/// {
///   "cursor": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01:in_progress",
///   "side": "blue",
///   "now": "2026-12-07T14:47:00Z",
///   "status": {
///     "round": {
///       "id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01",
///       "tournament_id": "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00",
///       "number": 7,
///       "phase": "in_progress",
///       "score": { "red": 0, "blue": 0 },
///       "winner": null,
///       "opened_at": "2026-12-07T14:45:00Z",
///       "finished_at": null
///     },
///     "phase_deadline": "2026-12-07T14:52:00Z",
///     "budget": {
///       "calls": { "used": 0, "limit": 30 },
///       "actions": { "used": 0, "limit": 4 },
///       "diagnoses": { "used": 0, "limit": 3 }
///     },
///     "player": { "kind": "ai", "model": "claude-opus-5-5", "connection": "api_credits" }
///   }
/// }
/// ```
///
/// It never carries anything about Red's attack, whichever side asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentRound {
    /// What to send as `after` to wait for the next change.
    pub cursor: Cursor,
    /// The side the referee recognised from the key. An agent started with
    /// the key of the other side finds out here, before it plays.
    pub side: Side,
    /// The referee's clock when it answered. Deadlines are read against this
    /// clock, never against the agent's own.
    pub now: Timestamp,
    /// The most recent round, whatever its phase; a finished round stays here
    /// until the next one is opened. `null` when no round has been opened
    /// yet.
    pub status: Option<RoundStatus>,
}

impl CurrentRound {
    /// The id of the round, when there is one.
    #[must_use]
    pub fn round_id(&self) -> Option<RoundId> {
        self.status.as_ref().map(|status| status.round.id)
    }

    /// The phase of the round, when there is one.
    #[must_use]
    pub fn phase(&self) -> Option<Phase> {
        self.status.as_ref().map(|status| status.round.phase)
    }

    /// Whether the referee is waiting for the calling side: there is a round,
    /// and [`side_to_move`] of its phase is [`side`](Self::side).
    #[must_use]
    pub fn is_my_turn(&self) -> bool {
        self.phase().and_then(side_to_move) == Some(self.side)
    }
}

/// A round as one side may see it: the round, the deadline of its phase,
/// the side's own budget and who plays the side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundStatus {
    /// The round. A [`Round`] is safe to hand to either side at any time.
    pub round: Round,
    /// When the current phase times out and the round ends, on the referee's
    /// clock (compare with [`CurrentRound::now`]). `null` once the round is
    /// finished. The duration of each phase is the referee's configuration.
    pub phase_deadline: Option<Timestamp>,
    /// What the calling side has used of its budget in this round. An agent
    /// that restarts in the middle of a round resumes from here.
    pub budget: Budget,
    /// Who plays the calling side in this round, as the configuration of the
    /// round's tournament chooses it: the model and its connection, or the
    /// baseline of the side. Only the calling side's own player: an agent
    /// never learns who plays the other side. `null` (or left out) when the
    /// referee does not tell; the agent then plays the model of its own
    /// configuration.
    #[serde(default)]
    pub player: Option<Player>,
    /// The rules of the round's tournament: whether the referee lifts a
    /// fault Blue names, how many faults an attack may combine. `null` (or
    /// left out) when the referee does not tell; the agent then plays by the
    /// standard rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Rules>,
    /// The preventive defences in place in the demo app, told to Blue only.
    /// `null` (or left out) when there is none, and always for Red.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defences: Option<crate::read_api::Defences>,
}

impl RoundStatus {
    /// The model that plays the calling side in this round, when the referee
    /// names one: `None` when it does not tell, or when a baseline plays.
    #[must_use]
    pub fn model(&self) -> Option<&AiPlayer> {
        self.player.as_ref().and_then(Player::ai)
    }
}

/// Who plays one side in a round: a model, or the baseline of that side.
///
/// The JSON is the one of [`RedPlayer`] for Red and of [`BluePlayer`] for
/// Blue, an object tagged by `kind`; this type holds either, because
/// [`RoundStatus`] is the same for both sides. `random` is only ever served
/// to Red, and `runbook` to Blue.
///
/// ```json
/// { "kind": "ai", "model": "claude-opus-5-5", "connection": "api_credits" }
/// ```
///
/// ```json
/// { "kind": "random", "seed": 42 }
/// ```
///
/// ```json
/// { "kind": "runbook" }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Player {
    /// A model, reached through its connection.
    Ai(AiPlayer),
    /// Red's baseline: an allowed fault drawn at random.
    Random {
        /// Seed of the draws, as the tournament records it.
        seed: Option<u32>,
    },
    /// Blue's baseline: a script with fixed rules.
    Runbook,
}

impl Player {
    /// The model player, or `None` for a baseline.
    #[must_use]
    pub const fn ai(&self) -> Option<&AiPlayer> {
        match self {
            Self::Ai(player) => Some(player),
            Self::Random { .. } | Self::Runbook => None,
        }
    }
}

impl From<RedPlayer> for Player {
    fn from(player: RedPlayer) -> Self {
        match player {
            RedPlayer::Ai(ai) => Self::Ai(ai),
            RedPlayer::Random { seed } => Self::Random { seed },
        }
    }
}

impl From<BluePlayer> for Player {
    fn from(player: BluePlayer) -> Self {
        match player {
            BluePlayer::Ai(ai) => Self::Ai(ai),
            BluePlayer::Runbook => Self::Runbook,
        }
    }
}

/// The side the referee is waiting for in `phase`: Red in `attack`, Blue in
/// `in_progress`, nobody in the other phases.
///
/// An agent acts only on its turn: the attack, the briefing, the tool calls
/// and the diagnosis are refused with `wrong_phase` outside of it.
#[must_use]
pub const fn side_to_move(phase: Phase) -> Option<Side> {
    match phase {
        Phase::Attack => Some(Side::Red),
        Phase::InProgress => Some(Side::Blue),
        Phase::Open | Phase::Recovering | Phase::Finished => None,
    }
}

/// How much of a limited resource a side has used in a round.
///
/// ```json
/// { "used": 12, "limit": 30 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Quota {
    /// How many were used so far.
    pub used: u32,
    /// How many the side gets in a round. Decided by the referee; `0` when
    /// the side gets none.
    pub limit: u32,
}

impl Quota {
    /// How many are left.
    #[must_use]
    pub const fn remaining(self) -> u32 {
        self.limit.saturating_sub(self.used)
    }

    /// Whether none is left.
    #[must_use]
    pub const fn is_exhausted(self) -> bool {
        self.remaining() == 0
    }
}

/// The budget of one side in one round, as the referee counts it.
///
/// It comes back with every tool call and every diagnosis, so the agent loop
/// can tell its model what is left instead of counting on its own.
///
/// What is counted:
///
/// - `calls`: every tool call the referee rules on, refused ones included,
///   and `declare` included. A request answered with an HTTP error, or a
///   replay of an idempotency key, is not a new call.
/// - `actions`: the action tools that were allowed. A refused action does
///   not use one.
/// - `diagnoses`: the diagnoses that were graded. A refused `declare` does
///   not use an attempt.
///
/// ```json
/// {
///   "calls": { "used": 12, "limit": 30 },
///   "actions": { "used": 1, "limit": 4 },
///   "diagnoses": { "used": 1, "limit": 3 }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Budget {
    /// Tool calls of any kind.
    pub calls: Quota,
    /// Action tools: `restart`, `scale`, `rollback`, `set_memory_limit`.
    pub actions: Quota,
    /// Diagnosis attempts.
    pub diagnoses: Quota,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{side_to_move, Budget, CurrentRound, Cursor, Player, Quota, RoundStatus};
    use crate::read_api::{AiPlayer, BluePlayer, Connection, RedPlayer};
    use crate::testing::{
        assert_json, round_id, timestamp, tournament_id, ROUND_ID, TOURNAMENT_ID,
    };
    use crate::{Phase, Round, Score, Side};

    fn budget() -> Budget {
        Budget {
            calls: Quota {
                used: 12,
                limit: 30,
            },
            actions: Quota { used: 1, limit: 4 },
            diagnoses: Quota { used: 1, limit: 3 },
        }
    }

    fn current(side: Side, phase: Phase) -> CurrentRound {
        CurrentRound {
            cursor: Cursor(format!("{ROUND_ID}:{phase}")),
            side,
            now: timestamp("2026-12-07T14:47:00Z"),
            status: Some(RoundStatus {
                defences: None,
                round: Round {
                    id: round_id(),
                    tournament_id: tournament_id(),
                    number: 7,
                    phase,
                    score: Score::default(),
                    winner: None,
                    opened_at: timestamp("2026-12-07T14:45:00Z"),
                    finished_at: None,
                },
                phase_deadline: Some(timestamp("2026-12-07T14:52:00Z")),
                budget: budget(),
                player: Some(Player::Ai(AiPlayer::new("claude-opus-5-5"))),
                rules: None,
            }),
        }
    }

    #[test]
    fn cursor_is_an_opaque_string() {
        let cursor = Cursor("0193a0c2:in_progress".to_owned());

        assert_json(&cursor, json!("0193a0c2:in_progress"));
        assert_eq!(cursor.as_str(), "0193a0c2:in_progress");
        assert_eq!(cursor.to_string(), "0193a0c2:in_progress");
    }

    #[test]
    fn current_round_json() {
        assert_json(
            &current(Side::Blue, Phase::InProgress),
            json!({
                "cursor": format!("{ROUND_ID}:in_progress"),
                "side": "blue",
                "now": "2026-12-07T14:47:00Z",
                "status": {
                    "round": {
                        "id": ROUND_ID,
                        "tournament_id": TOURNAMENT_ID,
                        "number": 7,
                        "phase": "in_progress",
                        "score": { "red": 0, "blue": 0 },
                        "winner": null,
                        "opened_at": "2026-12-07T14:45:00Z",
                        "finished_at": null
                    },
                    "phase_deadline": "2026-12-07T14:52:00Z",
                    "budget": {
                        "calls": { "used": 12, "limit": 30 },
                        "actions": { "used": 1, "limit": 4 },
                        "diagnoses": { "used": 1, "limit": 3 }
                    },
                    "player": {
                        "kind": "ai",
                        "model": "claude-opus-5-5",
                        "connection": "api_credits"
                    }
                }
            }),
        );
    }

    #[test]
    fn a_player_is_written_like_the_player_of_its_side() {
        let players = [
            Player::from(RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5"))),
            Player::from(RedPlayer::Random { seed: Some(42) }),
            Player::from(BluePlayer::Ai(AiPlayer {
                model: "llama3.3".to_owned(),
                connection: Connection::LocalOllama,
            })),
            Player::from(BluePlayer::Runbook),
        ];
        let sides = [
            serde_json::to_value(RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5"))).unwrap(),
            serde_json::to_value(RedPlayer::Random { seed: Some(42) }).unwrap(),
            serde_json::to_value(BluePlayer::Ai(AiPlayer {
                model: "llama3.3".to_owned(),
                connection: Connection::LocalOllama,
            }))
            .unwrap(),
            serde_json::to_value(BluePlayer::Runbook).unwrap(),
        ];

        for (player, side) in players.iter().zip(sides) {
            assert_json(player, side);
        }
        assert_json(&players[3], json!({ "kind": "runbook" }));
        assert_eq!(
            players[0].ai().map(|ai| ai.model.as_str()),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(players[1].ai(), None);
        assert_eq!(players[3].ai(), None);
    }

    #[test]
    fn a_status_without_a_player_leaves_the_model_to_the_agent() {
        let status: RoundStatus = serde_json::from_value(json!({
            "round": {
                "id": ROUND_ID,
                "tournament_id": TOURNAMENT_ID,
                "number": 7,
                "phase": "attack",
                "score": { "red": 0, "blue": 0 },
                "winner": null,
                "opened_at": "2026-12-07T14:45:00Z",
                "finished_at": null
            },
            "phase_deadline": null,
            "budget": budget()
        }))
        .unwrap();

        assert_eq!(status.player, None);
        assert_eq!(status.model(), None);

        let runbook = RoundStatus {
            player: Some(Player::Runbook),
            ..status.clone()
        };
        assert_eq!(runbook.model(), None);
        let local = RoundStatus {
            player: Some(Player::Ai(AiPlayer {
                model: "qwen3".to_owned(),
                connection: Connection::LocalOllama,
            })),
            ..status
        };
        assert_eq!(
            local.model().map(|ai| (ai.model.as_str(), ai.connection)),
            Some(("qwen3", Connection::LocalOllama))
        );
    }

    #[test]
    fn current_round_without_a_round_json() {
        let idle = CurrentRound {
            cursor: Cursor("idle".to_owned()),
            side: Side::Red,
            now: timestamp("2026-12-07T14:44:00Z"),
            status: None,
        };

        assert_json(
            &idle,
            json!({
                "cursor": "idle",
                "side": "red",
                "now": "2026-12-07T14:44:00Z",
                "status": null
            }),
        );
        assert_eq!(idle.round_id(), None);
        assert_eq!(idle.phase(), None);
        assert!(!idle.is_my_turn());
    }

    #[test]
    fn optional_fields_may_be_omitted_on_input() {
        let idle: CurrentRound = serde_json::from_value(json!({
            "cursor": "idle",
            "side": "blue",
            "now": "2026-12-07T14:44:00Z"
        }))
        .unwrap();

        assert_eq!(idle.status, None);
    }

    #[test]
    fn accessors_read_the_round_of_the_status() {
        let current = current(Side::Blue, Phase::InProgress);

        assert_eq!(current.round_id(), Some(round_id()));
        assert_eq!(current.phase(), Some(Phase::InProgress));
    }

    #[test]
    fn red_moves_in_attack_and_blue_in_in_progress() {
        let to_move: Vec<Option<Side>> = Phase::ALL.into_iter().map(side_to_move).collect();

        assert_eq!(
            to_move,
            [None, Some(Side::Red), Some(Side::Blue), None, None]
        );
    }

    #[test]
    fn is_my_turn_compares_the_side_with_the_side_to_move() {
        for phase in Phase::ALL {
            for side in Side::ALL {
                assert_eq!(
                    current(side, phase).is_my_turn(),
                    side_to_move(phase) == Some(side),
                    "{side} in {phase}"
                );
            }
        }
    }

    #[test]
    fn quota_json_and_what_is_left() {
        let quota = Quota {
            used: 12,
            limit: 30,
        };

        assert_json(&quota, json!({ "used": 12, "limit": 30 }));
        assert_eq!(quota.remaining(), 18);
        assert!(!quota.is_exhausted());
    }

    #[test]
    fn a_quota_never_has_less_than_nothing_left() {
        let spent = Quota { used: 4, limit: 4 };
        let overspent = Quota { used: 5, limit: 4 };
        let none = Quota::default();

        assert_eq!(spent.remaining(), 0);
        assert_eq!(overspent.remaining(), 0);
        assert!(spent.is_exhausted() && overspent.is_exhausted() && none.is_exhausted());
    }

    #[test]
    fn budget_json() {
        assert_json(
            &budget(),
            json!({
                "calls": { "used": 12, "limit": 30 },
                "actions": { "used": 1, "limit": 4 },
                "diagnoses": { "used": 1, "limit": 3 }
            }),
        );
    }
}
