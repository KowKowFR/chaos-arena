//! Plumbing shared by the enums that travel as plain strings.

use thiserror::Error;

/// Error returned when a string is not one of the wire names of a vocabulary.
///
/// Produced by the `FromStr` implementations of the string enums of this crate
/// ([`Side`](crate::Side), [`Phase`](crate::Phase), [`FaultKind`](crate::FaultKind), ...).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown {kind}: `{value}`")]
pub struct UnknownName {
    /// The vocabulary that was being parsed, e.g. `"fault kind"`.
    pub kind: &'static str,
    /// The rejected input.
    pub value: String,
}

/// Gives a unit-only enum its wire vocabulary: `ALL`, `as_str`, `Display` and
/// `FromStr`.
///
/// The names listed here must be the ones serde produces for the enum (its
/// `rename_all` attribute); the unit tests of each enum check that both agree.
macro_rules! wire_names {
    ($ty:ident as $kind:literal { $($variant:ident => $name:literal),+ $(,)? }) => {
        impl $ty {
            /// Every variant, in declaration order.
            pub const ALL: [Self; [$($name),+].len()] = [$(Self::$variant),+];

            /// The name of this variant on the wire: in JSON, in URLs and in
            /// the database.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }
        }

        impl ::std::fmt::Display for $ty {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl ::std::str::FromStr for $ty {
            type Err = $crate::UnknownName;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($name => Ok(Self::$variant),)+
                    _ => Err($crate::UnknownName {
                        kind: $kind,
                        value: value.to_owned(),
                    }),
                }
            }
        }
    };
}

pub(crate) use wire_names;

#[cfg(test)]
mod tests {
    use super::UnknownName;
    use crate::Side;

    #[test]
    fn unknown_name_reports_the_vocabulary_and_the_input() {
        let error = "green".parse::<Side>().unwrap_err();

        assert_eq!(
            error,
            UnknownName {
                kind: "side",
                value: "green".to_owned(),
            }
        );
        assert_eq!(error.to_string(), "unknown side: `green`");
    }

    #[test]
    fn wire_names_are_case_sensitive() {
        assert!("Red".parse::<Side>().is_err());
        assert!("".parse::<Side>().is_err());
    }
}
