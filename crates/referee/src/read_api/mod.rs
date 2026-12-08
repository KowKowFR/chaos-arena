//! The answers of the read API, built from the record of the game.
//!
//! The contract is `common::read_api` and `docs/read-api.md`; the routes
//! are in `routes/api`. This module turns what the referee stored (the
//! tables of [`crate::db`]) into the responses of the contract:
//!
//! - [`rounds`]: a stored round as a [`RoundSummary`](common::read_api::RoundSummary),
//!   how it ended and what it measured, with the answer sheet of a round
//!   still being played left out;
//! - [`usage`]: the report of `GET /api/usage`;
//! - [`results`]: the results of `GET /api/tournaments/{id}/results`;
//! - [`log`]: the replay of `GET /api/rounds/{id}/log`.
//!
//! Each response is computed in two steps: a loader reads what it needs in
//! one snapshot of the database (a read-only `REPEATABLE READ`
//! transaction, so that a round that ends meanwhile is seen either before
//! or after, never half), then a pure function turns it into the response.
//! The pure part is where the rules of the contract are, and is tested
//! without a database; the loaders are tested against PostgreSQL
//! (`tests/read_api.rs`).
//!
//! # The facts of the scoring
//!
//! A finished round has the facts the scoring engine stored with its end
//! (migration `0003`): the detection instant, whether the attack was
//! effective, its useless actions. A round being played has none stored:
//! its live values come from scoring its events with the rules of its
//! tournament, as the engine does ([`rounds::live_facts`]). A tournament
//! recorded without rules has no scoring: its rounds have no facts.

pub mod log;
pub mod results;
pub mod rounds;
pub mod usage;

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use common::{Phase, RoundId, TournamentId};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use self::rounds::RoundRecord;
use self::usage::CallGroup;
use crate::db::read_api::{self as queries, CallScope, RoundScope};
use crate::db::{events, tournaments, DbError};
use crate::scoring::ScoringRules;

/// Why a response of the read API was not computed.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The round of the request does not exist.
    #[error("no round has the id {0}")]
    RoundNotFound(RoundId),
    /// The tournament of the request does not exist.
    #[error("no tournament has the id {0}")]
    TournamentNotFound(TournamentId),
    /// The record could not be read.
    #[error(transparent)]
    Db(#[from] DbError),
}

/// Opens a read-only transaction that sees one snapshot of the database for
/// all its statements.
///
/// # Errors
///
/// The database cannot be reached.
pub async fn snapshot(db: &PgPool) -> Result<Transaction<'static, Postgres>, DbError> {
    let mut tx = db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

/// The calls of the rounds of `scope`.
const fn calls_of(scope: RoundScope) -> CallScope {
    match scope {
        RoundScope::Round(id) => CallScope::Round(id),
        RoundScope::Tournament(id) => CallScope::Tournament(id),
        RoundScope::OpenedBetween(start, end) => CallScope::RoundsOpenedBetween(start, end),
    }
}

/// The rounds of `scope` as they are stored: with their attack and their
/// facts once finished, their diagnoses and their usage; and their calls,
/// added up by round, side and model.
///
/// # Errors
///
/// The record could not be read.
pub async fn stored_records(
    db: &mut PgConnection,
    scope: RoundScope,
) -> Result<(Vec<RoundRecord>, Vec<CallGroup>), DbError> {
    let mut records = queries::rounds(&mut *db, scope).await?;
    let mut diagnoses = queries::diagnoses(&mut *db, scope).await?;
    let calls = queries::call_groups(&mut *db, calls_of(scope)).await?;

    let usage = usage::usage_by_round(&calls);
    for record in &mut records {
        record.diagnoses = diagnoses.remove(&record.round.id).unwrap_or_default();
        record.usage = usage.get(&record.round.id).copied().unwrap_or_default();
    }
    Ok((records, calls))
}

/// [`stored_records`], with the live facts of the rounds being played.
///
/// # Errors
///
/// The record could not be read.
pub async fn records(
    db: &mut PgConnection,
    scope: RoundScope,
) -> Result<(Vec<RoundRecord>, Vec<CallGroup>), DbError> {
    let (mut records, calls) = stored_records(&mut *db, scope).await?;

    let mut rules: HashMap<TournamentId, Option<ScoringRules>> = HashMap::new();
    for record in records
        .iter_mut()
        .filter(|record| record.round.phase != Phase::Finished)
    {
        let tournament_rules = match rules.entry(record.round.tournament_id) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(unknown) => {
                let found = tournaments::find_scoring(&mut *db, *unknown.key()).await?;
                unknown.insert(found)
            }
        };
        let events = events::list_for_round(&mut *db, record.round.id).await?;
        let scored = rounds::score(&events, tournament_rules.as_ref());
        record.scoring = rounds::live_facts(scored.as_ref());
    }
    Ok((records, calls))
}
