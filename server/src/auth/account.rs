//! What users change on their own account.

use sqlx::SqlitePool;

use super::{
    input, password,
    rate_limit::{self, Reservation},
    session,
};
use crate::{
    db,
    repo::{
        mcp_tokens, oauth_grants, sessions,
        users::{self, User},
    },
    secret::{Secret, token_hash},
};

pub enum Outcome {
    Changed,
    Rejected(&'static str),
    Limited { retry_after: i64 },
}

/// Ends whatever else can act for the user: the sessions, except the one with the token `session`, the
/// personal tokens and the connected apps. A linked Google account stays. Who signs in only with Google
/// has no `current` password, and sets the first one shortly after signing in.
pub async fn change_password(
    db: &SqlitePool,
    user: &User,
    session: &str,
    ip: &str,
    current: &str,
    new: &Secret,
) -> anyhow::Result<Outcome> {
    if let Err(error) = input::new_password(new.expose()) {
        return Ok(Outcome::Rejected(error));
    }
    let stored_hash = users::password_hash(db, &user.id).await?;
    if stored_hash.is_none() && !session::is_recent(db, session).await? {
        return Ok(Outcome::Rejected(session::SIGN_IN_AGAIN));
    }
    // The same limit as at sign-in: a stolen session must not help to guess the password, nor keep the
    // server busy with hashing.
    let attempt = match rate_limit::reserve(db, &user.email, ip).await? {
        Reservation::Made(id) => id,
        Reservation::Limited { retry_after } => return Ok(Outcome::Limited { retry_after }),
    };
    if stored_hash.is_some() && !password::verify(current, stored_hash.as_deref()).await? {
        return Ok(Outcome::Rejected("The current password is wrong."));
    }
    let new_hash = password::hash(new.expose()).await?;

    let mut tx = db::begin_write(db).await?;
    if !session::is_still(&mut tx, Some(session), &user.id).await?
        || !users::replace_password(&mut *tx, &user.id, stored_hash.as_deref(), &new_hash).await?
    {
        let error = "Your account has changed in the meantime. Please try again.";
        return Ok(Outcome::Rejected(error));
    }
    sessions::delete_others(&mut *tx, &user.id, token_hash(session)).await?;
    mcp_tokens::revoke_all(&mut *tx, &user.id).await?;
    oauth_grants::revoke_all(&mut *tx, &user.id).await?;
    rate_limit::forgive(&mut tx, &user.email, ip, attempt).await?;
    tx.commit().await?;
    Ok(Outcome::Changed)
}
