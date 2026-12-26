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

/// Returns the token, which cannot be shown again later, or an error to show to the admin.
/// Replaces the open invitation of the same email.
pub async fn create(
    db: &SqlitePool,
    AdminUser(admin): &AdminUser,
    email: &str,
    role: Role,
) -> anyhow::Result<Result<Secret, &'static str>> {
    let email = match input::email(email) {
        Ok(email) => email,
        Err(error) => return Ok(Err(error)),
    };
    let token = Secret::random("")?;
    let hash = token_hash(token.expose());
    let mut tx = db::begin_write(db).await?;
    // They may have been disabled or demoted since the request was let in.
    if !users::is_active_admin(&mut *tx, &admin.id).await? {
        return Ok(Err("Only an active admin can invite people."));
    }
    if users::email_exists(&mut *tx, &email).await? {
        return Ok(Err("There is already an account with this email."));
    }
    invites::revoke_for_email(&mut *tx, &email).await?;
    invites::insert(&mut *tx, &email, role, hash, &admin.id, LIFETIME).await?;
    tx.commit().await?;
    Ok(Ok(token))
}

pub async fn list(db: &SqlitePool) -> sqlx::Result<Vec<InviteInfo>> {
    invites::list(db).await
}

/// `false` if there is no such invitation, it is already accepted or revoked, or the admin is no
/// longer an active one.
pub async fn revoke(db: &SqlitePool, AdminUser(admin): &AdminUser, id: &str) -> sqlx::Result<bool> {
    let mut tx = db::begin_write(db).await?;
    let revoked =
        users::is_active_admin(&mut *tx, &admin.id).await? && invites::revoke(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(revoked)
}

pub async fn find_valid(db: &SqlitePool, token: &str) -> sqlx::Result<Option<Invite>> {
    invites::find_valid(db, token_hash(token)).await
}

pub async fn accept_with_password(
    db: &SqlitePool,
    token: &str,
    name: &str,
    password: &Secret,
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
    let session = session::create_in(&mut tx, &user_id, Some(&hash))
        .await?
        .context("the new user cannot sign in")?;
    tx.commit().await?;
    Ok(Acceptance::SignedIn(session))
}
