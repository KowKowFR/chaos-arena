//! The lock that makes one engine the only one to play on its database.
//!
//! The referee runs as one replica, but when its pod is deleted or evicted
//! the old and the new pod can run at the same time for a moment. Two engines
//! would then drive the same tournament. The engine takes this lock before it
//! resumes or plays, and holds it for as long as the process runs.
//!
//! It is a PostgreSQL session-level advisory lock, held by a connection of its
//! own outside the pool: it is released when the connection is closed, by
//! [`EngineLock::release`] or by the end of the process. The key includes the
//! current schema, so engines on different schemas of one database, as the
//! tests run them, do not exclude each other.

use std::time::Duration;

use sqlx::{Connection, PgConnection, PgPool};

use super::DbError;

/// The first half of the key of the lock, fixed for every referee; the second
/// half is the hash of the current schema.
const LOCK_CLASS: i32 = 0x4152_454e;

/// How long [`EngineLock::acquire`] waits between two attempts while another
/// engine holds the lock.
pub const RETRY_DELAY: Duration = Duration::from_secs(1);

/// The lock of the engine, held until it is released or dropped.
#[derive(Debug)]
pub struct EngineLock {
    connection: PgConnection,
}

impl EngineLock {
    /// Takes the lock when it is free; `None` while another engine holds it.
    ///
    /// # Errors
    ///
    /// When the database cannot be reached.
    pub async fn try_acquire(pool: &PgPool) -> Result<Option<Self>, DbError> {
        let mut connection = pool.acquire().await?.detach();
        if take(&mut connection).await? {
            Ok(Some(Self { connection }))
        } else {
            connection.close().await?;
            Ok(None)
        }
    }

    /// Takes the lock, waiting `retry` between two attempts for as long as
    /// another engine holds it.
    ///
    /// # Errors
    ///
    /// When the database cannot be reached.
    pub async fn acquire(pool: &PgPool, retry: Duration) -> Result<Self, DbError> {
        let mut connection = pool.acquire().await?.detach();
        let mut logged = false;
        while !take(&mut connection).await? {
            if !logged {
                tracing::warn!("another referee plays on this database: waiting for it to stop");
                logged = true;
            }
            tokio::time::sleep(retry).await;
        }
        Ok(Self { connection })
    }

    /// Releases the lock: another engine may now play.
    ///
    /// # Errors
    ///
    /// When the connection cannot be closed cleanly; the lock is released by
    /// the server all the same.
    pub async fn release(self) -> Result<(), DbError> {
        self.connection.close().await?;
        Ok(())
    }
}

async fn take(connection: &mut PgConnection) -> Result<bool, DbError> {
    let taken = sqlx::query_scalar("SELECT pg_try_advisory_lock($1, hashtext(current_schema()))")
        .bind(LOCK_CLASS)
        .fetch_one(connection)
        .await?;
    Ok(taken)
}
