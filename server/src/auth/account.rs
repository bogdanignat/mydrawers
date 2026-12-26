//! What users change on their own account.

use sqlx::SqlitePool;

use super::{
    input, password,
    rate_limit::{self, Reservation},
};
use crate::{
    db,
    repo::{
        sessions,
        users::{self, User},
    },
    secret::{Secret, token_hash},
};

pub enum Outcome {
    Changed,
    Rejected(&'static str),
    Limited { retry_after: i64 },
}

/// Ends the user's sessions, except the one with the token `session`. Who signs in only with Google
/// has no `current` password, and sets the first one.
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
    let mut attempt = None;
    if stored_hash.is_some() {
        // The same limit as at sign-in: a stolen session must not help to guess the password.
        match rate_limit::reserve(db, &user.email, ip).await? {
            Reservation::Made(id) => attempt = Some(id),
            Reservation::Limited { retry_after } => return Ok(Outcome::Limited { retry_after }),
        }
        if !password::verify(current, stored_hash.as_deref()).await? {
            return Ok(Outcome::Rejected("The current password is wrong."));
        }
    }
    let new_hash = password::hash(new.expose()).await?;

    let mut tx = db::begin_write(db).await?;
    if !users::replace_password(&mut *tx, &user.id, stored_hash.as_deref(), &new_hash).await? {
        let error = "Your account has changed in the meantime. Please try again.";
        return Ok(Outcome::Rejected(error));
    }
    sessions::delete_others(&mut *tx, &user.id, token_hash(session)).await?;
    if let Some(attempt) = attempt {
        rate_limit::forgive(&mut tx, &user.email, ip, attempt).await?;
    }
    tx.commit().await?;
    Ok(Outcome::Changed)
}
