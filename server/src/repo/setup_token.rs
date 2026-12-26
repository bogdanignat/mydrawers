use sqlx::SqliteExecutor;

use crate::db::now;

/// Replaces the previous token: only the one from the latest start is valid.
pub async fn replace(db: impl SqliteExecutor<'_>, token_hash: Vec<u8>) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT OR REPLACE INTO setup_tokens (id, token_hash, created_at) VALUES (1, ?, ?)",
    )
    .bind(token_hash)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn matches(db: impl SqliteExecutor<'_>, token_hash: Vec<u8>) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM setup_tokens WHERE token_hash = ?)")
        .bind(token_hash)
        .fetch_one(db)
        .await
}

pub async fn delete(db: impl SqliteExecutor<'_>) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM setup_tokens").execute(db).await?;
    Ok(())
}
