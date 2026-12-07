//! Idempotency keys.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Identifies one logical request of an agent, however many times it is sent.
///
/// The agent draws a fresh UUID for each thing it wants done once (one tool
/// call, one diagnosis, one attack, the usage of one model call) and sends it
/// in the [`IDEMPOTENCY_KEY_HEADER`](super::IDEMPOTENCY_KEY_HEADER) of every
/// HTTP attempt of that request.
///
/// The referee keeps, for each side, the answer it gave to each key:
///
/// - a key it has not seen: the request is processed and the answer stored;
/// - a key it has seen with the same request: the stored answer is returned
///   and nothing is done again, so no tool runs twice and no budget is spent
///   twice;
/// - a key it has seen with a different request: `422 idempotency_key_reused`.
///
/// That is what makes it safe to retry a request whose answer was lost.
///
/// In JSON, in the header and with `Display` it is the lower-case hyphenated
/// UUID, e.g. `"0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d03"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdempotencyKey(pub Uuid);

impl fmt::Display for IdempotencyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for IdempotencyKey {
    type Err = uuid::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(value).map(Self)
    }
}

impl From<Uuid> for IdempotencyKey {
    fn from(uuid: Uuid) -> Self {
        Self(uuid)
    }
}

impl From<IdempotencyKey> for Uuid {
    fn from(key: IdempotencyKey) -> Self {
        key.0
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uuid::Uuid;

    use super::IdempotencyKey;
    use crate::testing::assert_json;

    const TEXT: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d03";

    fn uuid() -> Uuid {
        Uuid::from_u128(0x0193_a0c2_7d1e_7b3a_9c4f_5e6a_7b8c_9d03)
    }

    #[test]
    fn key_is_a_hyphenated_lower_case_string() {
        let key = IdempotencyKey(uuid());

        assert_json(&key, json!(TEXT));
        assert_eq!(key.to_string(), TEXT);
        assert_eq!(TEXT.parse::<IdempotencyKey>().unwrap(), key);
        assert_eq!(TEXT.to_uppercase().parse::<IdempotencyKey>().unwrap(), key);
    }

    #[test]
    fn key_must_be_a_uuid() {
        assert!("tool-call-1".parse::<IdempotencyKey>().is_err());
        assert!(serde_json::from_value::<IdempotencyKey>(json!(7)).is_err());
    }

    #[test]
    fn key_converts_from_and_to_uuid() {
        let key = IdempotencyKey::from(uuid());

        assert_eq!(key, IdempotencyKey(uuid()));
        assert_eq!(Uuid::from(key), uuid());
    }
}
