//! What the app remembers between sending the browser to Google and its return.

use axum::http::HeaderName;
use sqlx::SqlitePool;

use super::provider::Provider;
use crate::{
    auth::cookie,
    config::Config,
    db::{self, now},
    repo::oauth_states::{self, OauthState},
    secret::{Secret, token_hash},
};

/// Ties the sign-in to the browser that started it.
pub const COOKIE: &str = "mydrawers_google";
const LIFETIME: i64 = 10 * 60;

pub struct Purpose<'a> {
    /// Already checked with `safe_next`.
    pub redirect_to: &'a str,
    pub invite_id: Option<String>,
    /// The signed-in user who wants to add this way of signing in.
    pub link_user_id: Option<String>,
}

/// Returns Google's address and the cookie to set. `browser` is the cookie that the browser has now:
/// it is kept, so sign-ins started in several tabs all work.
pub async fn start(
    db: &SqlitePool,
    config: &Config,
    provider: &Provider,
    browser: Option<&str>,
    purpose: Purpose<'_>,
) -> anyhow::Result<(String, (HeaderName, String))> {
    let browser = match browser.and_then(Secret::parse) {
        Some(browser) => browser,
        None => Secret::random("")?,
    };
    let [state, verifier, nonce] = [
        Secret::random("")?,
        Secret::random("")?,
        Secret::random("")?,
    ];
    // Only one account is right, and it may not be the one that Google would pick by itself.
    let choose_account = purpose.link_user_id.is_some() || purpose.invite_id.is_some();
    let url = provider
        .authorize_url(&state, &verifier, &nonce, choose_account)
        .await?;

    let row = OauthState {
        browser_hash: token_hash(browser.expose()),
        pkce_verifier: verifier.expose().to_owned(),
        nonce: nonce.expose().to_owned(),
        redirect_to: purpose.redirect_to.to_owned(),
        invite_id: purpose.invite_id,
        link_user_id: purpose.link_user_id,
        expires_at: now() + LIFETIME,
    };
    let mut tx = db::begin_write(db).await?;
    oauth_states::delete_expired(&mut *tx).await?;
    oauth_states::insert(&mut *tx, token_hash(state.expose()), &row).await?;
    tx.commit().await?;
    Ok((url, cookie::set(config, COOKIE, browser.expose(), LIFETIME)))
}

/// Uses up the state, whoever sends it. `None` if it is unknown, expired or from another browser.
pub async fn take(
    db: &SqlitePool,
    state: &Secret,
    browser: Option<&str>,
) -> sqlx::Result<Option<OauthState>> {
    let row = oauth_states::take(db, token_hash(state.expose())).await?;
    let same_browser =
        |row: &OauthState| browser.is_some_and(|browser| token_hash(browser) == row.browser_hash);
    Ok(row.filter(|row| row.expires_at > now() && same_browser(row)))
}
