use sqlx::SqliteExecutor;

use crate::db::now;

#[derive(sqlx::FromRow)]
pub struct Code {
    pub grant_id: String,
    pub client_id: String,
    pub scopes: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub used_at: Option<i64>,
}

pub async fn insert(
    db: impl SqliteExecutor<'_>,
    code_hash: Vec<u8>,
    grant_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    lifetime: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO oauth_codes (code_hash, grant_id, redirect_uri, code_challenge, expires_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(code_hash)
    .bind(grant_id)
    .bind(redirect_uri)
    .bind(code_challenge)
    .bind(now() + lifetime)
    .execute(db)
    .await?;
    Ok(())
}

/// Also finds a used code, but none that is expired, revoked or of a disabled user.
pub async fn find(db: impl SqliteExecutor<'_>, code_hash: &[u8]) -> sqlx::Result<Option<Code>> {
    sqlx::query_as(
        "SELECT oauth_codes.grant_id, oauth_grants.client_id, oauth_grants.scopes,
                oauth_codes.redirect_uri, oauth_codes.code_challenge, oauth_codes.used_at
         FROM oauth_codes
         JOIN oauth_grants ON oauth_grants.id = oauth_codes.grant_id
         JOIN users ON users.id = oauth_grants.user_id
         WHERE oauth_codes.code_hash = ?
           AND oauth_codes.expires_at > ?
           AND oauth_grants.revoked_at IS NULL
           AND users.disabled_at IS NULL",
    )
    .bind(code_hash)
    .bind(now())
    .fetch_optional(db)
    .await
}

pub async fn mark_used(db: impl SqliteExecutor<'_>, code_hash: &[u8]) -> sqlx::Result<()> {
    sqlx::query("UPDATE oauth_codes SET used_at = ? WHERE code_hash = ?")
        .bind(now())
        .bind(code_hash)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn delete_expired(db: impl SqliteExecutor<'_>) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM oauth_codes WHERE expires_at <= ?")
        .bind(now())
        .execute(db)
        .await?;
    Ok(())
}
