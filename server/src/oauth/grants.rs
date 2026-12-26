//! Connected apps: what users have allowed.

use sqlx::{SqliteConnection, SqlitePool};

use super::{authorize::Authorization, client::UNUSED_LIFETIME, redirect_uri};
use crate::{
    auth::{scopes::Scopes, session},
    db::{self, now},
    repo::{
        oauth_clients, oauth_codes,
        oauth_grants::{self, GrantInfo},
        oauth_tokens,
    },
    secret::{Secret, token_hash},
};

const CODE_LIFETIME: i64 = 60;

pub(super) enum Approval {
    /// Carries the code for the client.
    Granted(Secret),
    /// The session has ended in the meantime.
    SignedOut,
    /// The client is gone, or no longer has this redirect URI.
    ClientChanged,
}

/// Reading the client's document takes time, so the session and the client are checked again here.
pub(super) async fn approve(
    db: &SqlitePool,
    user_id: &str,
    session: Option<&str>,
    authorization: &Authorization,
    scopes: &Scopes,
) -> anyhow::Result<Approval> {
    let code = Secret::random("")?;
    let client = &authorization.client;
    let mut tx = db::begin_write(db).await?;
    let current = match session {
        Some(token) => session::find_user(&mut *tx, token).await?,
        None => None,
    };
    if current.is_none_or(|user| user.id != user_id) {
        return Ok(Approval::SignedOut);
    }
    oauth_clients::delete_unused(&mut *tx, now() - UNUSED_LIFETIME).await?;
    let current = oauth_clients::find(&mut *tx, &client.client_id).await?;
    if !current.is_some_and(|current| {
        redirect_uri::is_registered(&current.redirect_uris.0, &authorization.redirect_uri)
    }) {
        return Ok(Approval::ClientChanged);
    }
    oauth_clients::mark_used(&mut *tx, &client.client_id).await?;
    let scopes = scopes.to_string();
    let grant_id =
        oauth_grants::insert(&mut *tx, user_id, &client.client_id, &client.name, &scopes).await?;
    oauth_codes::insert(
        &mut *tx,
        token_hash(code.expose()),
        &grant_id,
        &authorization.redirect_uri,
        &authorization.code_challenge,
        CODE_LIFETIME,
    )
    .await?;
    delete_expired(&mut tx).await?;
    tx.commit().await?;
    Ok(Approval::Granted(code))
}

/// Part of every write that adds a code or a token.
pub(super) async fn delete_expired(tx: &mut SqliteConnection) -> sqlx::Result<()> {
    oauth_codes::delete_expired(&mut *tx).await?;
    oauth_tokens::delete_expired(&mut *tx).await?;
    oauth_grants::delete_dead(tx).await
}

/// The apps that can use the user's notes now.
pub async fn list_grants(db: &SqlitePool, user_id: &str) -> sqlx::Result<Vec<GrantInfo>> {
    oauth_grants::list(db, user_id).await
}

/// Disconnects the app at once. `false` if the user has no such grant or it is already revoked.
pub async fn revoke_grant(db: &SqlitePool, user_id: &str, id: &str) -> sqlx::Result<bool> {
    oauth_grants::revoke_of_user(db, user_id, id).await
}
