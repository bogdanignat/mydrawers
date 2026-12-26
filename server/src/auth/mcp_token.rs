use sqlx::SqlitePool;

use super::scopes::Scopes;
use crate::{
    db::now,
    repo::{
        mcp_tokens::{self, NewToken, TokenInfo},
        users::User,
    },
    secret::{Secret, token_hash},
};

const PREFIX: &str = "mdr_";
/// `PREFIX` and six more characters.
const SHOWN_LENGTH: usize = 10;
/// Keeps a busy client from causing a database write on every request.
const LAST_USED_PRECISION: i64 = 60 * 60;

/// Returns the row's id and the token, which cannot be shown again later.
pub async fn create(
    db: &SqlitePool,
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

pub async fn list(db: &SqlitePool, user_id: &str) -> sqlx::Result<Vec<TokenInfo>> {
    mcp_tokens::list(db, user_id).await
}

/// `false` if the user has no such token or it is already revoked.
pub async fn revoke(db: &SqlitePool, user_id: &str, id: &str) -> sqlx::Result<bool> {
    mcp_tokens::revoke(db, user_id, id).await
}

/// Refuses revoked and expired tokens, and those of disabled users.
pub async fn authenticate(db: &SqlitePool, token: &str) -> sqlx::Result<Option<(User, Scopes)>> {
    let Some(active) = mcp_tokens::find_active(db, token_hash(token)).await? else {
        return Ok(None);
    };
    let Some(scopes) = Scopes::parse(&active.scopes) else {
        return Ok(None);
    };
    let now = now();
    if active
        .last_used_at
        .is_none_or(|at| at <= now - LAST_USED_PRECISION)
    {
        mcp_tokens::set_last_used(db, &active.token_id, now).await?;
    }
    Ok(Some((active.user, scopes)))
}
