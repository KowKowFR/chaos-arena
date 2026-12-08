//! Identifiers of the entities the referee persists.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Defines an identifier as a newtype over [`Uuid`], so that ids of different
/// entities cannot be mixed up.
macro_rules! uuid_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        ///
        /// A UUID assigned by the referee. In JSON, in URLs and with `Display`
        /// it is the lower-case hyphenated string, e.g.
        /// `"0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01"`.
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[cfg_attr(test, derive(ts_rs::TS))]
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
        #[cfg_attr(feature = "openapi", schema(value_type = String, format = "uuid"))]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(value).map(Self)
            }
        }

        impl From<Uuid> for $name {
            fn from(uuid: Uuid) -> Self {
                Self(uuid)
            }
        }

        impl From<$name> for Uuid {
            fn from(id: $name) -> Self {
                id.0
            }
        }
    };
}

uuid_id! {
    /// Identifies a tournament: a series of rounds played by one Red and one
    /// Blue configuration.
    TournamentId
}

uuid_id! {
    /// Identifies a [`Round`](crate::Round). It is the `{id}` of the
    /// `/agents/rounds/{id}/...` and `/api/rounds/{id}/...` routes.
    RoundId
}

uuid_id! {
    /// Identifies a [`ToolCall`](crate::ToolCall) and links it to its
    /// [`ToolResult`](crate::ToolResult).
    ToolCallId
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uuid::Uuid;

    use super::{RoundId, ToolCallId, TournamentId};
    use crate::testing::assert_json;

    const TEXT: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";

    fn uuid() -> Uuid {
        Uuid::from_u128(0x0193_a0c2_7d1e_7b3a_9c4f_5e6a_7b8c_9d01)
    }

    #[test]
    fn ids_are_hyphenated_lower_case_strings_in_json() {
        assert_json(&TournamentId(uuid()), json!(TEXT));
        assert_json(&RoundId(uuid()), json!(TEXT));
        assert_json(&ToolCallId(uuid()), json!(TEXT));
    }

    #[test]
    fn ids_are_not_json_objects_or_numbers() {
        assert!(serde_json::from_value::<RoundId>(json!({ "id": TEXT })).is_err());
        assert!(serde_json::from_value::<RoundId>(json!(7)).is_err());
        assert!(serde_json::from_value::<RoundId>(json!("round-7")).is_err());
    }

    #[test]
    fn display_and_from_str_use_the_json_representation() {
        let id = RoundId(uuid());

        assert_eq!(id.to_string(), TEXT);
        assert_eq!(TEXT.parse::<RoundId>().unwrap(), id);
        assert_eq!(TEXT.to_uppercase().parse::<RoundId>().unwrap(), id);
        assert!("not-a-uuid".parse::<RoundId>().is_err());
    }

    #[test]
    fn ids_convert_from_and_to_uuid() {
        let id = ToolCallId::from(uuid());

        assert_eq!(id, ToolCallId(uuid()));
        assert_eq!(Uuid::from(id), uuid());
    }
}
