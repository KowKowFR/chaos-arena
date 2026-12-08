//! The two sides of a match.

use serde::{Deserialize, Serialize};

use crate::wire::wire_names;

/// One of the two sides of a match.
///
/// In JSON: `"red"` or `"blue"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The attacker: picks one fault per round and asks the referee to inject it.
    Red,
    /// The defender: the on-call agent that must detect, diagnose and fix the fault.
    Blue,
}

wire_names!(Side as "side" {
    Red => "red",
    Blue => "blue",
});

impl Side {
    /// The side playing against this one.
    #[must_use]
    pub const fn opponent(self) -> Self {
        match self {
            Self::Red => Self::Blue,
            Self::Blue => Self::Red,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Side;
    use crate::testing::assert_wire_names;

    #[test]
    fn wire_names() {
        assert_wire_names(&Side::ALL, &["red", "blue"]);
    }

    #[test]
    fn opponent_is_the_other_side() {
        assert_eq!(Side::Red.opponent(), Side::Blue);
        assert_eq!(Side::Blue.opponent(), Side::Red);
    }
}
