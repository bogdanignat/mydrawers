//! Which connected apps are told about new inbox items, and where.

use sqlx::SqliteExecutor;

use super::oauth_grants::usable;

/// Has secrets in clear, so it cannot be printed.
#[derive(sqlx::FromRow)]
pub struct Subscription {
    pub id: String,
    pub user_id: String,
    pub grant_id: String,
    pub url: String,
    pub arguments: String,
    pub secret: String,
    pub old_secret: Option<String>,
    pub old_secret_until: Option<i64>,
    pub after_item: String,
    pub created_at: i64,
}

pub struct NewSubscription<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub grant_id: &'a str,
    pub url: &'a str,
    pub arguments: &'a str,
    pub secret: &'a str,
    /// For the secret that this one replaces, if it does.
    pub old_secret_until: i64,
    pub verified_at: i64,
    pub after_item: &'a str,
    pub expires_at: i64,
    pub now: i64,
}

/// Inserts the subscription or refreshes it. What it has already told is not told again.
pub async fn save(db: impl SqliteExecutor<'_>, new: &NewSubscription<'_>) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO event_subscriptions (id, user_id, grant_id, url, arguments, secret, verified_at,
                                          after_item, expires_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (id) DO UPDATE SET
             grant_id = excluded.grant_id,
             old_secret = iif(secret = excluded.secret, old_secret, secret),
             old_secret_until = iif(secret = excluded.secret, old_secret_until, ?11),
             secret = excluded.secret,
             verified_at = excluded.verified_at,
             expires_at = excluded.expires_at",
    )
    .bind(new.id)
    .bind(new.user_id)
    .bind(new.grant_id)
    .bind(new.url)
    .bind(new.arguments)
    .bind(new.secret)
    .bind(new.verified_at)
    .bind(new.after_item)
    .bind(new.expires_at)
    .bind(new.now)
    .bind(new.old_secret_until)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn any(db: impl SqliteExecutor<'_>) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM event_subscriptions)")
        .fetch_one(db)
        .await
}

pub async fn list(db: impl SqliteExecutor<'_>) -> sqlx::Result<Vec<Subscription>> {
    sqlx::query_as("SELECT * FROM event_subscriptions ORDER BY id")
        .fetch_all(db)
        .await
}

pub async fn find_active(
    db: impl SqliteExecutor<'_>,
    id: &str,
    now: i64,
) -> sqlx::Result<Option<Subscription>> {
    sqlx::query_as("SELECT * FROM event_subscriptions WHERE id = ? AND expires_at > ?")
        .bind(id)
        .bind(now)
        .fetch_optional(db)
        .await
}

pub async fn count_others(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM event_subscriptions WHERE user_id = ? AND id <> ?")
        .bind(user_id)
        .bind(id)
        .fetch_one(db)
        .await
}

/// When the user last had the address verified, for any of his subscriptions.
pub async fn verified_at(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    url: &str,
) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT MAX(verified_at) FROM event_subscriptions WHERE user_id = ? AND url = ?",
    )
    .bind(user_id)
    .bind(url)
    .fetch_one(db)
    .await
}

/// Those that no longer sign.
pub async fn delete_old_secrets(db: impl SqliteExecutor<'_>, now: i64) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE event_subscriptions SET old_secret = NULL, old_secret_until = NULL
         WHERE old_secret_until <= ?",
    )
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// The deliveries go with it.
pub async fn delete(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM event_subscriptions WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Those that have expired and those of apps that are no longer connected.
pub async fn delete_ended(db: impl SqliteExecutor<'_>, now: i64) -> sqlx::Result<()> {
    sqlx::query(concat!(
        "DELETE FROM event_subscriptions
         WHERE expires_at <= ?1
            OR NOT EXISTS (SELECT 1 FROM oauth_grants
                           WHERE oauth_grants.id = event_subscriptions.grant_id AND ",
        usable!("?1"),
        ")"
    ))
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}
