//! Points of the two sides.

use serde::{Deserialize, Serialize};

use crate::Side;

/// The points of both sides, for one round or summed over a tournament.
///
/// Points are signed: penalties (a wrong diagnosis, a useless action) can take
/// a side below zero. How points are earned is the referee's scoring table,
/// not part of this crate.
///
/// ```json
/// { "red": 135, "blue": 40 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Score {
    /// Points of the Red side.
    pub red: i32,
    /// Points of the Blue side.
    pub blue: i32,
}

impl Score {
    /// The points of one side.
    #[must_use]
    pub const fn points(self, side: Side) -> i32 {
        match side {
            Side::Red => self.red,
            Side::Blue => self.blue,
        }
    }
}

/// Payload of the `score.updated` event: the scores after a change.
///
/// Both totals are sent every time so a consumer never has to add points up
/// itself.
///
/// ```json
/// {
///   "round": { "red": 15, "blue": 60 },
///   "tournament": { "red": 427, "blue": 598 }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ScoreUpdate {
    /// Points earned in the current round so far (the per-step points of the
    /// Replay screen).
    pub round: Score,
    /// Running total of the tournament, current round included (the big scores
    /// of the Live screen).
    pub tournament: Score,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Score, ScoreUpdate};
    use crate::testing::assert_json;
    use crate::Side;

    #[test]
    fn score_json() {
        assert_json(
            &Score { red: 135, blue: 40 },
            json!({ "red": 135, "blue": 40 }),
        );
    }

    #[test]
    fn scores_can_be_negative() {
        assert_json(
            &Score { red: 0, blue: -10 },
            json!({ "red": 0, "blue": -10 }),
        );
    }

    #[test]
    fn default_score_is_zero_for_both_sides() {
        assert_eq!(Score::default(), Score { red: 0, blue: 0 });
    }

    #[test]
    fn points_returns_the_points_of_the_given_side() {
        let score = Score { red: 135, blue: 40 };

        assert_eq!(score.points(Side::Red), 135);
        assert_eq!(score.points(Side::Blue), 40);
    }

    #[test]
    fn score_update_json() {
        let update = ScoreUpdate {
            round: Score { red: 15, blue: 60 },
            tournament: Score {
                red: 427,
                blue: 598,
            },
        };

        assert_json(
            &update,
            json!({
                "round": { "red": 15, "blue": 60 },
                "tournament": { "red": 427, "blue": 598 }
            }),
        );
    }
}
