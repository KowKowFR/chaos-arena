//! The agent-facing API of the referee: what Red and Blue send and receive.
//!
//! Agents never touch the cluster. Everything they do goes through the HTTP
//! endpoints the referee serves under `/agents`, and this module is the
//! contract of those endpoints: the request and response types, the paths,
//! the headers and the error codes. The referee implements it, the agents'
//! client and the fake referee of `crates/agents` speak it.
//!
//! `docs/agent-api.md` is the full contract: who may call what in which
//! phase, every error with its HTTP status, the idempotency and retry rules,
//! and the points that are still open. The table below is its summary.
//!
//! | Method and path | Caller | Request | Response |
//! | --- | --- | --- | --- |
//! | `GET /agents/rounds/current` | both | query `after`, `wait_ms` | [`CurrentRound`] |
//! | `GET /agents/rounds/{id}/briefing` | Red | | [`RedBriefing`] |
//! | `POST /agents/rounds/{id}/attack` | Red | [`Attack`](crate::Attack) | [`AttackResponse`] |
//! | `POST /agents/rounds/{id}/tools` | both | [`ToolRequest`] | [`ToolResponse`] |
//! | `POST /agents/rounds/{id}/diagnosis` | Blue | [`Diagnosis`](crate::Diagnosis) | [`ToolResponse`] |
//! | `POST /agents/rounds/{id}/text` | both | [`TextChunk`] | [`TextAck`] |
//! | `POST /agents/usage` | both | [`LlmUsage`](crate::LlmUsage) | no content |
//! | `POST /agents/models` | both | [`OfferedModels`] | no content |
//!
//! Every error is an [`ErrorBody`] carrying an [`ErrorCode`].
//!
//! # Conventions
//!
//! The JSON conventions of the crate apply (see the crate documentation).
//! Two headers belong to the contract:
//!
//! - `Authorization: Bearer <key>` on every request. The key is the secret of
//!   one side; the referee derives the [`Side`](crate::Side) of the caller
//!   from it and from nothing else.
//! - [`IDEMPOTENCY_KEY_HEADER`] on every `POST` but the text one, which is
//!   ordered and de-duplicated by its own sequence number, and the models
//!   one, which replaces a list and is harmless to repeat. See
//!   [`IdempotencyKey`].
//!
//! # What is not here
//!
//! The rules themselves. The budgets (30 calls, 4 actions, 3 diagnoses), the
//! bounds of the action tools (1 to 5 replicas, 1 GiB), the truncation of
//! tool results (2,000 characters), the fault bounds and the timeouts are
//! enforced by the referee. These types carry whatever the referee decides
//! ([`Budget`], [`CatalogueEntry`], [`RoundStatus::phase_deadline`]) and
//! validate none of it.
//!
//! These types are not exported to TypeScript: the web UI never calls this
//! API.

mod attack;
mod error;
mod idempotency;
mod models;
pub mod paths;
mod round;
mod text;
mod tool;

pub use attack::{
    AttackRefusalReason, AttackResponse, AttackVerdict, CatalogueEntry, IntensityBounds,
    PastAttack, RedBriefing,
};
pub use error::{ErrorBody, ErrorCode, ErrorDetail};
pub use idempotency::IdempotencyKey;
pub use models::{OfferedModel, OfferedModels};
pub use round::{side_to_move, Budget, CurrentRound, Cursor, Player, Quota, RoundStatus};
pub use text::{TextAck, TextChunk};
pub use tool::{
    DescribeArgs, EventsArgs, LogsArgs, ObjectKind, PodsArgs, PromqlArgs, RestartArgs,
    RollbackArgs, RolloutHistoryArgs, ScaleArgs, SetMemoryLimitArgs, ToolArgs, ToolArgsError,
    ToolRequest, ToolResponse,
};

/// Scheme of the `Authorization` header: the value is `Bearer <key>`, where
/// the key is the secret of the calling side.
pub const AUTHORIZATION_SCHEME: &str = "Bearer";

/// Header that carries the [`IdempotencyKey`] of a `POST` request.
pub const IDEMPOTENCY_KEY_HEADER: &str = "idempotency-key";

/// Query parameter of `GET /agents/rounds/current`: the [`Cursor`] of the
/// last answer the agent has seen.
pub const AFTER_PARAM: &str = "after";

/// Query parameter of `GET /agents/rounds/current`: how long the referee may
/// hold the request while nothing changes, in milliseconds.
pub const WAIT_MS_PARAM: &str = "wait_ms";
