//! Core domain types shared by every Chaos Arena crate.
//!
//! This crate is the vocabulary of the project. The referee, the agents, the
//! tournament runner and the web UI (through generated TypeScript types) all
//! speak with these types, so their JSON form is a contract: the unit tests of
//! each module pin it down.
//!
//! # Overview
//!
//! | Type | What it is |
//! | --- | --- |
//! | [`Side`] | Red (attack) or Blue (defence) |
//! | [`Service`] | A service of the target application |
//! | [`Round`], [`Phase`] | A round and its state in the referee's state machine |
//! | [`FaultKind`], [`Attack`] | The fault catalogue and Red's move, the hidden answer sheet |
//! | [`ToolName`], [`ToolCall`], [`ToolVerdict`], [`ToolResult`] | What an agent asks the referee to do, the verdict and the result |
//! | [`Diagnosis`], [`GradedDiagnosis`] | Blue's claim and the referee's grade |
//! | [`Score`], [`ScoreUpdate`] | Points of the two sides |
//! | [`LlmUsage`] | Tokens, duration and cost of one model call |
//! | [`SloSample`] | One reading of the SLO series |
//! | [`Event`], [`EventPayload`] | The envelope and the ten events of the live stream |
//!
//! The [`read_api`] module holds the contract of the endpoints the web UI
//! and the tournament runner call: their requests, their responses and their
//! errors.
//!
//! # JSON conventions
//!
//! - Field names and enum values are `snake_case`.
//! - Event names are dotted (`round.phase`) and sit in the `type` field of an
//!   [`Event`].
//! - Identifiers ([`RoundId`], [`TournamentId`], [`ToolCallId`]) are UUID
//!   strings.
//! - A [`Timestamp`] is an RFC 3339 string in UTC (`"2026-12-07T14:45:08Z"`).
//! - Durations are integers in milliseconds (`_ms`); money is an integer in
//!   millionths of a US dollar (`_micro_usd`).
//! - Optional fields are always written, as `null` when empty; they may be
//!   left out on input.
//! - Unknown fields are ignored on input, so fields can be added later
//!   without breaking older readers.
//!
//! # Agent API
//!
//! [`agent_api`] is the contract of the endpoints the referee serves to the
//! Red and Blue agents under `/agents`: requests, responses, paths, headers
//! and error codes, built on the types above. It is not exported to
//! TypeScript, because the web UI never calls it.
//!
//! # TypeScript bindings
//!
//! The web UI uses these types through bindings generated into
//! `web/src/types/generated/`. Running the tests of this crate
//! (`cargo test -p common`) rewrites that directory, and CI fails when the
//! committed files are out of date. The `typescript` module, compiled for
//! tests only, explains how the bindings are checked against the real JSON and
//! how to export a new type.
//!
//! # OpenAPI schemas
//!
//! With the feature `openapi`, the types of the [`read_api`] and the types
//! they carry derive `utoipa::ToSchema`, next to their serde derives, and
//! [`read_api::UsageQuery`] derives `utoipa::IntoParams`. The referee turns
//! on the feature and builds the OpenAPI description of its read API from
//! them; the other crates leave it off and do not depend on `utoipa`. A type
//! added to the read API gets the derive too:
//! `#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]`.
//!
//! # What is not here
//!
//! Only types and helpers that follow directly from them. The rules of the
//! game live with the referee: phase transitions and timeouts, fault bounds,
//! tool budgets and guardrails, diagnosis grading and scoring.

pub mod agent_api;
mod diagnosis;
mod event;
mod fault;
mod id;
#[cfg(feature = "openapi")]
mod openapi;
pub mod read_api;
mod round;
mod score;
mod service;
mod side;
mod slo;
mod time;
mod tool;
#[cfg(test)]
mod typescript;
mod usage;
mod wire;

pub use diagnosis::{
    Diagnosis, DiagnosisOutcome, GradedDiagnosis, ANOTHER_FAULT_ACTIVE, REPAIR_REQUIRED,
};
pub use event::{AgentText, Event, EventPayload, PhaseChange};
pub use fault::{Attack, Fault, FaultKind};
pub use id::{RoundId, ToolCallId, TournamentId};
pub use round::{Phase, Round};
pub use score::{Score, ScoreUpdate};
pub use service::Service;
pub use side::Side;
pub use slo::SloSample;
pub use time::Timestamp;
pub use tool::{RefusalReason, ToolCall, ToolKind, ToolName, ToolResult, ToolVerdict};
pub use usage::LlmUsage;
pub use wire::UnknownName;

/// Helpers shared by the unit tests of every module.
#[cfg(test)]
pub(crate) mod testing {
    use std::fmt::{Debug, Display};
    use std::str::FromStr;

    use serde::de::DeserializeOwned;
    use serde::Serialize;
    use serde_json::{json, Value};

    use crate::{RoundId, Timestamp, ToolCallId, TournamentId};

    pub(crate) const TOURNAMENT_ID: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d00";
    pub(crate) const ROUND_ID: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d01";
    pub(crate) const TOOL_CALL_ID: &str = "0193a0c2-7d1e-7b3a-9c4f-5e6a7b8c9d02";

    pub(crate) fn tournament_id() -> TournamentId {
        TOURNAMENT_ID.parse().unwrap()
    }

    pub(crate) fn round_id() -> RoundId {
        ROUND_ID.parse().unwrap()
    }

    pub(crate) fn tool_call_id() -> ToolCallId {
        TOOL_CALL_ID.parse().unwrap()
    }

    pub(crate) fn timestamp(rfc_3339: &str) -> Timestamp {
        rfc_3339.parse().unwrap()
    }

    /// Checks the wire format of `value` in both directions: it serializes to
    /// exactly `expected`, `expected` deserializes back to it, and it survives
    /// a round trip through a JSON string.
    pub(crate) fn assert_json<T>(value: &T, expected: Value)
    where
        T: Serialize + DeserializeOwned + PartialEq + Debug,
    {
        let serialized = serde_json::to_value(value).unwrap();
        assert_eq!(serialized, expected, "serialized form of {value:?}");

        let deserialized: T = serde_json::from_value(expected).unwrap();
        assert_eq!(&deserialized, value, "deserialized from the expected JSON");

        let text = serde_json::to_string(value).unwrap();
        let round_tripped: T = serde_json::from_str(&text).unwrap();
        assert_eq!(&round_tripped, value, "round trip through `{text}`");
    }

    /// Checks a string enum against its expected wire names, variant by
    /// variant: JSON, `as_str` (through `Display`) and `FromStr` must agree.
    pub(crate) fn assert_wire_names<T>(all: &[T], expected: &[&str])
    where
        T: Copy + Serialize + DeserializeOwned + PartialEq + Debug + Display + FromStr,
        T::Err: Debug,
    {
        assert_eq!(all.len(), expected.len(), "number of variants");

        for (value, name) in all.iter().zip(expected) {
            assert_json(value, json!(name));
            assert_eq!(value.to_string(), *name);
            assert_eq!(name.parse::<T>().unwrap(), *value);
        }
    }
}
