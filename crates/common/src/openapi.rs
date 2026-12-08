//! What the OpenAPI schemas of the read API types need beyond their derives
//! (feature `openapi`).
//!
//! The types derive `utoipa::ToSchema` next to their serde derives, so a
//! schema follows its type: the same fields, the same names, the same tags,
//! and the doc comments as descriptions. The referee assembles the
//! description of its endpoints from them (`crates/referee/src/read_api/openapi.rs`).
//!
//! Two kinds of type are described by hand, in this module:
//!
//! - the **open vocabularies** ([`ErrorCode`](crate::read_api::ErrorCode),
//!   [`ToolName`](crate::ToolName)): a known name, or any other string kept
//!   as it is. They are strings, not enums, in the schema, so that a client
//!   generated from it accepts a name it does not know, as the contract asks;
//! - nothing else: a field of a foreign type says what it is with
//!   `#[cfg_attr(feature = "openapi", schema(value_type = ...))]` where it is
//!   declared ([`Timestamp`](crate::Timestamp), the arguments of a tool call,
//!   the identifiers).

use utoipa::openapi::schema::{ObjectBuilder, Schema, Type};
use utoipa::openapi::RefOr;

/// The schema of an open vocabulary: a string, described by `description`,
/// with the names this version of the contract knows as its examples.
pub(crate) fn open_vocabulary<'a>(
    description: &str,
    known: impl IntoIterator<Item = &'a str>,
) -> RefOr<Schema> {
    ObjectBuilder::new()
        .schema_type(Type::String)
        .description(Some(description))
        .examples(known)
        .into()
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use utoipa::PartialSchema;

    use crate::read_api::ErrorCode;
    use crate::ToolName;

    fn schema<T: PartialSchema>() -> serde_json::Value {
        serde_json::to_value(T::schema()).unwrap()
    }

    #[test]
    fn open_vocabularies_are_strings_with_their_known_names_as_examples() {
        let error_code = schema::<ErrorCode>();
        let tool_name = schema::<ToolName>();

        assert_eq!(error_code["type"], json!("string"));
        assert_eq!(error_code.get("enum"), None);
        assert_eq!(
            error_code["examples"],
            json!(ErrorCode::KNOWN.map(|code| code.as_str().to_owned()))
        );
        assert!(error_code["description"]
            .as_str()
            .unwrap()
            .contains("falls back on the HTTP status"));

        assert_eq!(tool_name["type"], json!("string"));
        assert_eq!(tool_name.get("enum"), None);
        assert_eq!(
            tool_name["examples"],
            json!(ToolName::KNOWN.map(|tool| tool.as_str().to_owned()))
        );
    }
}
