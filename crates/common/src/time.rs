//! Time representation.

/// A point in time, always in UTC.
///
/// In JSON it is an RFC 3339 string with the `Z` suffix, e.g.
/// `"2026-12-07T14:45:08Z"`. Sub-second digits appear only when they are not
/// zero (`"2026-12-07T14:45:08.250Z"`). Strings carrying another offset are
/// accepted on input and converted to UTC.
///
/// In the TypeScript bindings it is a `string`. `ts-rs` cannot learn that from
/// an alias of a foreign type, so every field of this type says it:
/// `#[cfg_attr(test, ts(as = "String"))]`, or `"Option<String>"` for an
/// optional field. The OpenAPI schemas (feature `openapi`) need the same
/// hint on the fields of the read API types:
/// `#[cfg_attr(feature = "openapi", schema(value_type = String, format = DateTime))]`,
/// or `Option<String>`.
pub type Timestamp = chrono::DateTime<chrono::Utc>;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Timestamp;
    use crate::testing::{assert_json, timestamp};

    #[test]
    fn timestamps_are_rfc_3339_utc_strings() {
        assert_json(
            &timestamp("2026-12-07T14:45:08Z"),
            json!("2026-12-07T14:45:08Z"),
        );
    }

    #[test]
    fn sub_second_digits_are_kept_when_present() {
        assert_json(
            &timestamp("2026-12-07T14:45:08.250Z"),
            json!("2026-12-07T14:45:08.250Z"),
        );
    }

    #[test]
    fn other_offsets_are_converted_to_utc() {
        let decoded: Timestamp =
            serde_json::from_value(json!("2026-12-07T15:45:08+01:00")).unwrap();

        assert_eq!(decoded, timestamp("2026-12-07T14:45:08Z"));
    }

    #[test]
    fn timestamps_are_not_numbers() {
        assert!(serde_json::from_value::<Timestamp>(json!(1_796_654_708)).is_err());
    }
}
