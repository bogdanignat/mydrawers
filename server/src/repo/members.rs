//! Users as the admins manage them, and what the other members may know about them.

use serde::Deserialize;
use sqlx::{SqliteConnection, SqliteExecutor};

use super::users::{Role, SignInMethods, User};
use crate::db::now;

#[derive(Debug, sqlx::FromRow)]
pub struct Member {
    #[sqlx(flatten)]
    pub user: User,
    #[sqlx(flatten)]
    pub methods: SignInMethods,
    pub disabled_at: Option<i64>,
}

pub async fn list(db: impl SqliteExecutor<'_>) -> sqlx::Result<Vec<Member>> {
    sqlx::query_as(
        "SELECT id, email, name, role, disabled_at,
                password_hash IS NOT NULL AS has_password, google_sub IS NOT NULL AS has_google
         FROM users ORDER BY id",
    )
    .fetch_all(db)
    .await
}

/// All that a member can learn about another one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, sqlx::FromRow)]
pub struct Person {
    pub id: String,
    pub name: String,
}

pub async fn active_people(db: impl SqliteExecutor<'_>) -> sqlx::Result<Vec<Person>> {
    sqlx::query_as("SELECT id, name FROM users WHERE disabled_at IS NULL ORDER BY id")
        .fetch_all(db)
        .await
}

pub async fn find_active(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<Option<User>> {
    sqlx::query_as("SELECT id, email, name, role FROM users WHERE id = ? AND disabled_at IS NULL")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn is_active(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND disabled_at IS NULL)")
        .bind(id)
        .fetch_one(db)
        .await
}

/// The IANA name of the user's time zone, if he has set one.
pub async fn timezone(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT timezone FROM users WHERE id = ?")
        .bind(id)
        .fetch_one(db)
        .await
}

pub async fn set_timezone(
    db: impl SqliteExecutor<'_>,
    id: &str,
    timezone: &str,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE users SET timezone = ? WHERE id = ?")
        .bind(timezone)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Takes the user out of all the drawers that others have shared with him. Their versions grow, so that
/// an owner who has read the old list cannot bring him back with it. The last change stays that of the
/// owner: the admin who disables the user may not know about these drawers.
pub async fn leave_drawers(db: &mut SqliteConnection, id: &str) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE drawers SET version = version + 1
         WHERE id IN (SELECT drawer_id FROM drawer_members WHERE user_id = ?)",
    )
    .bind(id)
    .execute(&mut *db)
    .await?;
    sqlx::query("DELETE FROM drawer_members WHERE user_id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn any_active_admin(db: impl SqliteExecutor<'_>) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE role = 'admin' AND disabled_at IS NULL)",
    )
    .fetch_one(db)
    .await
}

/// `false` if there is no such user, here and below.
pub async fn set_role(db: impl SqliteExecutor<'_>, id: &str, role: Role) -> sqlx::Result<bool> {
    let changed = sqlx::query("UPDATE users SET role = ? WHERE id = ?")
        .bind(role)
        .bind(id)
        .execute(db)
        .await?;
    Ok(changed.rows_affected() == 1)
}

pub async fn disable(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<bool> {
    let changed =
        sqlx::query("UPDATE users SET disabled_at = coalesce(disabled_at, ?) WHERE id = ?")
            .bind(now())
            .bind(id)
            .execute(db)
            .await?;
    Ok(changed.rows_affected() == 1)
}

pub async fn enable(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<bool> {
    let changed = sqlx::query("UPDATE users SET disabled_at = NULL WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(changed.rows_affected() == 1)
}
