//! Which user a Google account belongs to. The email alone never decides it: this app does not
//! verify the emails of its users.

use sqlx::{SqliteConnection, SqlitePool};

use super::provider::Identity;
use crate::{
    auth::session,
    db,
    repo::{
        invites::{self, Invite},
        oauth_states::OauthState,
        users,
    },
    secret::Secret,
};

pub enum Outcome {
    /// Carries the token of the new session.
    SignedIn(Secret),
    Linked,
    /// Deliberately without a reason.
    Refused,
    /// The invitation is valid, and its page already shows the email it is for.
    NotInvitedEmail,
    LinkRefused,
}

/// `session` is the one the browser has now, needed only for linking.
pub async fn enter(
    db: &SqlitePool,
    started: &OauthState,
    google: &Identity,
    session: Option<&str>,
) -> anyhow::Result<Outcome> {
    let mut tx = db::begin_write(db).await?;
    if let Some(user_id) = &started.link_user_id {
        let current = match session {
            Some(token) => session::find_user(&mut *tx, token).await?,
            None => None,
        };
        let same_user = current.is_some_and(|user| user.id == *user_id);
        if !same_user || !users::link_google(&mut *tx, user_id, &google.sub).await? {
            return Ok(Outcome::LinkRefused);
        }
        tx.commit().await?;
        return Ok(Outcome::Linked);
    }

    let user_id = match users::find_by_google_sub(&mut *tx, &google.sub).await? {
        Some(id) => id,
        None => match accept_invite(&mut tx, started, google).await? {
            Ok(id) => id,
            Err(refusal) => return Ok(refusal),
        },
    };
    // Refuses disabled users.
    let Some(token) = session::create_in(&mut tx, &user_id, None).await? else {
        return Ok(Outcome::Refused);
    };
    tx.commit().await?;
    Ok(Outcome::SignedIn(token))
}

/// Returns the new user's id. After a refusal the caller must not commit.
async fn accept_invite(
    tx: &mut SqliteConnection,
    started: &OauthState,
    google: &Identity,
) -> sqlx::Result<Result<String, Outcome>> {
    let Some(invite_id) = &started.invite_id else {
        return Ok(Err(Outcome::Refused));
    };
    let Some(Invite { email, role, .. }) = invites::accept(&mut *tx, invite_id).await? else {
        return Ok(Err(Outcome::Refused));
    };
    if email != google.email {
        return Ok(Err(Outcome::NotInvitedEmail));
    }
    let google_sub = Some(google.sub.as_str());
    users::insert(tx, &email, &google.name, role, None, google_sub)
        .await
        .map(Ok)
}

/// `false` if the user has no password, so Google is their only way in.
pub async fn unlink(db: &SqlitePool, user_id: &str) -> sqlx::Result<bool> {
    users::unlink_google(db, user_id).await
}
