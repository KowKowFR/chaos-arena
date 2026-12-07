//! SQL queries on the `tasks` table.
//!
//! Queries are checked at run time: no database exists when the crate is built.

use async_trait::async_trait;
use observability::{CheckError, ReadinessCheck};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{NewTask, Task};

/// Readiness check of the database: one `SELECT 1` on a pooled connection.
pub(crate) struct PostgresCheck {
    pool: PgPool,
}

impl PostgresCheck {
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ReadinessCheck for PostgresCheck {
    fn dependency(&self) -> &'static str {
        "postgres"
    }

    async fn check(&self) -> Result<(), CheckError> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|error| CheckError::new(check_failure(&error)))
    }
}

/// Why the check failed, as a fixed text: a database error can quote parts
/// of the connection settings, and this text is shown by `/readyz`.
fn check_failure(error: &sqlx::Error) -> &'static str {
    match error {
        sqlx::Error::PoolTimedOut => "no connection available",
        sqlx::Error::PoolClosed => "connection pool closed",
        sqlx::Error::Io(_) | sqlx::Error::Tls(_) => "connection failed",
        _ => "query failed",
    }
}

/// Columns of a [`Task`]. PostgreSQL formats `created_at` as RFC 3339 text.
macro_rules! task_columns {
    () => {
        r#"
        tasks.id,
        tasks.title,
        tasks.description,
        to_char(tasks.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS created_at
        "#
    };
}

pub(crate) async fn insert(pool: &PgPool, task: &NewTask) -> Result<Task, sqlx::Error> {
    sqlx::query_as(concat!(
        "INSERT INTO tasks (title, description) VALUES ($1, $2) RETURNING",
        task_columns!()
    ))
    .bind(&task.title)
    .bind(&task.description)
    .fetch_one(pool)
    .await
}

/// Returns up to `limit` tasks, most recent first.
pub(crate) async fn list(pool: &PgPool, limit: u32) -> Result<Vec<Task>, sqlx::Error> {
    sqlx::query_as(concat!(
        "SELECT",
        task_columns!(),
        "FROM tasks ORDER BY tasks.created_at DESC, tasks.id DESC LIMIT $1"
    ))
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
}

pub(crate) async fn find(pool: &PgPool, id: Uuid) -> Result<Option<Task>, sqlx::Error> {
    sqlx::query_as(concat!(
        "SELECT",
        task_columns!(),
        "FROM tasks WHERE tasks.id = $1"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Deletes a task and tells whether it existed.
pub(crate) async fn delete(pool: &PgPool, id: Uuid) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM tasks WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn check_failures_are_fixed_texts() {
        let refused = sqlx::Error::Io(io::Error::from(io::ErrorKind::ConnectionRefused));

        assert_eq!(check_failure(&refused), "connection failed");
        assert_eq!(
            check_failure(&sqlx::Error::PoolTimedOut),
            "no connection available"
        );
        assert_eq!(
            check_failure(&sqlx::Error::PoolClosed),
            "connection pool closed"
        );
        assert_eq!(check_failure(&sqlx::Error::RowNotFound), "query failed");
    }
}
