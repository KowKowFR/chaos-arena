//! The side keys of the agents.
//!
//! The agent API knows the side of a caller from the key it presents
//! (`Authorization: Bearer <key>`) and from nothing else: one key for Red,
//! one for Blue, given to the referee in `RED_AGENT_KEY` and
//! `BLUE_AGENT_KEY` (the secret `agent-keys` of `arena-deploy`, 48
//! hexadecimal characters each). A key is compared in constant time and is
//! never printed: not in a log, not in an error, not by `Debug`.

use std::fmt;

use common::Side;
use thiserror::Error;

/// The shortest key accepted, in characters: the bootstrap generates 48.
pub const MIN_KEY_CHARS: usize = 32;

/// A side key. `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
struct Key(String);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// The keys of the two sides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentKeys {
    red: Key,
    blue: Key,
}

/// Why a pair of keys is refused. The messages never contain a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum KeyError {
    /// The key of a side is shorter than [`MIN_KEY_CHARS`].
    #[error("the key of {0} must hold at least {MIN_KEY_CHARS} characters")]
    TooShort(Side),
    /// The key of a side holds a character that cannot be sent in a header:
    /// only printable ASCII without spaces is accepted.
    #[error("the key of {0} must hold printable ASCII characters only, without spaces")]
    NotPrintable(Side),
    /// Both sides have the same key: the side of a caller could not be told.
    #[error("the keys of red and blue must differ")]
    Same,
}

impl KeyError {
    /// The side whose key is wrong, or `None` when the pair is.
    #[must_use]
    pub const fn side(self) -> Option<Side> {
        match self {
            Self::TooShort(side) | Self::NotPrintable(side) => Some(side),
            Self::Same => None,
        }
    }
}

impl AgentKeys {
    /// The keys of Red and Blue.
    ///
    /// # Errors
    ///
    /// When a key is too short or holds a character that cannot be sent in
    /// a header, or when both are the same.
    pub fn new(red: impl Into<String>, blue: impl Into<String>) -> Result<Self, KeyError> {
        let red = red.into();
        let blue = blue.into();
        for (side, key) in [(Side::Red, &red), (Side::Blue, &blue)] {
            if key.chars().count() < MIN_KEY_CHARS {
                return Err(KeyError::TooShort(side));
            }
            if !key.bytes().all(|byte| byte.is_ascii_graphic()) {
                return Err(KeyError::NotPrintable(side));
            }
        }
        if red == blue {
            return Err(KeyError::Same);
        }
        Ok(Self {
            red: Key(red),
            blue: Key(blue),
        })
    }

    /// The side `presented` is the key of, or `None` for a key of neither.
    /// Both keys are compared, each in constant time.
    #[must_use]
    pub fn side_of(&self, presented: &str) -> Option<Side> {
        let red = same(presented.as_bytes(), self.red.0.as_bytes());
        let blue = same(presented.as_bytes(), self.blue.0.as_bytes());
        match (red, blue) {
            (true, _) => Some(Side::Red),
            (false, true) => Some(Side::Blue),
            (false, false) => None,
        }
    }
}

/// Whether two byte strings are equal, in a time that depends on their
/// lengths only.
fn same(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let difference = left
        .iter()
        .zip(right)
        .fold(0_u8, |difference, (left, right)| {
            difference | (left ^ right)
        });
    std::hint::black_box(difference) == 0
}

#[cfg(test)]
mod tests {
    use common::Side;

    use super::{same, AgentKeys, KeyError};

    const RED: &str = "red0123456789abcdef0123456789abcdef0123456789ab";
    const BLUE: &str = "blue123456789abcdef0123456789abcdef0123456789a";

    #[test]
    fn each_key_names_its_side_and_any_other_none() {
        let keys = AgentKeys::new(RED, BLUE).unwrap();

        assert_eq!(keys.side_of(RED), Some(Side::Red));
        assert_eq!(keys.side_of(BLUE), Some(Side::Blue));
        assert_eq!(keys.side_of(""), None);
        assert_eq!(keys.side_of(&RED[..RED.len() - 1]), None);
        assert_eq!(keys.side_of(&format!("{RED}x")), None);
        assert_eq!(keys.side_of(&RED.to_uppercase()), None);
    }

    #[test]
    fn weak_or_unusable_keys_are_refused_without_being_quoted() {
        let short = "0123456789abcdef";
        let spaced = "0123456789abcdef 0123456789abcdef0123456789ab";

        assert_eq!(
            AgentKeys::new(short, BLUE),
            Err(KeyError::TooShort(Side::Red))
        );
        assert_eq!(
            AgentKeys::new(RED, spaced),
            Err(KeyError::NotPrintable(Side::Blue))
        );
        assert_eq!(AgentKeys::new(RED, RED), Err(KeyError::Same));
        let message = KeyError::TooShort(Side::Red).to_string();
        assert_eq!(message, "the key of red must hold at least 32 characters");
        assert_eq!(KeyError::Same.side(), None);
        assert_eq!(KeyError::NotPrintable(Side::Blue).side(), Some(Side::Blue));
    }

    #[test]
    fn keys_are_never_printed() {
        let keys = AgentKeys::new(RED, BLUE).unwrap();

        let printed = format!("{keys:?}");

        assert!(
            !printed.contains(RED) && !printed.contains(BLUE),
            "{printed}"
        );
    }

    #[test]
    fn the_comparison_needs_every_byte() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"abcd"));
        assert!(same(b"", b""));
    }
}
