//! The read API of the referee: what the web UI and the tournament runner
//! send and receive.
//!
//! This module is the contract of the endpoints the referee serves under
//! `/api`, besides the live stream: the request and response types, the
//! paths and the error codes. The referee implements it, the web API layer,
//! the screens and the `eval` crate speak it.
//!
//! `docs/read-api.md` is the full contract: every parameter, every error
//! with its HTTP status, the definition of every derived number, the size of
//! every list and the points that are still open. The table below is its
//! summary.
//!
//! | Method and path | Request | Response |
//! | --- | --- | --- |
//! | `GET /api/models` | | [`ModelCatalogue`] |
//! | `POST /api/tournaments` | [`TournamentConfig`] | [`Tournament`] |
//! | `POST /api/tournaments/{id}/stop` | | [`Tournament`] |
//! | `GET /api/tournaments/{id}/results` | | [`TournamentResults`] |
//! | `GET /api/rounds/{id}/log` | | [`RoundLog`] |
//! | `GET /api/usage` | query [`UsageQuery`] | [`UsageReport`] |
//!
//! Every error is an [`ErrorBody`] carrying an [`ErrorCode`].
//!
//! # Conventions
//!
//! The JSON conventions of the crate apply (see the crate documentation),
//! and three rules are specific to this API:
//!
//! - **Secrecy.** Red's attack is served only for finished rounds. Every
//!   type that could carry it says which of its fields are `null` until
//!   then ([`RoundSummary`], [`RoundLog`]), and statistics count finished
//!   rounds only ([`DefenceStats`]).
//! - **Derived numbers come from the referee.** Medians, totals and
//!   per-round averages are computed once, by the functions of this module
//!   ([`median`], [`tokens_per_resolved_round`],
//!   [`DefenceStats::from_rounds`], [`CreditBudget::project`],
//!   [`CreditBalance::new`]). A rate travels as its numerator and its
//!   denominator; the UI only formats.
//! - **Every list is bounded**, and no response is paginated. Each response
//!   type says what bounds it.
//!
//! # What is not here
//!
//! The endpoints, their queries and the OpenAPI description, which belong to
//! the referee. The types are plain serde types on purpose: structs, string
//! enums and enums tagged by one field, which an OpenAPI schema can describe
//! as they are. With the feature `openapi` they derive their schemas, from
//! which the referee builds the description (`docs/read-api.openapi.json`).
//!
//! The rules of the game are the referee's too. Where a response carries a
//! number that follows from them (a detection time, a useless action, an
//! estimated cost), this module says what the number means and leaves how it
//! is obtained to the referee.

mod config;
mod error;
mod log;
mod models;
pub mod paths;
mod results;
mod round;
#[cfg(test)]
pub(crate) mod samples;
mod tournament;
mod usage;

pub use config::{
    AiPlayer, BlueBudget, BluePlayer, ConfigError, Connection, IntensityLevel, RedPlayer,
    Defences, RoundPlayers, Rules, RulesPreset, TournamentConfig,
};
pub use error::{ErrorBody, ErrorCode, ErrorDetail};
pub use log::{Actor, MarkerDetail, RoundLog, RoundMarker, RoundStep, SloColour, StepDetail};
pub use models::{ConnectionInfo, ModelCatalogue, ModelInfo, ModelSpeed, TournamentEstimate};
pub use results::{
    median, AttackStats, Contender, DefenceStats, FaultStats, HeadToHead, MatchupResults,
    ModelRecord, RoundsWon, TournamentResults,
};
pub use round::{RoundOutcome, RoundSummary};
pub use tournament::{Tournament, TournamentStatus};
pub use usage::{
    tokens_per_resolved_round, CreditBalance, CreditBudget, ModelEfficiency, ModelUsage,
    UsageBucket, UsageBySide, UsageCall, UsageOverview, UsagePeriod, UsagePoint, UsageQuery,
    UsageReport, UsageSeries, UsageTotals,
};

/// The `period` query parameter of `GET /api/usage`.
pub const PERIOD_PARAM: &str = "period";

/// The `round_id` query parameter of `GET /api/usage`.
pub const ROUND_ID_PARAM: &str = "round_id";

/// The `tournament_id` query parameter of `GET /api/usage`.
pub const TOURNAMENT_ID_PARAM: &str = "tournament_id";
