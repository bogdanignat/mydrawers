use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::db::now;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct User {
    pub id: String,
    pub email: String,
    pub name: String,
    pub role: Role,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Role {
    Admin,
    Member,
}

pub async fn any_exists(db: impl SqliteExecutor<'_>) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users)")
        .fetch_one(db)
        .await
}

/// `email` must already be normalized. A user signs in with a password, with Google or with both.
/// Returns the new user's id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    email: &str,
    name: &str,
    role: Role,
    password_hash: Option<&str>,
    google_sub: Option<&str>,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO users (id, email, name, role, password_hash, google_sub, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(email)
    .bind(name)
    .bind(role)
    .bind(password_hash)
    .bind(google_sub)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

pub async fn is_active_admin(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users
                        WHERE id = ? AND role = 'admin' AND disabled_at IS NULL)",
    )
    .bind(id)
    .fetch_one(db)
    .await
}

/// The id and password hash of an active user who can sign in with a password.
pub async fn find_password(
    db: impl SqliteExecutor<'_>,
    email: &str,
) -> sqlx::Result<Option<(String, String)>> {
    sqlx::query_as(
        "SELECT id, password_hash FROM users
         WHERE email = ? AND password_hash IS NOT NULL AND disabled_at IS NULL",
    )
    .bind(email)
    .fetch_optional(db)
    .await
}

/// Leaves the new password as the only way to sign in. Returns the user's id, or `None` if the email
/// is unknown.
pub async fn reset_password(
    db: impl SqliteExecutor<'_>,
    email: &str,
    password_hash: &str,
) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar(
        "UPDATE users SET password_hash = ?, google_sub = NULL WHERE email = ? RETURNING id",
    )
    .bind(password_hash)
    .bind(email)
    .fetch_optional(db)
    .await
}

pub async fn email_exists(db: impl SqliteExecutor<'_>, email: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE email = ?)")
        .bind(email)
        .fetch_one(db)
        .await
}

/// The id of the linked user, disabled or not.
pub async fn find_by_google_sub(
    db: impl SqliteExecutor<'_>,
    google_sub: &str,
) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT id FROM users WHERE google_sub = ?")
        .bind(google_sub)
        .fetch_optional(db)
        .await
}

/// `false` if this Google account belongs to someone else, or the user already has another one.
pub async fn link_google(
    db: impl SqliteExecutor<'_>,
    id: &str,
    google_sub: &str,
) -> sqlx::Result<bool> {
    let linked = sqlx::query(
        "UPDATE users SET google_sub = ?1
         WHERE id = ?2 AND (google_sub IS NULL OR google_sub = ?1)
           AND NOT EXISTS (SELECT 1 FROM users WHERE google_sub = ?1 AND id <> ?2)",
    )
    .bind(google_sub)
    .bind(id)
    .execute(db)
    .await?;
    Ok(linked.rows_affected() == 1)
}

/// `false` if the user has no password, so Google is their only way in.
pub async fn unlink_google(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<bool> {
    let unlinked = sqlx::query(
        "UPDATE users SET google_sub = NULL WHERE id = ? AND password_hash IS NOT NULL",
    )
    .bind(id)
    .execute(db)
    .await?;
    Ok(unlinked.rows_affected() == 1)
}
