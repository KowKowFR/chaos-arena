//! The OpenAPI description of the read API, generated with `utoipa`.
//!
//! [`ReadApi`] lists the endpoints of the contract (`docs/read-api.md`);
//! each handler describes itself with `#[utoipa::path]`, and the schemas are
//! derived from the types of `common::read_api` (feature `openapi`), so the
//! description follows the code. It is published twice, as the same text:
//!
//! - served by the referee at `GET /api/openapi.json`;
//! - written to `docs/read-api.openapi.json` by the tests of this module, a
//!   file CI checks is up to date, like the TypeScript bindings.
//!
//! The doc comments of the types are their descriptions. Their rustdoc links
//! mean nothing outside the Rust documentation, so [`document`] writes them
//! as plain text.
//!
//! The live stream (`GET /api/live`) is not in the description: its
//! Server-Sent Events are described by `web/src/live/contract.ts` and
//! `crates/referee/src/routes/api/live.rs`.

use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use utoipa::OpenApi;

use super::error::ReadApiError;
use crate::state::AppState;

/// The read API of the referee.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Chaos Arena referee: read API",
        description = "What the web UI and the tournament runner call on the referee, besides \
                       the live stream. `docs/read-api.md` is the contract: the meaning of every \
                       number, the secrecy rules and the points still open.\n\n\
                       JSON conventions: `snake_case` names, ids as UUID strings, timestamps as \
                       RFC 3339 strings in UTC, durations as integer milliseconds (`_ms`), money \
                       as integer millionths of a US dollar (`_micro_usd`). Optional fields are \
                       always written, as `null` when empty, and may be left out on input; \
                       unknown fields are ignored on input. Every error is an `ErrorBody` whose \
                       code is open: a client falls back on the HTTP status for a code it does \
                       not know.\n\n\
                       Secrecy: Red's attack is served only for finished rounds.",
        license(name = "MIT", identifier = "MIT"),
    ),
    paths(
        super::models::catalogue,
        super::tournaments::create,
        super::tournaments::stop,
        super::results::tournament_results,
        super::log::round_log,
        super::usage::report,
    ),
    tags(
        (name = "models", description = "The models a tournament can be played with."),
        (
            name = "tournaments",
            description = "Creating a tournament, stopping it and reading its results.",
        ),
        (name = "rounds", description = "One round, step by step."),
        (name = "usage", description = "The tokens and the credits the agents spent."),
    )
)]
pub(crate) struct ReadApi;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/openapi.json", get(serve))
}

/// `GET /api/openapi.json`: the description, as the exported file holds it.
async fn serve() -> Result<impl IntoResponse, ReadApiError> {
    let document = document().map_err(|error| ReadApiError::internal(Box::new(error)))?;
    Ok(([(CONTENT_TYPE, "application/json")], document))
}

/// The description as pretty JSON, ending with a new line, its rustdoc links
/// written as plain text.
///
/// # Errors
///
/// Never in practice: the description is plain data.
pub(crate) fn document() -> Result<String, serde_json::Error> {
    let json = ReadApi::openapi().to_pretty_json()?;
    let mut document = plain_doc_links(&json);
    document.push('\n');
    Ok(document)
}

/// `json` with its rustdoc links written as plain text:
/// ``[`Round`](crate::Round)`` and ``[`Round`]`` become `` `Round` ``, and
/// `[its secret](RoundSummary#secrecy)` becomes `its secret`.
///
/// A link is a `[`, a text without a quote or a line break, a `]`, then
/// either a rustdoc path in parentheses, or nothing when the text is one
/// code span. Nothing else in a JSON text looks like that: an array opens
/// with a line break, a quote or a `]` in pretty JSON, and a link to a URL
/// is kept.
fn plain_doc_links(json: &str) -> String {
    let mut plain = String::with_capacity(json.len());
    let mut rest = json;
    while let Some(open) = rest.find('[') {
        plain.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match doc_link(after) {
            Some((text, length)) => {
                plain.push_str(text);
                rest = &after[length..];
            }
            None => {
                plain.push('[');
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    plain
}

/// When `after`, what follows a `[`, starts a rustdoc link: its text, and
/// its length up to the end of the link.
fn doc_link(after: &str) -> Option<(&str, usize)> {
    let close = after.find(']')?;
    let text = &after[..close];
    if text.is_empty() || text.contains(['"', '\n', '[']) {
        return None;
    }

    let tail = &after[close + 1..];
    if let Some(target) = tail.strip_prefix('(') {
        let end = target.find(')')?;
        let path = &target[..end];
        let is_rust_path = !path.is_empty()
            && path
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '#' | '@'));
        return is_rust_path.then_some((text, close + 2 + end + 1));
    }

    let code = text.len() >= 2
        && text.starts_with('`')
        && text.ends_with('`')
        && !text[1..text.len() - 1].contains('`');
    code.then_some((text, close + 1))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use axum::body::{to_bytes, Body};
    use axum::http::{Method, Request, StatusCode};
    use common::read_api::{
        AiPlayer, BluePlayer, ErrorBody, ErrorCode, RedPlayer, Tournament, TournamentConfig,
        TournamentResults, UsagePeriod,
    };
    use serde_json::{json, Value};
    use tower::ServiceExt;

    use super::{document, plain_doc_links};
    use crate::models;
    use crate::read_api::log::tests as log_tests;
    use crate::read_api::results::matchup;
    use crate::read_api::usage::tests as usage_tests;
    use crate::test_support::state;

    /// Where the description is exported, from the root of the repository.
    const EXPORT_PATH: &str = "docs/read-api.openapi.json";

    /// Rewrites `docs/read-api.openapi.json`. CI fails when the committed
    /// file differs from what this writes.
    #[test]
    fn the_exported_description_is_up_to_date() {
        let document = document().unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(EXPORT_PATH);

        if fs::read_to_string(&path).ok().as_deref() != Some(document.as_str()) {
            fs::write(&path, &document).unwrap();
        }

        let parsed: Value = serde_json::from_str(&document).unwrap();
        assert_eq!(parsed["openapi"], "3.1.0");
    }

    #[tokio::test]
    async fn the_referee_serves_the_exported_text() {
        let request = Request::builder()
            .method(Method::GET)
            .uri("/api/openapi.json")
            .body(Body::empty())
            .unwrap();
        let response = crate::app(state()).oneshot(request).await.unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-type"], "application/json");
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(std::str::from_utf8(&body).unwrap(), document().unwrap());
    }

    #[test]
    fn rustdoc_links_become_plain_text() {
        let cases = [
            (
                r#""the `id` of a\n[`ModelInfo`](super::ModelInfo) of the catalogue""#,
                r#""the `id` of a\n`ModelInfo` of the catalogue""#,
            ),
            (
                r#""See [`ModelCatalogue::estimate`].""#,
                r#""See `ModelCatalogue::estimate`.""#,
            ),
            (
                r#""keeps [its own secret](RoundSummary#secrecy) and [`Round`](crate::Round)""#,
                r#""keeps its own secret and `Round`""#,
            ),
            (
                r#""([`Tournament::new`]); [`LlmUsage`])""#,
                r#""(`Tournament::new`); `LlmUsage`)""#,
            ),
            ("[`ok`] at the very end [", "`ok` at the very end ["),
        ];

        for (json, plain) in cases {
            assert_eq!(plain_doc_links(json), plain);
        }
    }

    #[test]
    fn json_arrays_and_links_to_urls_are_kept() {
        let kept = [
            "[\n  \"kind\"\n]",
            "[]",
            r#""[\"api_credits\", \"claude_code_session\"]""#,
            r#""see [the spec](https://spec.openapis.org/oas/v3.1.0)""#,
            r#""[not code] and [`a` b `c`] and [unclosed""#,
        ];

        for json in kept {
            assert_eq!(plain_doc_links(json), json);
        }
    }

    #[test]
    fn the_description_has_no_rustdoc_link_left() {
        let document = document().unwrap();

        for leftover in ["](crate::", "](super::", "](Self::", "[`"] {
            assert!(!document.contains(leftover), "{leftover}");
        }
    }

    #[test]
    fn every_endpoint_is_described_with_its_errors() {
        let document: Value = serde_json::from_str(&document().unwrap()).unwrap();
        let operations = [
            ("/api/models", "get", &["200", "500"][..]),
            (
                "/api/tournaments",
                "post",
                &["201", "400", "409", "422", "500"],
            ),
            (
                "/api/tournaments/{id}/stop",
                "post",
                &["200", "400", "404", "409", "500"],
            ),
            (
                "/api/tournaments/{id}/results",
                "get",
                &["200", "400", "404", "500"],
            ),
            ("/api/rounds/{id}/log", "get", &["200", "400", "404", "500"]),
            ("/api/usage", "get", &["200", "400", "404", "500"]),
        ];

        let paths = document["paths"].as_object().unwrap();
        assert_eq!(paths.len(), operations.len(), "{:?}", paths.keys());
        for (path, method, statuses) in operations {
            let operation = &document["paths"][path][method];
            let described: Vec<&String> =
                operation["responses"].as_object().unwrap().keys().collect();
            assert_eq!(described, statuses, "{method} {path}");
            assert!(operation["operationId"].is_string(), "{method} {path}");
            assert!(operation["tags"].is_array(), "{method} {path}");
        }
    }

    /// The values the referee writes, checked against the schemas of the
    /// description: a schema that does not describe the real JSON fails.
    #[test]
    fn the_schemas_describe_the_json_the_referee_writes() {
        let document: Value = serde_json::from_str(&document().unwrap()).unwrap();
        let validator = Validator::new(&document);
        let created_at = "2026-12-07T14:40:00Z".parse().unwrap();
        let tournament = Tournament::new(
            common::TournamentId(sqlx::types::Uuid::from_u128(1)),
            TournamentConfig::new(
                RedPlayer::Ai(AiPlayer::new("claude-sonnet-5-5")),
                BluePlayer::Ai(AiPlayer::new("claude-opus-5-5")),
            ),
            created_at,
            None,
            None,
        );
        let stopped = Tournament::new(
            tournament.id,
            TournamentConfig::new(RedPlayer::Random { seed: Some(42) }, BluePlayer::Runbook),
            created_at,
            Some(created_at),
            Some("the target did not come back to green".to_owned()),
        );
        let mut month = usage_tests::tournament_inputs();
        month.period = UsagePeriod::Month;
        month.tournament = None;
        month.tournament_rounds.clear();
        let inputs = usage_tests::tournament_inputs();
        let results = TournamentResults {
            tournament_id: tournament.id,
            matchups: vec![
                matchup(stopped.clone(), &[]),
                matchup(
                    inputs.tournament.clone().unwrap(),
                    &inputs.tournament_rounds,
                ),
            ],
        };
        let [finished_log, running_log] = log_tests::logs();

        let values = [
            (
                "ModelCatalogue",
                serde_json::to_value(models::catalogue(&[])),
            ),
            ("Tournament", serde_json::to_value(&tournament)),
            ("Tournament", serde_json::to_value(&stopped)),
            (
                "TournamentConfig",
                serde_json::to_value(TournamentConfig::default()),
            ),
            (
                "UsageReport",
                serde_json::to_value(usage_tests::tournament_inputs().report()),
            ),
            ("UsageReport", serde_json::to_value(month.report())),
            (
                "UsageReport",
                serde_json::to_value(usage_tests::credited_inputs().report()),
            ),
            ("TournamentResults", serde_json::to_value(&results)),
            ("RoundLog", serde_json::to_value(&finished_log)),
            ("RoundLog", serde_json::to_value(&running_log)),
            (
                "ErrorBody",
                serde_json::to_value(ErrorBody::new(ErrorCode::InvalidConfig, "rounds")),
            ),
            (
                "ErrorBody",
                serde_json::to_value(ErrorBody::new(ErrorCode::from("tournament_paused"), "")),
            ),
        ];

        for (schema, value) in values {
            let value = value.unwrap();
            if let Err(error) = validator.validate_named(schema, &value) {
                panic!("{schema}: {error}\n{value:#}");
            }
        }
    }

    #[test]
    fn the_schema_check_rejects_what_the_schemas_do_not_describe() {
        let document: Value = serde_json::from_str(&document().unwrap()).unwrap();
        let validator = Validator::new(&document);
        let catalogue = serde_json::to_value(models::catalogue(&[])).unwrap();
        let mut wrong_speed = catalogue.clone();
        wrong_speed["models"][0]["speed"] = json!("warp");
        let mut missing = catalogue.clone();
        missing.as_object_mut().unwrap().remove("models");
        let mut unknown = catalogue.clone();
        unknown["models"][0]["colour"] = json!("blue");
        let mut not_null = catalogue;
        not_null["default_config"]["blue_budget"] = json!(null);

        for value in [wrong_speed, missing, unknown, not_null] {
            assert!(
                validator.validate_named("ModelCatalogue", &value).is_err(),
                "{value:#}"
            );
        }
        let runbook_with_a_red_kind = json!({ "kind": "random", "seed": 1 });
        assert!(validator
            .validate_named("BluePlayer", &runbook_with_a_red_kind)
            .is_err());

        // Inside a step, which flattens its detail.
        let [finished_log, _] = log_tests::logs();
        let log = serde_json::to_value(&finished_log).unwrap();
        assert!(validator.validate_named("RoundLog", &log).is_ok());
        let mut unknown_in_step = log.clone();
        unknown_in_step["steps"][0]["colour"] = json!("red");
        let mut unknown_type = log.clone();
        unknown_type["steps"][0]["type"] = json!("paused");
        let mut missing_detail = log;
        missing_detail["steps"][1]
            .as_object_mut()
            .unwrap()
            .remove("useless");
        for value in [unknown_in_step, unknown_type, missing_detail] {
            assert!(validator.validate_named("RoundLog", &value).is_err());
        }
    }

    /// The part of JSON Schema the description uses, enough to check a
    /// value against it. Stricter than JSON Schema on one point: an object
    /// may only hold the properties its schema declares, so that a field the
    /// description forgot is found. A keyword it does not know fails the
    /// check rather than being skipped.
    struct Validator<'a> {
        schemas: &'a serde_json::Map<String, Value>,
    }

    /// Keywords that say nothing about which values are valid.
    const ANNOTATIONS: [&str; 5] = ["description", "format", "examples", "default", "title"];

    impl<'a> Validator<'a> {
        fn new(document: &'a Value) -> Self {
            Self {
                schemas: document["components"]["schemas"].as_object().unwrap(),
            }
        }

        fn validate_named(&self, name: &str, value: &Value) -> Result<(), String> {
            let schema = self.schemas.get(name).ok_or(format!("no schema {name}"))?;
            self.validate(schema, value, true, "$")
        }

        fn resolve(&self, reference: &str) -> Result<&'a Value, String> {
            reference
                .strip_prefix("#/components/schemas/")
                .and_then(|name| self.schemas.get(name))
                .ok_or(format!("unknown reference {reference}"))
        }

        /// The properties an object schema declares for `value`, through
        /// references, `allOf`, and the branch of a `oneOf` that `value`
        /// matches.
        fn declared(&self, schema: &'a Value, value: &Value) -> Result<Vec<&'a str>, String> {
            if let Some(reference) = schema["$ref"].as_str() {
                return self.declared(self.resolve(reference)?, value);
            }
            let mut names: Vec<&str> = schema["properties"]
                .as_object()
                .map(|properties| properties.keys().map(String::as_str).collect())
                .unwrap_or_default();
            for part in schema["allOf"].as_array().into_iter().flatten() {
                names.extend(self.declared(part, value)?);
            }
            for branch in schema["oneOf"].as_array().into_iter().flatten() {
                if self.validate(branch, value, false, "$").is_ok() {
                    names.extend(self.declared(branch, value)?);
                }
            }
            Ok(names)
        }

        fn validate(
            &self,
            schema: &'a Value,
            value: &Value,
            strict: bool,
            at: &str,
        ) -> Result<(), String> {
            let keywords = schema.as_object().ok_or(format!("{at}: not a schema"))?;
            if let Some(reference) = keywords.get("$ref").and_then(Value::as_str) {
                return self.validate(self.resolve(reference)?, value, strict, at);
            }

            for (keyword, rule) in keywords {
                match keyword.as_str() {
                    "type" => {
                        let types: Vec<&str> = match rule {
                            Value::Array(types) => types.iter().filter_map(Value::as_str).collect(),
                            other => other.as_str().into_iter().collect(),
                        };
                        let fits = |name: &str| match name {
                            "null" => value.is_null(),
                            "boolean" => value.is_boolean(),
                            "integer" => value.is_i64() || value.is_u64(),
                            "number" => value.is_number(),
                            "string" => value.is_string(),
                            "array" => value.is_array(),
                            "object" => value.is_object(),
                            _ => false,
                        };
                        if !types.iter().any(|name| fits(name)) {
                            return Err(format!("{at}: {value} is not of type {rule}"));
                        }
                    }
                    "enum" => {
                        if !rule.as_array().is_some_and(|values| values.contains(value)) {
                            return Err(format!("{at}: {value} is not one of {rule}"));
                        }
                    }
                    "minimum" => {
                        if let (Some(number), Some(minimum)) = (value.as_f64(), rule.as_f64()) {
                            if number < minimum {
                                return Err(format!("{at}: {value} is below {rule}"));
                            }
                        }
                    }
                    "required" => {
                        for name in rule.as_array().into_iter().flatten() {
                            let name = name.as_str().unwrap_or_default();
                            if value.is_object() && value.get(name).is_none() {
                                return Err(format!("{at}: `{name}` is missing"));
                            }
                        }
                    }
                    "properties" => {
                        let Some(object) = value.as_object() else {
                            continue;
                        };
                        for (name, property) in rule.as_object().into_iter().flatten() {
                            if let Some(field) = object.get(name) {
                                self.validate(property, field, true, &format!("{at}.{name}"))?;
                            }
                        }
                    }
                    "additionalProperties" | "propertyNames" => {
                        let Some(object) = value.as_object() else {
                            continue;
                        };
                        for (name, field) in object {
                            let (checked, inner) = if keyword == "propertyNames" {
                                (Value::String(name.clone()), format!("{at} key {name}"))
                            } else {
                                (field.clone(), format!("{at}.{name}"))
                            };
                            self.validate(rule, &checked, true, &inner)?;
                        }
                    }
                    "items" => {
                        for (index, item) in value.as_array().into_iter().flatten().enumerate() {
                            self.validate(rule, item, true, &format!("{at}[{index}]"))?;
                        }
                    }
                    "uniqueItems" => {
                        if let Some(items) = value.as_array() {
                            let unique: std::collections::BTreeSet<String> =
                                items.iter().map(Value::to_string).collect();
                            if unique.len() != items.len() {
                                return Err(format!("{at}: items are not unique"));
                            }
                        }
                    }
                    "allOf" => {
                        for part in rule.as_array().into_iter().flatten() {
                            self.validate(part, value, false, at)?;
                        }
                    }
                    "oneOf" => {
                        let branches = rule.as_array().into_iter().flatten();
                        let errors: Vec<String> = branches
                            .filter_map(|branch| self.validate(branch, value, strict, at).err())
                            .collect();
                        let count = rule.as_array().map_or(0, Vec::len);
                        if count - errors.len() != 1 {
                            return Err(format!(
                                "{at}: {value} matches {} of the branches of oneOf: {errors:?}",
                                count - errors.len()
                            ));
                        }
                    }
                    other if ANNOTATIONS.contains(&other) => {}
                    other => return Err(format!("{at}: the check does not know `{other}`")),
                }
            }

            let open = keywords.contains_key("additionalProperties");
            if strict && !open {
                if let (Some(object), true) = (
                    value.as_object(),
                    keywords.contains_key("properties") || keywords.contains_key("allOf"),
                ) {
                    let declared = self.declared(schema, value)?;
                    if let Some(extra) = object
                        .keys()
                        .find(|name| !declared.contains(&name.as_str()))
                    {
                        return Err(format!("{at}: `{extra}` is not described"));
                    }
                }
            }
            Ok(())
        }
    }
}
