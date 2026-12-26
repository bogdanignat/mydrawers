use sqlx::SqliteExecutor;

use crate::db::now;

/// A Google sign-in in progress. Without `Debug`: the verifier and the nonce are secrets.
#[derive(sqlx::FromRow)]
pub struct OauthState {
    pub browser_hash: Vec<u8>,
    pub pkce_verifier: String,
    pub nonce: String,
    pub redirect_to: String,
    pub invite_id: Option<String>,
    pub link_user_id: Option<String>,
    pub expires_at: i64,
}

pub async fn insert(
    db: impl SqliteExecutor<'_>,
    state_hash: Vec<u8>,
    row: &OauthState,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO oauth_states (state_hash, browser_hash, pkce_verifier, nonce, redirect_to,
                                   invite_id, link_user_id, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(state_hash)
    .bind(&row.browser_hash)
    .bind(&row.pkce_verifier)
    .bind(&row.nonce)
    .bind(&row.redirect_to)
    .bind(&row.invite_id)
    .bind(&row.link_user_id)
    .bind(row.expires_at)
    .execute(db)
    .await?;
    Ok(())
}

/// Reads and deletes in one statement, so only one request gets the row.
pub async fn take(
    db: impl SqliteExecutor<'_>,
    state_hash: Vec<u8>,
) -> sqlx::Result<Option<OauthState>> {
    sqlx::query_as(
        "DELETE FROM oauth_states WHERE state_hash = ?
         RETURNING browser_hash, pkce_verifier, nonce, redirect_to, invite_id, link_user_id,
                   expires_at",
    )
    .bind(state_hash)
    .fetch_optional(db)
    .await
}

pub async fn delete_expired(db: impl SqliteExecutor<'_>) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM oauth_states WHERE expires_at <= ?")
        .bind(now())
        .execute(db)
        .await?;
    Ok(())
}
