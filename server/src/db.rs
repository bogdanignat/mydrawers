use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Context;
use sqlx::{
    Sqlite, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous},
};

use crate::drawers::search;

/// Opens the database, creating it if needed, and brings its schema and its search keys up to date.
pub async fn open(path: &Path) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    let db = SqlitePool::connect_with(options)
        .await
        .with_context(|| format!("cannot open the database {}", path.display()))?;
    sqlx::migrate!()
        .run(&db)
        .await
        .context("database migration failed")?;
    search::normalize_existing(&db)
        .await
        .context("cannot update the search keys of the items in drawers")?;
    Ok(db)
}

/// Litestream has to run every checkpoint itself, otherwise it loses track of the WAL.
pub async fn close(db: &SqlitePool, litestream: bool) {
    if !litestream {
        // The first column is 1 if another connection was in the way; that is not an error.
        let checkpoint = sqlx::query_scalar::<_, i64>("PRAGMA wal_checkpoint(TRUNCATE)");
        match checkpoint.fetch_one(db).await {
            Ok(0) => {}
            Ok(_) => tracing::warn!("final checkpoint is incomplete: the database is in use"),
            Err(error) => tracing::warn!(%error, "final checkpoint failed"),
        }
    }
    db.close().await;
}

/// Takes the write lock from the start, so what the transaction reads cannot change before it writes.
pub async fn begin_write(db: &SqlitePool) -> sqlx::Result<Transaction<'static, Sqlite>> {
    db.begin_with("BEGIN IMMEDIATE").await
}

/// Unix seconds, the time format of every table.
pub fn now() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
    elapsed.map_or(0, |elapsed| elapsed.as_secs() as i64)
}
