use axum::http::{HeaderMap, HeaderName, header::COOKIE, header::SET_COOKIE};
use sqlx::{SqliteConnection, SqlitePool};

use crate::{
    config::Config,
    db,
    repo::{sessions, users::User},
    secret::{Secret, token_hash},
};

const LIFETIME: i64 = 30 * 24 * 60 * 60;

/// Returns `None` if the user was disabled, or `verified_password_hash` was replaced, in the meantime.
/// Pass `None` as the hash only when the user proved their identity without a password.
pub async fn create(
    db: &SqlitePool,
    user_id: &str,
    verified_password_hash: Option<&str>,
) -> anyhow::Result<Option<Secret>> {
    let mut tx = db::begin_write(db).await?;
    let token = create_in(&mut tx, user_id, verified_password_hash).await?;
    tx.commit().await?;
    Ok(token)
}

/// Like `create`, inside the caller's write transaction.
pub async fn create_in(
    tx: &mut SqliteConnection,
    user_id: &str,
    verified_password_hash: Option<&str>,
) -> anyhow::Result<Option<Secret>> {
    let token = Secret::random("")?;
    let hash = token_hash(token.expose());
    sessions::delete_expired(&mut *tx).await?;
    let created = sessions::insert(tx, hash, user_id, verified_password_hash, LIFETIME).await?;
    Ok(created.then_some(token))
}

pub async fn find_user(db: &SqlitePool, token: &str) -> sqlx::Result<Option<User>> {
    sessions::find_user(db, token_hash(token)).await
}

pub async fn delete(db: &SqlitePool, token: &str) -> sqlx::Result<()> {
    sessions::delete(db, token_hash(token)).await
}

pub fn cookie(config: &Config, token: &Secret) -> [(HeaderName, String); 1] {
    set_cookie(config, token.expose(), LIFETIME)
}

pub fn expired_cookie(config: &Config) -> [(HeaderName, String); 1] {
    set_cookie(config, "", 0)
}

pub fn token_from_cookie<'a>(config: &Config, headers: &'a HeaderMap) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(name, _)| *name == cookie_name(config))
        .map(|(_, token)| token)
}

fn set_cookie(config: &Config, value: &str, max_age: i64) -> [(HeaderName, String); 1] {
    let name = cookie_name(config);
    let secure = if config.is_https() { "; Secure" } else { "" };
    let cookie =
        format!("{name}={value}; Max-Age={max_age}; Path=/; HttpOnly; SameSite=Lax{secure}");
    [(SET_COOKIE, cookie)]
}

/// Browsers accept the `__Host-` prefix only on a `Secure` cookie, so plain http needs another name.
fn cookie_name(config: &Config) -> &'static str {
    match config.is_https() {
        true => "__Host-mydrawers_session",
        false => "mydrawers_session",
    }
}
