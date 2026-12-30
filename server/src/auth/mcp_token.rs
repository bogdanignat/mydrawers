use sqlx::{SqliteExecutor, SqlitePool};

use super::{bearer::Identity, credential::Credential, scopes::Scopes, session};
use crate::{
    db::{self, now},
    repo::mcp_tokens::{self, NewToken, TokenInfo},
    secret::{Secret, token_hash},
};

const PREFIX: &str = "mdr_";
/// `PREFIX` and six more characters.
const SHOWN_LENGTH: usize = 10;
/// Keeps a busy client from causing a database write on every request.
pub const LAST_USED_PRECISION: i64 = 60 * 60;

/// Returns the row's id and the token, which cannot be shown again later.
pub async fn create(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    name: &str,
    scopes: &Scopes,
    expires_at: Option<i64>,
) -> anyhow::Result<(String, Secret)> {
    let token = Secret::random(PREFIX)?;
    let row = NewToken {
        user_id,
        name,
        token_prefix: &token.expose()[..SHOWN_LENGTH],
        token_hash: token_hash(token.expose()),
        scopes: scopes.to_string(),
        expires_at,
    };
    let id = mcp_tokens::insert(db, row).await?;
    Ok((id, token))
}

/// Like `create`, for a user in a browser. `None` if the session has ended in the meantime: a password
/// reset or a deactivation must not leave a new token behind.
pub async fn create_in_session(
    db: &SqlitePool,
    user_id: &str,
    session: Option<&str>,
    name: &str,
    scopes: &Scopes,
    expires_at: Option<i64>,
) -> anyhow::Result<Option<Secret>> {
    let mut tx = db::begin_write(db).await?;
    if !session::is_still(&mut tx, session, user_id).await? {
        return Ok(None);
    }
    let (_, token) = create(&mut *tx, user_id, name, scopes, expires_at).await?;
    tx.commit().await?;
    Ok(Some(token))
}

pub async fn list(db: &SqlitePool, user_id: &str) -> sqlx::Result<Vec<TokenInfo>> {
    mcp_tokens::list(db, user_id).await
}

/// `false` if the user has no such token or it is already revoked.
pub async fn revoke(db: &SqlitePool, user_id: &str, id: &str) -> sqlx::Result<bool> {
    mcp_tokens::revoke(db, user_id, id).await
}

/// Who is behind a personal token. Refuses revoked and expired tokens, and those of disabled users.
pub async fn authenticate(db: &SqlitePool, token: &str) -> sqlx::Result<Option<Identity>> {
    let Some(active) = mcp_tokens::find_active(db, token_hash(token)).await? else {
        return Ok(None);
    };
    let Some(scopes) = Scopes::parse(&active.scopes) else {
        return Ok(None);
    };
    let now = now();
    let stale_at = now - LAST_USED_PRECISION;
    // The update checks this again; here it avoids waiting for the write lock on every request.
    if active.last_used_at.is_none_or(|at| at <= stale_at)
        && let Err(error) = mcp_tokens::set_last_used(db, &active.token_id, now, stale_at).await
    {
        tracing::warn!(%error, "could not record the use of an MCP token");
    }
    Ok(Some(Identity {
        user: active.user,
        scopes,
        label: active.token_name,
        credential: Credential::Token(active.token_id),
        app: None,
    }))
}
