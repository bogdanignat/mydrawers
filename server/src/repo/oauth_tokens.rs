use sqlx::SqliteExecutor;

use super::users::User;
use crate::db::now;

#[derive(Debug, Clone, Copy, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum TokenKind {
    Access,
    Refresh,
}

/// A usable access token together with its active user.
#[derive(sqlx::FromRow)]
pub struct ActiveAccess {
    pub grant_id: String,
    pub client_id: String,
    pub client_name: String,
    pub scopes: String,
    /// Of the grant.
    pub last_used_at: Option<i64>,
    #[sqlx(flatten)]
    pub user: User,
}

#[derive(sqlx::FromRow)]
pub struct Refresh {
    pub grant_id: String,
    pub client_id: String,
    /// Of the grant.
    pub scopes: String,
    pub rotated_at: Option<i64>,
}

pub async fn insert(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
    grant_id: &str,
    kind: TokenKind,
    scopes: &str,
    lifetime: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO oauth_tokens (token_hash, grant_id, kind, scopes, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5 + ?6)",
    )
    .bind(token_hash)
    .bind(grant_id)
    .bind(kind)
    .bind(scopes)
    .bind(now())
    .bind(lifetime)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn find_access(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
) -> sqlx::Result<Option<ActiveAccess>> {
    sqlx::query_as(
        "SELECT oauth_tokens.grant_id, oauth_tokens.scopes,
                oauth_grants.client_id, oauth_grants.client_name, oauth_grants.last_used_at,
                users.id, users.email, users.name, users.role
         FROM oauth_tokens
         JOIN oauth_grants ON oauth_grants.id = oauth_tokens.grant_id
         JOIN users ON users.id = oauth_grants.user_id
         WHERE oauth_tokens.token_hash = ?
           AND oauth_tokens.kind = 'access'
           AND oauth_tokens.expires_at > ?
           AND oauth_grants.revoked_at IS NULL
           AND users.disabled_at IS NULL",
    )
    .bind(token_hash)
    .bind(now())
    .fetch_optional(db)
    .await
}

/// Also finds a token that was already exchanged, but none that is expired, revoked or of a
/// disabled user.
pub async fn find_refresh(
    db: impl SqliteExecutor<'_>,
    token_hash: &[u8],
) -> sqlx::Result<Option<Refresh>> {
    sqlx::query_as(
        "SELECT oauth_tokens.grant_id, oauth_grants.client_id, oauth_grants.scopes,
                oauth_tokens.rotated_at
         FROM oauth_tokens
         JOIN oauth_grants ON oauth_grants.id = oauth_tokens.grant_id
         JOIN users ON users.id = oauth_grants.user_id
         WHERE oauth_tokens.token_hash = ?
           AND oauth_tokens.kind = 'refresh'
           AND oauth_tokens.expires_at > ?
           AND oauth_grants.revoked_at IS NULL
           AND users.disabled_at IS NULL",
    )
    .bind(token_hash)
    .bind(now())
    .fetch_optional(db)
    .await
}

/// Keeps the time of the first exchange.
pub async fn mark_rotated(db: impl SqliteExecutor<'_>, token_hash: &[u8]) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE oauth_tokens SET rotated_at = ? WHERE token_hash = ? AND rotated_at IS NULL",
    )
    .bind(now())
    .bind(token_hash)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete_expired(db: impl SqliteExecutor<'_>) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM oauth_tokens WHERE expires_at <= ?")
        .bind(now())
        .execute(db)
        .await?;
    Ok(())
}
