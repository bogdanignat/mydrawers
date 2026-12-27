use sqlx::SqliteExecutor;

use super::users::User;
use crate::db::now;

/// Inserts only if the user is still active and, when a password was verified, still has it.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
    user_id: &str,
    verified_password_hash: Option<&str>,
    lifetime: i64,
) -> sqlx::Result<bool> {
    let inserted = sqlx::query(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at)
         SELECT ?1, id, ?2, ?2 + ?3 FROM users
         WHERE id = ?4 AND disabled_at IS NULL AND (?5 IS NULL OR password_hash = ?5)",
    )
    .bind(token_hash)
    .bind(now())
    .bind(lifetime)
    .bind(user_id)
    .bind(verified_password_hash)
    .execute(db)
    .await?;
    Ok(inserted.rows_affected() == 1)
}

pub async fn find_user(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
) -> sqlx::Result<Option<User>> {
    sqlx::query_as(
        "SELECT users.id, users.email, users.name, users.role
         FROM sessions JOIN users ON users.id = sessions.user_id
         WHERE sessions.token_hash = ? AND sessions.expires_at > ? AND users.disabled_at IS NULL",
    )
    .bind(token_hash)
    .bind(now())
    .fetch_optional(db)
    .await
}

/// Whether the session was created after `since` and has not ended.
pub async fn is_newer(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
    since: i64,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sessions
                        WHERE token_hash = ? AND created_at > ? AND expires_at > ?)",
    )
    .bind(token_hash)
    .bind(since)
    .bind(now())
    .fetch_one(db)
    .await
}

pub async fn delete(db: impl SqliteExecutor<'_>, token_hash: Vec<u8>) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
        .bind(token_hash)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete_expired(db: impl SqliteExecutor<'_>) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
        .bind(now())
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete_for_user(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE user_id = ?")
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Deletes the user's sessions, except the one with this hash.
pub async fn delete_others(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    token_hash: Vec<u8>,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE user_id = ? AND token_hash <> ?")
        .bind(user_id)
        .bind(token_hash)
        .execute(db)
        .await?;
    Ok(())
}
