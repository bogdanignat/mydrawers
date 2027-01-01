//! The only way to get an account after the first admin.

use anyhow::Context;
use sqlx::SqlitePool;

use super::{extract::AdminUser, input, password, session};
use crate::{
    db,
    repo::{
        invites::{self, Invite, InviteInfo},
        users::{self, Role},
    },
    secret::{Secret, token_hash},
};

const LIFETIME: i64 = 7 * 24 * 60 * 60;

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The one who asks is no longer an active admin.
    NotAdmin,
    /// Carries the error to show in the form.
    Invalid(&'static str),
}

pub enum Acceptance {
    /// Carries the token of the new user's session.
    SignedIn(Secret),
    Rejected {
        email: String,
        error: &'static str,
    },
    /// Unknown, expired, revoked or already used; deliberately not said which.
    InvalidInvite,
}

/// Returns the token, which cannot be shown again later.
/// Replaces the open invitation of the same email.
pub async fn create(
    db: &SqlitePool,
    AdminUser(admin): &AdminUser,
    email: &str,
    role: Role,
) -> anyhow::Result<Result<Secret, Refusal>> {
    let token = Secret::random("")?;
    let hash = token_hash(token.expose());
    let mut tx = db::begin_write(db).await?;
    // They may have been disabled or demoted since the request was let in. Checked before the email:
    // the page with its error is only for admins.
    if !users::is_active_admin(&mut *tx, &admin.id).await? {
        return Ok(Err(Refusal::NotAdmin));
    }
    let email = match input::email(email) {
        Ok(email) => email,
        Err(error) => return Ok(Err(Refusal::Invalid(error))),
    };
    if users::email_exists(&mut *tx, &email).await? {
        let error = "There is already an account with this email.";
        return Ok(Err(Refusal::Invalid(error)));
    }
    invites::revoke_for_email(&mut *tx, &email).await?;
    invites::insert(&mut *tx, &email, role, hash, &admin.id, LIFETIME).await?;
    tx.commit().await?;
    Ok(Ok(token))
}

pub async fn list(db: &SqlitePool) -> sqlx::Result<Vec<InviteInfo>> {
    invites::list(db).await
}

/// `false` if there is no such invitation, or it is already accepted or revoked.
pub async fn revoke(
    db: &SqlitePool,
    AdminUser(admin): &AdminUser,
    id: &str,
) -> sqlx::Result<Result<bool, Refusal>> {
    let mut tx = db::begin_write(db).await?;
    if !users::is_active_admin(&mut *tx, &admin.id).await? {
        return Ok(Err(Refusal::NotAdmin));
    }
    let revoked = invites::revoke(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(Ok(revoked))
}

pub async fn find_valid(db: &SqlitePool, token: &str) -> sqlx::Result<Option<Invite>> {
    invites::find_valid(db, token_hash(token)).await
}

/// `session` is the one the browser has now; the new user's session replaces it.
pub async fn accept_with_password(
    db: &SqlitePool,
    token: &str,
    name: &str,
    password: &Secret,
    session: Option<&str>,
) -> anyhow::Result<Acceptance> {
    // Before anything expensive: strangers do not have the token.
    let Some(Invite { id, email, .. }) = find_valid(db, token).await? else {
        return Ok(Acceptance::InvalidInvite);
    };
    let checked = input::new_password(password.expose()).and_then(|()| input::name(name));
    let name = match checked {
        Ok(name) => name,
        Err(error) => return Ok(Acceptance::Rejected { email, error }),
    };
    let hash = password::hash(password.expose()).await?;

    let mut tx = db::begin_write(db).await?;
    // It may have been used or revoked in the meantime.
    let Some(invite) = invites::accept(&mut *tx, &id).await? else {
        return Ok(Acceptance::InvalidInvite);
    };
    let Invite { email, role, .. } = invite;
    let user_id = users::insert(&mut *tx, &email, &name, role, Some(&hash), None).await?;
    let token = session::create_in(&mut tx, &user_id, Some(&hash), session)
        .await?
        .context("the new user cannot sign in")?;
    tx.commit().await?;
    Ok(Acceptance::SignedIn(token))
}
