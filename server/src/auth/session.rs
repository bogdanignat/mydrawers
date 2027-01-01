use axum::http::{HeaderMap, HeaderName};
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

use super::cookie;
use crate::{
    config::Config,
    db::{self, now},
    repo::{sessions, users::User},
    secret::{Secret, token_hash},
};

const COOKIE: &str = "mydrawers_session";
const LIFETIME: i64 = 30 * 24 * 60 * 60;
const RECENT: i64 = 15 * 60;

/// For the user, when `is_recent` refuses.
pub const SIGN_IN_AGAIN: &str = "For your safety, this needs a recent sign-in. Sign out, sign in again \
    and make this change within 15 minutes.";

/// Returns `None` if the user was disabled, or `verified_password_hash` was replaced, in the meantime.
/// Pass `None` as the hash only when the user proved their identity without a password.
pub async fn create(
    db: &SqlitePool,
    user_id: &str,
    verified_password_hash: Option<&str>,
) -> anyhow::Result<Option<Secret>> {
    let mut tx = db::begin_write(db).await?;
    let token = create_in(&mut tx, user_id, verified_password_hash, None).await?;
    tx.commit().await?;
    Ok(token)
}

/// Like `create`, inside the caller's write transaction. `replaced` is the session that the browser had
/// until now; it ends only if the new one is created.
pub async fn create_in(
    tx: &mut SqliteConnection,
    user_id: &str,
    verified_password_hash: Option<&str>,
    replaced: Option<&str>,
) -> anyhow::Result<Option<Secret>> {
    let token = Secret::random("")?;
    let hash = token_hash(token.expose());
    sessions::delete_expired(&mut *tx).await?;
    if !sessions::insert(&mut *tx, hash, user_id, verified_password_hash, LIFETIME).await? {
        return Ok(None);
    }
    if let Some(replaced) = replaced {
        sessions::delete(tx, token_hash(replaced)).await?;
    }
    Ok(Some(token))
}

pub async fn find_user(db: impl SqliteExecutor<'_>, token: &str) -> sqlx::Result<Option<User>> {
    sessions::find_user(db, token_hash(token)).await
}

/// Whether the browser is still signed in as this user. For write transactions and after a long wait: the
/// session may have ended since the request was let in.
pub async fn is_still(
    tx: &mut SqliteConnection,
    session: Option<&str>,
    user_id: &str,
) -> sqlx::Result<bool> {
    let user = match session {
        Some(token) => find_user(tx, token).await?,
        None => None,
    };
    Ok(user.is_some_and(|user| user.id == user_id))
}

/// Whether the user signed in shortly before. A new way of signing in needs it, so that an old session
/// in the wrong hands cannot become lasting access.
pub async fn is_recent(db: impl SqliteExecutor<'_>, token: &str) -> sqlx::Result<bool> {
    sessions::is_newer(db, token_hash(token), now() - RECENT).await
}

pub async fn delete(db: &SqlitePool, token: &str) -> sqlx::Result<()> {
    sessions::delete(db, token_hash(token)).await
}

pub fn cookie(config: &Config, token: &Secret) -> [(HeaderName, String); 1] {
    [cookie::set(config, COOKIE, token.expose(), LIFETIME)]
}

pub fn expired_cookie(config: &Config) -> [(HeaderName, String); 1] {
    [cookie::set(config, COOKIE, "", 0)]
}

pub fn token_from_cookie<'a>(config: &Config, headers: &'a HeaderMap) -> Option<&'a str> {
    cookie::get(config, headers, COOKIE)
}
