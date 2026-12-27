//! Codes and refresh tokens become new tokens. Whatever is refused after a secret was recognized is
//! still committed, so that the secret cannot be tried again.

use anyhow::Context;
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

use super::{
    access,
    error::{INVALID_GRANT, OauthError},
    grants,
};
use crate::{
    auth::scopes::Scopes,
    db::{self, now},
    repo::{
        oauth_clients, oauth_codes, oauth_grants,
        oauth_tokens::{self, TokenKind},
    },
    secret::{Secret, token_hash},
};

pub const ACCESS_LIFETIME: i64 = 60 * 60;
/// Counted again from every refresh.
const REFRESH_LIFETIME: i64 = 90 * 24 * 60 * 60;
/// How long an exchanged refresh token still works.
const RETRY_WINDOW: i64 = 30;

pub struct Tokens {
    pub access: Secret,
    pub refresh: Secret,
    /// Of the access token.
    pub scopes: Scopes,
}

/// `client_id` and `redirect_uri` are optional, but must be right if they are sent.
pub async fn redeem_code(
    db: &SqlitePool,
    code: &Secret,
    verifier: &Secret,
    client_id: Option<&str>,
    redirect_uri: Option<&str>,
) -> Result<Tokens, OauthError> {
    let hash = token_hash(code.expose());
    // Anyone can send anything here, so only a code that exists is worth the write lock.
    if oauth_codes::find(db, &hash).await?.is_none() {
        require_known(db, client_id).await?;
        return Err(INVALID_GRANT);
    }
    let mut tx = db::begin_write(db).await?;
    require_known(&mut *tx, client_id).await?;
    let Some(code) = oauth_codes::find(&mut *tx, &hash).await? else {
        return Err(INVALID_GRANT);
    };
    if code.used_at.is_some() {
        // Two parties have the code, and the first one may have been the wrong one.
        oauth_grants::revoke(&mut *tx, &code.grant_id).await?;
        tx.commit().await?;
        return Err(INVALID_GRANT);
    }
    oauth_codes::mark_used(&mut *tx, &hash).await?;
    let valid = client_id.is_none_or(|id| id == code.client_id)
        && redirect_uri.is_none_or(|uri| uri == code.redirect_uri)
        && proves(verifier.expose(), &code.code_challenge);
    let tokens = match valid {
        true => Some(issue(&mut tx, &code.grant_id, &code.scopes, None).await?),
        false => None,
    };
    tx.commit().await?;
    tokens.ok_or(INVALID_GRANT)
}

/// `scope` can only narrow the new access token; the grant and its refresh tokens keep theirs.
pub async fn refresh(
    db: &SqlitePool,
    token: &Secret,
    client_id: Option<&str>,
    scope: Option<&str>,
) -> Result<Tokens, OauthError> {
    let hash = token_hash(token.expose());
    // As for the codes.
    if oauth_tokens::find_refresh(db, &hash).await?.is_none() {
        require_known(db, client_id).await?;
        return Err(INVALID_GRANT);
    }
    let mut tx = db::begin_write(db).await?;
    require_known(&mut *tx, client_id).await?;
    let old = oauth_tokens::find_refresh(&mut *tx, &hash).await?;
    let Some(old) = old.filter(|old| client_id.is_none_or(|id| id == old.client_id)) else {
        return Err(INVALID_GRANT);
    };
    // Honest clients refresh in parallel, or repeat a request whose answer was lost. Within the
    // window each gets its own valid chain of tokens. The accepted risk: whoever steals a token and
    // uses it within the same window is not noticed.
    if old.rotated_at.is_some_and(|at| now() - at > RETRY_WINDOW) {
        oauth_grants::revoke(&mut *tx, &old.grant_id).await?;
        tx.commit().await?;
        return Err(INVALID_GRANT);
    }
    oauth_tokens::mark_rotated(&mut *tx, &hash).await?;
    let tokens = issue(&mut tx, &old.grant_id, &old.scopes, scope).await?;
    tx.commit().await?;
    Ok(tokens)
}

/// A client that this server does not know has to introduce itself again; `invalid_client` tells it.
async fn require_known(
    db: impl SqliteExecutor<'_>,
    client_id: Option<&str>,
) -> Result<(), OauthError> {
    match client_id {
        Some(id) if oauth_clients::find(db, id).await?.is_none() => {
            Err(OauthError::Refused("invalid_client"))
        }
        _ => Ok(()),
    }
}

/// PKCE with S256 (RFC 7636).
fn proves(verifier: &str, challenge: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte);
    (43..=128).contains(&verifier.len())
        && verifier.bytes().all(allowed)
        && BASE64_URL_SAFE_NO_PAD.encode(token_hash(verifier)) == challenge
}

async fn issue(
    tx: &mut SqliteConnection,
    grant_id: &str,
    granted: &str,
    wanted: Option<&str>,
) -> Result<Tokens, OauthError> {
    let scopes = narrow(granted, wanted).context("the grant has unknown scopes")?;
    let tokens = Tokens {
        access: Secret::random(access::PREFIX)?,
        refresh: Secret::random("mdf_")?,
        scopes,
    };
    for (token, kind, scopes, lifetime) in [
        (
            &tokens.access,
            TokenKind::Access,
            tokens.scopes.to_string(),
            ACCESS_LIFETIME,
        ),
        (
            &tokens.refresh,
            TokenKind::Refresh,
            granted.to_owned(),
            REFRESH_LIFETIME,
        ),
    ] {
        let hash = token_hash(token.expose());
        oauth_tokens::insert(&mut *tx, hash, grant_id, kind, &scopes, lifetime).await?;
    }
    grants::delete_expired(tx).await?;
    Ok(tokens)
}

/// Whatever a client asks for outside the grant is ignored: the response says what it got.
fn narrow(granted: &str, wanted: Option<&str>) -> Option<Scopes> {
    let granted = Scopes::parse(granted)?;
    let narrowed = granted.common(&Scopes::parse_known(wanted.unwrap_or_default()));
    Some(match narrowed.is_empty() {
        true => granted,
        false => narrowed,
    })
}
