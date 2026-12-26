//! Users as the admins manage them.

use sqlx::SqliteExecutor;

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
