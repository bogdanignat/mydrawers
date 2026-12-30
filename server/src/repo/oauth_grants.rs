use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::db::now;

/// A connected app, as its user sees it in the list.
#[derive(Debug, sqlx::FromRow)]
pub struct GrantInfo {
    pub id: String,
    pub client_id: String,
    pub client_name: String,
    pub scopes: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    /// Has a subscription that has not expired.
    pub receives_events: bool,
}

/// Returns the id of the new row.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    client_id: &str,
    client_name: &str,
    scopes: &str,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO oauth_grants (id, user_id, client_id, client_name, scopes, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(user_id)
    .bind(client_id)
    .bind(client_name)
    .bind(scopes)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

/// A grant that can still be used: one with a refresh token that is neither expired nor already
/// exchanged. The parameter is the current time.
macro_rules! usable {
    ($now:literal) => {
        concat!(
            "(oauth_grants.revoked_at IS NULL
              AND EXISTS (SELECT 1 FROM oauth_tokens
                          WHERE grant_id = oauth_grants.id AND kind = 'refresh'
                            AND rotated_at IS NULL AND expires_at > ",
            $now,
            "))"
        )
    };
}

pub(super) use usable;

/// Only the grants that can still be used.
pub async fn list(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<Vec<GrantInfo>> {
    sqlx::query_as(concat!(
        "SELECT id, client_id, client_name, scopes, created_at, last_used_at,
                EXISTS (SELECT 1 FROM event_subscriptions
                        WHERE grant_id = oauth_grants.id AND expires_at > ?2) AS receives_events
         FROM oauth_grants
         WHERE user_id = ?1 AND ",
        usable!("?2"),
        " ORDER BY id DESC"
    ))
    .bind(user_id)
    .bind(now())
    .fetch_all(db)
    .await
}

/// `None` if the user has no such grant, it can no longer be used or he is disabled.
pub async fn usable_scopes(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
    now: i64,
) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar(concat!(
        "SELECT oauth_grants.scopes
         FROM oauth_grants JOIN users ON users.id = oauth_grants.user_id
         WHERE oauth_grants.id = ?1 AND users.id = ?3 AND users.disabled_at IS NULL AND ",
        usable!("?2")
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
        "UPDATE oauth_grants SET last_used_at = ?
         WHERE id = ? AND (last_used_at IS NULL OR last_used_at <= ?)",
    )
    .bind(at)
    .bind(id)
    .bind(stale_at)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn revoke(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE oauth_grants SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL")
        .bind(now())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// `false` if the user has no such grant or it is already revoked.
pub async fn revoke_of_user(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<bool> {
    let revoked = sqlx::query(
        "UPDATE oauth_grants SET revoked_at = ?
         WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
    )
    .bind(now())
    .bind(id)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(revoked.rows_affected() == 1)
}

/// Revokes the grant that the token belongs to, unless `client_id` names another client.
pub async fn revoke_by_token(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
    client_id: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE oauth_grants SET revoked_at = ?1
         WHERE id = (SELECT grant_id FROM oauth_tokens WHERE token_hash = ?2)
           AND (?3 IS NULL OR client_id = ?3) AND revoked_at IS NULL",
    )
    .bind(now())
    .bind(token_hash)
    .bind(client_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn revoke_all(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE oauth_grants SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
        .bind(now())
        .bind(user_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Deletes the revoked grants and those without a code or token that has not expired. Their codes and
/// tokens go with them.
pub async fn delete_dead(db: impl SqliteExecutor<'_>) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM oauth_grants
         WHERE revoked_at IS NOT NULL
            OR (NOT EXISTS (SELECT 1 FROM oauth_codes
                            WHERE grant_id = oauth_grants.id AND expires_at > ?1)
                AND NOT EXISTS (SELECT 1 FROM oauth_tokens
                                WHERE grant_id = oauth_grants.id AND expires_at > ?1))",
    )
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}
