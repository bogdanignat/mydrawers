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

/// `email` must already be normalized. Returns the new user's id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    email: &str,
    name: &str,
    role: Role,
    password_hash: &str,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO users (id, email, name, role, password_hash, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(email)
    .bind(name)
    .bind(role)
    .bind(password_hash)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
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

/// Returns the user's id, or `None` if the email is unknown.
pub async fn set_password(
    db: impl SqliteExecutor<'_>,
    email: &str,
    password_hash: &str,
) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("UPDATE users SET password_hash = ? WHERE email = ? RETURNING id")
        .bind(password_hash)
        .bind(email)
        .fetch_optional(db)
        .await
}
