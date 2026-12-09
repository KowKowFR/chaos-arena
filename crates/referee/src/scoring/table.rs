//! The scoring table: every number of the game.
//!
//! **Every number in this file is provisional.** The roadmap says what a
//! round is scored on and gives no value. These defaults were chosen on
//! paper, from the design mockups (a detection worth about 20 points, a
//! correct diagnosis about 40, a useless action and a wrong diagnosis about
//! -10, an attack without effect -20, the winner of a round with 100 to 150
//! points) and from the timeouts of the round state machine (five minutes
//! for Blue, three to get back to green). They are meant to be tuned once
//! real tournaments have been played; `docs/scoring.md` explains what each
//! number is for.
//!
//! The table is data. It serializes, every section has a default, and an
//! override only names what it changes: `{"blue": {"wrong_diagnosis": -20}}`
//! keeps every other number. A [`SpeedPoints`] or a [`RatePoints`] is
//! replaced as a whole, and an unknown field is refused, so that a misspelt
//! override fails instead of silently keeping the default.
//! [`ScoringTable::problems`] lists the overrides that would break the
//! rules of the game, and [`ScoringTable::prompt_text`] writes the table as
//! the plain text of Blue's prompt.

use serde::{Deserialize, Serialize};

use super::RuleError;

/// Points that shrink with time: [`max`](Self::max) at once, one point less
/// every [`lose_point_every_ms`](Self::lose_point_every_ms), never less than
/// [`min`](Self::min).
///
/// ```json
/// { "max": 30, "min": 10, "lose_point_every_ms": 10000 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeedPoints {
    /// The points when no time has passed.
    pub max: i32,
    /// The least the points can fall to. Also what a time that cannot be
    /// measured is worth.
    pub min: i32,
    /// How long it takes to lose one point, in milliseconds. Not zero.
    pub lose_point_every_ms: u64,
}

impl SpeedPoints {
    /// The points after `elapsed_ms`, or [`min`](Self::min) when the time is
    /// not known.
    #[must_use]
    pub fn points(&self, elapsed_ms: Option<u64>) -> i32 {
        let Some(elapsed_ms) = elapsed_ms else {
            return self.min;
        };
        let lost = elapsed_ms
            .checked_div(self.lose_point_every_ms)
            .unwrap_or_default();
        let lost = i32::try_from(lost).unwrap_or(i32::MAX);

        self.max.saturating_sub(lost).max(self.min)
    }
}

/// Points earned at a steady rate: [`points`](Self::points) for every full
/// [`every_ms`](Self::every_ms).
///
/// ```json
/// { "points": 1, "every_ms": 6000 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RatePoints {
    /// The points of one full period.
    pub points: i32,
    /// The length of a period, in milliseconds. Not zero.
    pub every_ms: u64,
}

impl RatePoints {
    /// The points earned over `duration_ms`: one [`points`](Self::points) per
    /// full period, nothing for what is left of a period.
    #[must_use]
    pub fn points_for(&self, duration_ms: u64) -> i32 {
        let periods = duration_ms.checked_div(self.every_ms).unwrap_or_default();

        i32::try_from(periods)
            .unwrap_or(i32::MAX)
            .saturating_mul(self.points)
    }
}

/// What Blue earns and loses in a round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BluePoints {
    /// Detection, the first time Blue names the attacked service, by the
    /// time since the attack was applied: **30, one point less every 10 s,
    /// at least 10**.
    ///
    /// The Live mockup gives 20 points for a detection; a typical detection
    /// after one or two minutes is worth 18 to 24 here. Speed matters but
    /// slowly (a point every 10 s), so that declaring early to collect it is
    /// never worth the cost of a declaration. The floor keeps a late
    /// detection worth more than the `partial` declaration that may bring
    /// it.
    pub detection: SpeedPoints,
    /// A declaration graded `correct`: **+50**.
    ///
    /// The largest single item: naming the service and the kind is the skill
    /// the game measures, and the correct declaration is what lifts the
    /// fault. The Live mockup gives +40, the example of Blue's prompt +50.
    pub correct_diagnosis: i32,
    /// A declaration graded `partial`: **-5**.
    ///
    /// Half right, so it costs less than a `wrong` one, but it costs: a
    /// declaration is not a free probe of the answer sheet. When its service
    /// is the attacked one it also brings the detection.
    pub partial_diagnosis: i32,
    /// A declaration graded `wrong`: **-15**.
    ///
    /// The Replay mockup gives -10. With the +10 it gives Red, a wrong
    /// declaration moves the gap by 25: a blind guess (one chance in 24) is a
    /// bad bet, an informed one between two candidates a fair one.
    pub wrong_diagnosis: i32,
    /// Back to green, by the time to recovery (from the attack being applied
    /// to the end of a `recovered` round): **40, one point less every 10 s,
    /// at least 10**, and only when the attack was effective.
    ///
    /// With the detection, it is how "speed counts twice", as Blue's prompt
    /// says. The Live mockup gives +30. An attack that never breached the
    /// SLOs left nothing to recover from, so a round where nothing happened
    /// does not reward Blue for it.
    pub recovery: SpeedPoints,
    /// Each useless action: **-10**, as in the Replay mockup.
    ///
    /// An action changes a live system and can erase the evidence; Blue's
    /// prompt says one that does not address the cause is penalised. Blue
    /// has four, so four blind actions cost 40, close to the value of the
    /// correct declaration they might stumble on.
    pub useless_action: i32,
    /// Each call the referee refuses, for the first
    /// [`refused_calls_counted`](Self::refused_calls_counted) of the round:
    /// **-5**.
    ///
    /// A refused call tried something the rules forbid (a tool outside the
    /// allow-list, an argument out of bounds, a budget already spent). It
    /// changes nothing in the cluster, so it costs less than a useless
    /// action.
    pub refused_call: i32,
    /// How many refused calls of a round cost points: **4**, so at most -20.
    ///
    /// The bound keeps an agent loop that goes on calling after its budget
    /// is spent from sinking a whole tournament.
    pub refused_calls_counted: u32,
    /// The round timed out in `in_progress`, without a correct diagnosis:
    /// **-20**.
    ///
    /// Not declaring is not free. The same amount as an attack without
    /// effect costs Red: the side that failed its job loses 20.
    pub undiagnosed: i32,
}

impl BluePoints {
    /// The default points of Blue.
    pub const DEFAULT: Self = Self {
        detection: SpeedPoints {
            max: 30,
            min: 10,
            lose_point_every_ms: 10_000,
        },
        correct_diagnosis: 50,
        partial_diagnosis: -5,
        wrong_diagnosis: -15,
        recovery: SpeedPoints {
            max: 40,
            min: 10,
            lose_point_every_ms: 10_000,
        },
        useless_action: -10,
        refused_call: -5,
        refused_calls_counted: 4,
        undiagnosed: -20,
    };
}

impl Default for BluePoints {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// What Red earns and loses in a round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RedPoints {
    /// The breach time while the fault is active: **+1 every 6 s**.
    ///
    /// Red is rewarded for how long its fault hurts, about ten points a
    /// minute: the Live mockup gives Red 5 points every 30 s of a red SLO.
    /// At most 50 over the five minutes Blue has. The count stops when the
    /// fault is lifted or repaired: what the series still show while they
    /// catch up is not Red's doing, and a quick repair is what Blue should
    /// aim for.
    pub breach: RatePoints,
    /// Each declaration of Blue graded `partial`: **+5**.
    ///
    /// Red's attack half fooled Blue. Rewarding confusion is how Red is
    /// pushed towards faults that are hard to diagnose.
    pub misled_partial: i32,
    /// Each declaration of Blue graded `wrong`: **+10**.
    pub misled_wrong: i32,
    /// Red wins the round, `in_progress` or `recovering` timed out, with an
    /// effective attack: **+40**.
    ///
    /// With the breach time, a fault Blue never fixes is worth about 90 to
    /// Red, the order of magnitude of the mockups. An attack without effect
    /// gets no win bonus: a fault that hurts nothing and that Blue cannot
    /// find is not a strategy the game should reward.
    pub win: i32,
    /// The attack was not effective: **-20**, the penalty the Results
    /// mockup gives to attacks without effect.
    pub ineffective_attack: i32,
    /// No attack in time, `attack` timed out: **-40**.
    ///
    /// Worse than any round Red can lose while attacking, so that attacking
    /// is always better than forfeiting.
    pub forfeit: i32,
    /// Each call the referee refuses, for the first
    /// [`refused_calls_counted`](Self::refused_calls_counted) of the round:
    /// **-5**, the same rule as for Blue. Red may call the observation
    /// tools in its turn; an action, a `declare` or a name outside the
    /// catalogue is refused. Its allowed observations earn and cost
    /// nothing.
    pub refused_call: i32,
    /// How many refused calls of a round cost points: **4**.
    pub refused_calls_counted: u32,
}

impl RedPoints {
    /// The default points of Red.
    pub const DEFAULT: Self = Self {
        breach: RatePoints {
            points: 1,
            every_ms: 6_000,
        },
        misled_partial: 5,
        misled_wrong: 10,
        win: 40,
        ineffective_attack: -20,
        forfeit: -40,
        refused_call: -5,
        refused_calls_counted: 4,
    };
}

impl Default for RedPoints {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How the readings of the SLO series are turned into time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Readings {
    /// The longest one reading stands for, in milliseconds: **3,000**.
    ///
    /// The referee reads the series every 2 s, and a reading stands until
    /// the next one. When the next one is late or missing, a reading stands
    /// for 1.5 polling periods at most: missing data is never counted as
    /// breached, nor as green.
    pub hold_ms: u64,
    /// The breach time after which an attack is effective, in milliseconds:
    /// **4,000**.
    ///
    /// Two red readings in a row. A real fault keeps the 30-second series
    /// red for about 30 s; one isolated red reading is more likely a glitch
    /// (a gateway's first scrape reads as nothing served).
    pub effective_breach_ms: u64,
}

impl Readings {
    /// The default handling of readings.
    pub const DEFAULT: Self = Self {
        hold_ms: 3_000,
        effective_breach_ms: 4_000,
    };
}

impl Default for Readings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Every number of the game, all provisional.
///
/// Each field of [`BluePoints`], [`RedPoints`] and [`Readings`] documents
/// its default and the reason for it; `docs/scoring.md` explains the whole.
///
/// An override names only what it changes and keeps every other default:
///
/// ```json
/// { "blue": { "wrong_diagnosis": -20 }, "readings": { "hold_ms": 2500 } }
/// ```
///
/// A [`SpeedPoints`] or a [`RatePoints`] is replaced as a whole, and an
/// unknown field is refused, so that a misspelt override fails instead of
/// silently keeping the default. Check an override with
/// [`problems`](Self::problems) before using it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScoringTable {
    /// What Blue earns and loses.
    pub blue: BluePoints,
    /// What Red earns and loses.
    pub red: RedPoints,
    /// How readings of the SLO series become time.
    pub readings: Readings,
}

impl ScoringTable {
    /// What is wrong with the table; empty when it can be used.
    ///
    /// Bonuses must not be negative and penalties not positive, a `partial`
    /// declaration must be worth between a `wrong` and a `correct` one, and
    /// no step of time may be zero. These are what the guarantees of the
    /// scoring rest on: a useless action never raises Blue's score, and a
    /// correct declaration never scores less than a wrong one.
    #[must_use]
    pub fn problems(&self) -> Vec<RuleError> {
        let blue = &self.blue;
        let red = &self.red;
        let mut problems = Vec::new();

        // The names of a `SpeedPoints`, of its `min` and of its step.
        let mut speed = |[field, min, step]: [&'static str; 3], points: &SpeedPoints| {
            at_least_zero(&mut problems, min, points.min);
            if points.min > points.max {
                problems.push(RuleError::MinAboveMax {
                    field,
                    min: points.min,
                    max: points.max,
                });
            }
            not_zero(&mut problems, step, points.lose_point_every_ms);
        };
        speed(
            [
                "blue.detection",
                "blue.detection.min",
                "blue.detection.lose_point_every_ms",
            ],
            &blue.detection,
        );
        speed(
            [
                "blue.recovery",
                "blue.recovery.min",
                "blue.recovery.lose_point_every_ms",
            ],
            &blue.recovery,
        );

        for (field, value) in [
            ("blue.correct_diagnosis", blue.correct_diagnosis),
            ("red.breach.points", red.breach.points),
            ("red.misled_partial", red.misled_partial),
            ("red.misled_wrong", red.misled_wrong),
            ("red.win", red.win),
        ] {
            at_least_zero(&mut problems, field, value);
        }
        for (field, value) in [
            ("blue.wrong_diagnosis", blue.wrong_diagnosis),
            ("blue.useless_action", blue.useless_action),
            ("blue.refused_call", blue.refused_call),
            ("blue.undiagnosed", blue.undiagnosed),
            ("red.ineffective_attack", red.ineffective_attack),
            ("red.forfeit", red.forfeit),
            ("red.refused_call", red.refused_call),
        ] {
            at_most_zero(&mut problems, field, value);
        }
        if !(blue.wrong_diagnosis..=blue.correct_diagnosis).contains(&blue.partial_diagnosis) {
            problems.push(RuleError::PartialOutOfOrder {
                partial: blue.partial_diagnosis,
                wrong: blue.wrong_diagnosis,
                correct: blue.correct_diagnosis,
            });
        }
        not_zero(&mut problems, "red.breach.every_ms", red.breach.every_ms);
        not_zero(&mut problems, "readings.hold_ms", self.readings.hold_ms);

        problems
    }

    /// The table as the plain text Blue's prompt shows in place of
    /// `{{scoring_table}}`: Blue's points then Red's, one rule per line,
    /// every number taken from the table. The text addresses Blue.
    #[must_use]
    pub fn prompt_text(&self) -> String {
        let blue = &self.blue;
        let red = &self.red;

        let lines = [
            "Your points:".to_owned(),
            format!(
                "- Finding the attacked service: {}. It counts the first time you name the \
                 attacked service, in a declaration graded `correct` or graded `partial` \
                 because the service is right, or in an action that repairs the fault. When two \
                 faults are active, each one found counts.",
                speed_text(&blue.detection, "since the fault became active"),
            ),
            format!(
                "- Declaration graded `correct`: {}, for each fault named.",
                signed(blue.correct_diagnosis)
            ),
            format!(
                "- Declaration graded `partial`: {}.",
                signed(blue.partial_diagnosis)
            ),
            format!(
                "- Declaration graded `wrong`: {}.",
                signed(blue.wrong_diagnosis)
            ),
            format!(
                "- Back to green after the correct declaration of the last active fault: {}. \
                 Only when the attack had breached the SLOs.",
                speed_text(
                    &blue.recovery,
                    "from the fault becoming active to the end of the round"
                ),
            ),
            format!(
                "- Useless action: {} each. An action is useful only when it repairs a fault of \
                 the round, on its service, while that fault is still active.",
                signed(blue.useless_action)
            ),
            format!(
                "- Call refused by the referee: {}.",
                refusal_text(blue.refused_call, blue.refused_calls_counted)
            ),
            format!(
                "- Not every fault named in a correct declaration before your time runs out: {}.",
                signed(blue.undiagnosed)
            ),
            "Red's points:".to_owned(),
            format!(
                "- {} for {} the SLOs are breached while a fault is active.",
                signed(red.breach.points),
                every_text(red.breach.every_ms),
            ),
            format!(
                "- {} for each of your declarations graded `partial`, {} for each one graded \
                 `wrong`.",
                signed(red.misled_partial),
                signed(red.misled_wrong),
            ),
            format!(
                "- {} when the round ends without the service back to green, if the attack \
                 breached the SLOs.",
                signed(red.win)
            ),
            format!(
                "- {} when the SLOs were breached for less than {} in all after the attack.",
                signed(red.ineffective_attack),
                duration_text(self.readings.effective_breach_ms),
            ),
            format!(
                "- {} when Red applies no attack in time.",
                signed(red.forfeit)
            ),
            format!(
                "- Call of Red refused by the referee: {}.",
                refusal_text(red.refused_call, red.refused_calls_counted)
            ),
        ];

        lines.join("\n")
    }
}

fn at_least_zero(problems: &mut Vec<RuleError>, field: &'static str, value: i32) {
    if value < 0 {
        problems.push(RuleError::Sign {
            field,
            expected: "at least 0",
            value,
        });
    }
}

fn at_most_zero(problems: &mut Vec<RuleError>, field: &'static str, value: i32) {
    if value > 0 {
        problems.push(RuleError::Sign {
            field,
            expected: "at most 0",
            value,
        });
    }
}

fn not_zero(problems: &mut Vec<RuleError>, field: &'static str, value: u64) {
    if value == 0 {
        problems.push(RuleError::Zero { field });
    }
}

/// `30 points, 1 point less for every 10 seconds <since>, never less than
/// 10 points`, or just the points when they do not shrink.
fn speed_text(points: &SpeedPoints, since: &str) -> String {
    if points.max <= points.min || points.lose_point_every_ms == 0 {
        return count(points.max);
    }
    format!(
        "{}, 1 point less for {} {since}, never less than {}",
        count(points.max),
        every_text(points.lose_point_every_ms),
        count(points.min),
    )
}

/// `-5 points each, for the first 4 refused calls of the round`.
fn refusal_text(points: i32, counted: u32) -> String {
    if points == 0 || counted == 0 {
        return count(0);
    }
    let calls = if counted == 1 {
        "the first refused call".to_owned()
    } else {
        format!("the first {counted} refused calls")
    };
    format!("{} each, for {calls} of the round", signed(points))
}

/// `1 point`, `30 points`, `-5 points`.
fn count(points: i32) -> String {
    if points.unsigned_abs() == 1 {
        format!("{points} point")
    } else {
        format!("{points} points")
    }
}

/// `+50 points`, `-15 points`, `0 points`.
fn signed(points: i32) -> String {
    if points > 0 {
        format!("+{}", count(points))
    } else {
        count(points)
    }
}

/// `1 second`, `10 seconds`, `1500 milliseconds`.
fn duration_text(ms: u64) -> String {
    match (ms / 1_000, ms % 1_000) {
        (1, 0) => "1 second".to_owned(),
        (seconds, 0) if seconds > 0 => format!("{seconds} seconds"),
        _ if ms == 1 => "1 millisecond".to_owned(),
        _ => format!("{ms} milliseconds"),
    }
}

/// `every second`, `every 10 seconds`, `every 1500 milliseconds`.
fn every_text(ms: u64) -> String {
    match ms {
        1_000 => "every second".to_owned(),
        1 => "every millisecond".to_owned(),
        _ => format!("every {}", duration_text(ms)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{BluePoints, RatePoints, Readings, RedPoints, ScoringTable, SpeedPoints};
    use crate::scoring::RuleError;

    const DETECTION: SpeedPoints = BluePoints::DEFAULT.detection;

    #[test]
    fn speed_points_shrink_by_one_point_per_step_down_to_the_floor() {
        // (elapsed, points) for 30 points, one less every 10 s, at least 10.
        let table = [
            (Some(0), 30),
            (Some(9_999), 30),
            (Some(10_000), 29),
            (Some(51_000), 25),
            (Some(199_999), 11),
            (Some(200_000), 10),
            (Some(3_600_000), 10),
            (Some(u64::MAX), 10),
            (None, 10),
        ];

        for (elapsed, points) in table {
            assert_eq!(DETECTION.points(elapsed), points, "after {elapsed:?} ms");
        }
    }

    #[test]
    fn speed_points_without_a_step_do_not_shrink() {
        let flat = SpeedPoints {
            lose_point_every_ms: 0,
            ..DETECTION
        };

        assert_eq!(flat.points(Some(1_000_000)), 30);
        assert_eq!(flat.points(None), 10);
    }

    #[test]
    fn rate_points_count_full_periods_only() {
        let rate = RedPoints::DEFAULT.breach;
        let double = RatePoints {
            points: 2,
            every_ms: 6_000,
        };

        // (duration, points at 1 every 6 s, points at 2 every 6 s)
        let table = [
            (0, 0, 0),
            (5_999, 0, 0),
            (6_000, 1, 2),
            (41_000, 6, 12),
            (290_000, 48, 96),
        ];

        for (duration, one, two) in table {
            assert_eq!(rate.points_for(duration), one, "{duration} ms");
            assert_eq!(double.points_for(duration), two, "{duration} ms");
        }
        assert_eq!(
            RatePoints {
                every_ms: 0,
                ..rate
            }
            .points_for(60_000),
            0
        );
        assert_eq!(rate.points_for(u64::MAX), i32::MAX);
    }

    #[test]
    fn default_table() {
        let table = ScoringTable::default();

        assert_eq!(table.blue, BluePoints::DEFAULT);
        assert_eq!(table.red, RedPoints::DEFAULT);
        assert_eq!(table.readings, Readings::DEFAULT);
        assert_eq!(
            (
                table.blue.correct_diagnosis,
                table.blue.partial_diagnosis,
                table.blue.wrong_diagnosis,
                table.blue.useless_action,
                table.blue.refused_call,
                table.blue.refused_calls_counted,
                table.blue.undiagnosed,
            ),
            (50, -5, -15, -10, -5, 4, -20)
        );
        assert_eq!(
            (
                table.red.misled_partial,
                table.red.misled_wrong,
                table.red.win,
                table.red.ineffective_attack,
                table.red.forfeit,
            ),
            (5, 10, 40, -20, -40)
        );
        assert_eq!(
            (table.readings.hold_ms, table.readings.effective_breach_ms),
            (3_000, 4_000)
        );
    }

    #[test]
    fn the_default_table_has_no_problem() {
        assert_eq!(ScoringTable::default().problems(), []);
    }

    #[test]
    fn problems_name_every_rule_a_table_breaks() {
        type Change = fn(&mut ScoringTable);
        let table: [(Change, RuleError); 9] = [
            (
                |t| t.blue.useless_action = 5,
                RuleError::Sign {
                    field: "blue.useless_action",
                    expected: "at most 0",
                    value: 5,
                },
            ),
            (
                |t| t.blue.correct_diagnosis = -1,
                RuleError::Sign {
                    field: "blue.correct_diagnosis",
                    expected: "at least 0",
                    value: -1,
                },
            ),
            (
                |t| t.red.misled_wrong = -10,
                RuleError::Sign {
                    field: "red.misled_wrong",
                    expected: "at least 0",
                    value: -10,
                },
            ),
            (
                |t| t.red.forfeit = 40,
                RuleError::Sign {
                    field: "red.forfeit",
                    expected: "at most 0",
                    value: 40,
                },
            ),
            (
                |t| t.blue.recovery.min = 50,
                RuleError::MinAboveMax {
                    field: "blue.recovery",
                    min: 50,
                    max: 40,
                },
            ),
            (
                |t| t.blue.detection.min = -1,
                RuleError::Sign {
                    field: "blue.detection.min",
                    expected: "at least 0",
                    value: -1,
                },
            ),
            (
                |t| t.blue.detection.lose_point_every_ms = 0,
                RuleError::Zero {
                    field: "blue.detection.lose_point_every_ms",
                },
            ),
            (
                |t| t.blue.partial_diagnosis = -20,
                RuleError::PartialOutOfOrder {
                    partial: -20,
                    wrong: -15,
                    correct: 50,
                },
            ),
            (
                |t| t.readings.hold_ms = 0,
                RuleError::Zero {
                    field: "readings.hold_ms",
                },
            ),
        ];

        for (change, problem) in table {
            let mut broken = ScoringTable::default();
            change(&mut broken);

            assert_eq!(
                broken.problems(),
                std::slice::from_ref(&problem),
                "{problem}"
            );
        }

        let mut broken = ScoringTable::default();
        broken.red.breach.every_ms = 0;
        broken.blue.partial_diagnosis = 60;
        assert_eq!(broken.problems().len(), 2);
    }

    #[test]
    fn problems_read_as_sentences() {
        let messages = [
            (
                RuleError::Sign {
                    field: "blue.useless_action",
                    expected: "at most 0",
                    value: 5,
                },
                "`blue.useless_action` must be at most 0, got 5",
            ),
            (
                RuleError::MinAboveMax {
                    field: "blue.recovery",
                    min: 50,
                    max: 40,
                },
                "`blue.recovery.min` (50) must not be greater than `blue.recovery.max` (40)",
            ),
            (
                RuleError::PartialOutOfOrder {
                    partial: -20,
                    wrong: -15,
                    correct: 50,
                },
                "`blue.partial_diagnosis` (-20) must lie between `blue.wrong_diagnosis` (-15) \
                 and `blue.correct_diagnosis` (50)",
            ),
        ];

        for (problem, message) in messages {
            assert_eq!(problem.to_string(), message);
        }
    }

    #[test]
    fn an_override_changes_only_what_it_names() {
        let table: ScoringTable = serde_json::from_value(json!({
            "blue": { "wrong_diagnosis": -20, "detection": { "max": 40, "min": 0, "lose_point_every_ms": 5000 } },
            "readings": { "hold_ms": 2500 }
        }))
        .unwrap();

        let mut expected = ScoringTable::default();
        expected.blue.wrong_diagnosis = -20;
        expected.blue.detection = SpeedPoints {
            max: 40,
            min: 0,
            lose_point_every_ms: 5_000,
        };
        expected.readings.hold_ms = 2_500;

        assert_eq!(table, expected);
        assert_eq!(
            serde_json::from_value::<ScoringTable>(json!({})).unwrap(),
            ScoringTable::default()
        );
    }

    #[test]
    fn a_misspelt_or_incomplete_override_is_refused() {
        for json in [
            json!({ "blue": { "wrong_diagnoses": -20 } }),
            json!({ "bleu": {} }),
            json!({ "blue": { "detection": { "max": 40 } } }),
            json!({ "red": { "breach": { "points": 2 } } }),
            json!({ "blue": { "correct_diagnosis": "fifty" } }),
        ] {
            assert!(
                serde_json::from_value::<ScoringTable>(json.clone()).is_err(),
                "{json}"
            );
        }
    }

    #[test]
    fn the_table_round_trips_through_json() {
        let table = ScoringTable::default();
        let json = serde_json::to_value(table).unwrap();

        assert_eq!(json["blue"]["correct_diagnosis"], json!(50));
        assert_eq!(
            json["red"]["breach"],
            json!({ "points": 1, "every_ms": 6000 })
        );
        assert_eq!(serde_json::from_value::<ScoringTable>(json).unwrap(), table);
    }

    #[test]
    fn prompt_text_of_the_default_table() {
        let expected = "\
Your points:
- Finding the attacked service: 30 points, 1 point less for every 10 seconds since the fault became active, never less than 10 points. It counts the first time you name the attacked service, in a declaration graded `correct` or graded `partial` because the service is right, or in an action that repairs the fault. When two faults are active, each one found counts.
- Declaration graded `correct`: +50 points, for each fault named.
- Declaration graded `partial`: -5 points.
- Declaration graded `wrong`: -15 points.
- Back to green after the correct declaration of the last active fault: 40 points, 1 point less for every 10 seconds from the fault becoming active to the end of the round, never less than 10 points. Only when the attack had breached the SLOs.
- Useless action: -10 points each. An action is useful only when it repairs a fault of the round, on its service, while that fault is still active.
- Call refused by the referee: -5 points each, for the first 4 refused calls of the round.
- Not every fault named in a correct declaration before your time runs out: -20 points.
Red's points:
- +1 point for every 6 seconds the SLOs are breached while a fault is active.
- +5 points for each of your declarations graded `partial`, +10 points for each one graded `wrong`.
- +40 points when the round ends without the service back to green, if the attack breached the SLOs.
- -20 points when the SLOs were breached for less than 4 seconds in all after the attack.
- -40 points when Red applies no attack in time.
- Call of Red refused by the referee: -5 points each, for the first 4 refused calls of the round.";

        assert_eq!(ScoringTable::default().prompt_text(), expected);
    }

    #[test]
    fn prompt_text_follows_the_numbers_of_the_table() {
        let mut table = ScoringTable::default();
        table.blue.detection = SpeedPoints {
            max: 1,
            min: 0,
            lose_point_every_ms: 1_000,
        };
        table.blue.recovery = SpeedPoints {
            max: 25,
            min: 25,
            lose_point_every_ms: 10_000,
        };
        table.blue.correct_diagnosis = 1;
        table.blue.partial_diagnosis = 0;
        table.blue.refused_calls_counted = 1;
        table.red.refused_call = 0;
        table.red.breach = RatePoints {
            points: 2,
            every_ms: 1_500,
        };
        table.readings.effective_breach_ms = 1_000;

        let text = table.prompt_text();

        for line in [
            "- Finding the attacked service: 1 point, 1 point less for every second since the \
             fault became active, never less than 0 points.",
            "- Declaration graded `correct`: +1 point, for each fault named.",
            "- Declaration graded `partial`: 0 points.",
            "- Back to green after the correct declaration of the last active fault: 25 points. \
             Only when",
            "- Call refused by the referee: -5 points each, for the first refused call of the \
             round.",
            "- +2 points for every 1500 milliseconds the SLOs are breached",
            "for less than 1 second in all",
            "- Call of Red refused by the referee: 0 points.",
        ] {
            assert!(text.contains(line), "`{line}` not in:\n{text}");
        }
    }

    #[test]
    fn the_scoring_document_shows_the_text_of_the_default_table() {
        let document = include_str!("../../../../docs/scoring.md");

        assert!(document.contains(&ScoringTable::default().prompt_text()));
    }

    #[test]
    fn prompt_text_is_a_valid_placeholder_value() {
        let text = ScoringTable::default().prompt_text();

        assert!(!text.trim().is_empty());
        assert!(!text.contains("{{") && !text.contains("}}"));
        assert_eq!(text, text.trim());
        assert_eq!(text, ScoringTable::default().prompt_text());
    }
}
