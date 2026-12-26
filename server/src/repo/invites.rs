use sqlx::SqliteExecutor;
use uuid::Uuid;

use super::users::Role;
use crate::db::now;

/// The SQL condition for an invitation that can be accepted at the time `?1`. It is worth only as
/// much as the admin behind it: it stops working with them.
macro_rules! usable {
    () => {
        "accepted_at IS NULL AND revoked_at IS NULL AND expires_at > ?1
         AND invited_by IN (SELECT id FROM users WHERE role = 'admin' AND disabled_at IS NULL)"
    };
}

/// An invitation that can be accepted now.
#[derive(sqlx::FromRow)]
pub struct Invite {
    pub id: String,
    pub email: String,
    pub role: Role,
}

/// What admins see in the list; the hash is never read back.
#[derive(Debug, sqlx::FromRow)]
pub struct InviteInfo {
    pub id: String,
    pub email: String,
    pub role: Role,
    pub expires_at: i64,
    pub accepted_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub created_at: i64,
    /// Whether it can still be accepted.
    pub usable: bool,
}

pub async fn insert(
    db: impl SqliteExecutor<'_>,
    email: &str,
    role: Role,
    token_hash: Vec<u8>,
    invited_by: &str,
    lifetime: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO invites (id, email, role, token_hash, invited_by, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6 + ?7)",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(email)
    .bind(role)
    .bind(token_hash)
    .bind(invited_by)
    .bind(now())
    .bind(lifetime)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn list(db: impl SqliteExecutor<'_>) -> sqlx::Result<Vec<InviteInfo>> {
    sqlx::query_as(concat!(
        "SELECT id, email, role, expires_at, accepted_at, revoked_at, created_at, ",
        usable!(),
        " AS usable FROM invites ORDER BY id DESC",
    ))
    .bind(now())
    .fetch_all(db)
    .await
}

pub async fn find_valid(
    db: impl SqliteExecutor<'_>,
    token_hash: Vec<u8>,
) -> sqlx::Result<Option<Invite>> {
    sqlx::query_as(concat!(
        "SELECT id, email, role FROM invites WHERE token_hash = ?2 AND ",
        usable!(),
    ))
    .bind(now())
    .bind(token_hash)
    .fetch_optional(db)
    .await
}

/// Marks the invitation as used, under the same conditions as `find_valid`.
pub async fn accept(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<Option<Invite>> {
    sqlx::query_as(concat!(
        "UPDATE invites SET accepted_at = ?1 WHERE id = ?2 AND ",
        usable!(),
        " RETURNING id, email, role",
    ))
    .bind(now())
    .bind(id)
    .fetch_optional(db)
    .await
}

/// `false` if there is no such invitation or it is already accepted or revoked.
pub async fn revoke(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<bool> {
    let revoked = sqlx::query(
        "UPDATE invites SET revoked_at = ?
         WHERE id = ? AND accepted_at IS NULL AND revoked_at IS NULL",
    )
    .bind(now())
    .bind(id)
    .execute(db)
    .await?;
    Ok(revoked.rows_affected() == 1)
}

pub async fn revoke_for_email(db: impl SqliteExecutor<'_>, email: &str) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE invites SET revoked_at = ?
         WHERE email = ? AND accepted_at IS NULL AND revoked_at IS NULL",
    )
    .bind(now())
    .bind(email)
    .execute(db)
    .await?;
    Ok(())
}
