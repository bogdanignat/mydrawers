use sqlx::SqlitePool;

use crate::{
    auth::{
        bearer::{ConnectedApp, Identity},
        credential::Credential,
        mcp_token::LAST_USED_PRECISION,
        scopes::Scopes,
    },
    db::now,
    repo::{oauth_grants, oauth_tokens},
    secret::token_hash,
};

pub const PREFIX: &str = "mda_";

/// Who is behind an access token. Refuses expired tokens, revoked grants and disabled users.
pub async fn authenticate(db: &SqlitePool, token: &str) -> sqlx::Result<Option<Identity>> {
    let Some(active) = oauth_tokens::find_access(db, token_hash(token)).await? else {
        return Ok(None);
    };
    let Some(scopes) = Scopes::parse(&active.scopes) else {
        return Ok(None);
    };
    let now = now();
    let stale_at = now - LAST_USED_PRECISION;
    // The update checks this again; here it avoids waiting for the write lock on every request.
    if active.last_used_at.is_none_or(|at| at <= stale_at)
        && let Err(error) = oauth_grants::set_last_used(db, &active.grant_id, now, stale_at).await
    {
        tracing::warn!(%error, "could not record the use of a connected app");
    }
    Ok(Some(Identity {
        user: active.user,
        scopes,
        label: active.client_name,
        credential: Credential::Grant(active.grant_id.clone()),
        app: Some(ConnectedApp {
            grant_id: active.grant_id,
            client_id: active.client_id,
        }),
    }))
}
