//! The answers of the read API, built from the record of the game.
//!
//! The contract is `common::read_api` and `docs/read-api.md`; the routes
//! are in `routes/api`. This module turns what the referee stored (the
//! tables of [`crate::db`]) into the responses of the contract:
//!
//! - [`rounds`]: a stored round as a [`RoundSummary`](common::read_api::RoundSummary),
//!   how it ended and what it measured, with the answer sheet of a round
//!   still being played left out;
//! - [`usage`]: the report of `GET /api/usage`.
//!
//! Each response is computed in two steps: a loader reads what it needs in
//! one snapshot of the database (a read-only `REPEATABLE READ`
//! transaction, so that a round that ends meanwhile is seen either before
//! or after, never half), then a pure function turns it into the response.
//! The pure part is where the rules of the contract are, and is tested
//! without a database; the loaders are tested against PostgreSQL
//! (`tests/read_api.rs`).

pub mod rounds;
pub mod usage;

use sqlx::{PgPool, Postgres, Transaction};

use crate::db::DbError;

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
