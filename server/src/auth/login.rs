use sqlx::SqlitePool;

use super::{
    input, password,
    rate_limit::{self, Reservation},
    session,
};
use crate::{db::begin_write, repo::users, secret::Secret};

pub enum Outcome {
    /// Carries the token of the new session.
    SignedIn(Secret),
    /// Deliberately without a reason.
    Refused,
    Limited {
        retry_after: i64,
    },
}

/// `session` is the one the browser has now; signing in replaces it.
pub async fn login(
    db: &SqlitePool,
    email: &str,
    password: &Secret,
    ip: &str,
    session: Option<&str>,
) -> anyhow::Result<Outcome> {
    // No account can have an invalid email, so refusing it early reveals nothing.
    let Ok(email) = input::email(email) else {
        return Ok(Outcome::Refused);
    };
    let attempt_id = match rate_limit::reserve(db, &email, ip).await? {
        Reservation::Made(id) => id,
        Reservation::Limited { retry_after } => return Ok(Outcome::Limited { retry_after }),
    };

    let account = users::find_password(db, &email).await?;
    let stored_hash = account.as_ref().map(|(_, hash)| hash.as_str());
    let verified = password::verify(password.expose(), stored_hash).await?;
    let Some((user_id, password_hash)) = account.filter(|_| verified) else {
        return Ok(Outcome::Refused);
    };
    let mut tx = begin_write(db).await?;
    let created = session::create_in(&mut tx, &user_id, Some(&password_hash), session).await?;
    let Some(token) = created else {
        return Ok(Outcome::Refused);
    };
    rate_limit::forgive(&mut tx, &email, ip, attempt_id).await?;
    tx.commit().await?;
    Ok(Outcome::SignedIn(token))
}
