use sqlx::SqliteExecutor;
use uuid::Uuid;

use super::users::User;
use crate::db::now;

/// What the owner sees in the list of tokens; the hash is never read back.
#[derive(Debug, sqlx::FromRow)]
pub struct TokenInfo {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    pub scopes: String,
    pub expires_at: Option<i64>,
    pub last_used_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub created_at: i64,
}

/// A usable token together with its active owner.
#[derive(sqlx::FromRow)]
pub struct ActiveToken {
    pub token_id: String,
    /// Not `name`, which is the user's.
    pub token_name: String,
    pub scopes: String,
    pub last_used_at: Option<i64>,
    #[sqlx(flatten)]
    pub user: User,
}

pub struct NewToken<'a> {
    pub user_id: &'a str,
    pub name: &'a str,
    pub token_prefix: &'a str,
    pub token_hash: Vec<u8>,
    pub scopes: String,
    pub expires_at: Option<i64>,
}

/// Returns the id of the new row.
pub async fn insert(db: impl SqliteExecutor<'_>, token: NewToken<'_>) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO mcp_tokens
             (id, user_id, name, token_prefix, token_hash, scopes, expires_at, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(token.user_id)
    .bind(token.name)
    .bind(token.token_prefix)
    .bind(token.token_hash)
    .bind(token.scopes)
    .bind(token.expires_at)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

pub async fn list(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<Vec<TokenInfo>> {
    sqlx::query_as(
        "SELECT id, name, token_prefix, scopes, expires_at, last_used_at, revoked_at, created_at
         FROM mcp_tokens WHERE user_id = ? ORDER BY id DESC",
    )
    .bind(user_id)
    .fetch_all(db)
    .await
}

/// A token that can still be used, of an active user. `?2` is the current time.
macro_rules! usable {
    () => {
        "(mcp_tokens.revoked_at IS NULL
          AND (mcp_tokens.expires_at IS NULL OR mcp_tokens.expires_at > ?2)
          AND users.disabled_at IS NULL)"
    };
}

pub async fn find_active(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
) -> sqlx::Result<Option<ActiveToken>> {
    sqlx::query_as(concat!(
        "SELECT mcp_tokens.id AS token_id, mcp_tokens.name AS token_name, mcp_tokens.scopes,
                mcp_tokens.last_used_at,
                users.id, users.email, users.name, users.role
         FROM mcp_tokens JOIN users ON users.id = mcp_tokens.user_id
         WHERE mcp_tokens.token_hash = ?1 AND ",
        usable!()
    ))
    .bind(token_hash)
    .bind(now())
    .fetch_optional(db)
    .await
}

/// `None` if the user has no such token, it can no longer be used or he is disabled.
pub async fn usable_scopes(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
    now: i64,
) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar(concat!(
        "SELECT mcp_tokens.scopes
         FROM mcp_tokens JOIN users ON users.id = mcp_tokens.user_id
         WHERE mcp_tokens.id = ?1 AND users.id = ?3 AND ",
        usable!()
    ))
    .bind(id)
    .bind(now)
    .bind(user_id)
    .fetch_optional(db)
    .await
}

/// Changes nothing if a use after `stale_at` is already recorded.
pub async fn set_last_used(
    db: impl SqliteExecutor<'_>,
    id: &str,
    at: i64,
    stale_at: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE mcp_tokens SET last_used_at = ?
         WHERE id = ? AND (last_used_at IS NULL OR last_used_at <= ?)",
    )
    .bind(at)
    .bind(id)
    .bind(stale_at)
    .execute(db)
    .await?;
    Ok(())
}

/// `false` if the user has no such token or it is already revoked.
pub async fn revoke(db: impl SqliteExecutor<'_>, user_id: &str, id: &str) -> sqlx::Result<bool> {
    let revoked = sqlx::query(
        "UPDATE mcp_tokens SET revoked_at = ? WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
    )
    .bind(now())
    .bind(id)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(revoked.rows_affected() == 1)
}

pub async fn revoke_all(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE mcp_tokens SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
        .bind(now())
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}
