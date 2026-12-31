//! Which app is told, about what and where.

use sqlx::{SqliteConnection, SqlitePool};
use uuid::Uuid;

use super::{
    Error, Result, access,
    message::{Recipient, iso_moment},
    signing::SigningKey,
    target::{Checked, Target},
    verification,
};
use crate::{
    auth::rate_limit::{self, Reservation},
    config::Module,
    db::begin_write,
    outbound::webhook::Post,
    repo::event_subscriptions::{self, NewSubscription},
    tasks::inbox::{self, Kind},
};

/// For each user.
pub const MAX_ACTIVE: i64 = 20;
const MIN_LIFETIME: i64 = 10 * 60;
const MAX_LIFETIME: i64 = 30 * 24 * 60 * 60;
/// How long an address that was verified is not asked again by the same user.
const VERIFIED_FOR: i64 = 24 * 60 * 60;
/// How long the previous secret still signs.
const ROTATION: i64 = 10 * 60;

/// A connected app and its user.
pub struct App<'a> {
    pub user_id: &'a str,
    pub grant_id: &'a str,
    pub client_id: &'a str,
    /// Those that are enabled.
    pub modules: &'a [Module],
}

pub struct Granted {
    pub id: String,
    pub refresh_before: String,
}

/// In seconds, never more than what is asked unless that is less than the minimum.
fn lifetime(ttl_ms: Option<f64>) -> i64 {
    let asked = ttl_ms.unwrap_or(f64::INFINITY) / 1000.0;
    asked.clamp(MIN_LIFETIME as f64, MAX_LIFETIME as f64) as i64
}

/// Creates the subscription or refreshes it. Without `ttl_ms` it lasts as long as possible.
///
/// The one that it replaces (`Checked::replaces`) is deleted with its deliveries, also those that wait
/// to be sent again. The new one tells only what comes after it, so the app finds the items of those
/// deliveries only in the inbox, where they stay until they are confirmed.
pub async fn subscribe(
    db: &SqlitePool,
    post: &Post,
    app: &App<'_>,
    target: &Target<'_>,
    secret: &str,
    ttl_ms: Option<f64>,
    clock: impl Fn() -> i64,
) -> Result<Granted> {
    let checked = target.check(app)?;
    let Checked { id, url, .. } = &checked;
    let key = SigningKey::parse(secret).ok_or(Error::Invalid(
        "delivery.secret must be whsec_ followed by 24 to 64 bytes in base64.",
    ))?;
    // Checked here too, so that a subscription that would be refused sends nothing.
    let mut tx = begin_write(db).await?;
    let now = clock();
    make_room(&mut tx, app.user_id, &checked, now).await?;
    let verified = event_subscriptions::verified_at(&mut *tx, app.user_id, url.as_str()).await?;
    tx.commit().await?;

    let verified = verified.filter(|at| now - at < VERIFIED_FOR);
    if verified.is_none() {
        let reservation = rate_limit::reserve_verification(db, app.user_id).await?;
        if let Reservation::Limited { .. } = reservation {
            return Err(Error::Callback("rate_limited"));
        }
        let recipient = Recipient {
            subscription_id: id.clone(),
            url: url.clone(),
            keys: vec![key],
        };
        verification::verify(post, recipient, now).await?;
    }

    let mut tx = begin_write(db).await?;
    // The address can answer slowly: the subscription starts only now, and the app may have lost its
    // access in the meantime.
    let now = clock();
    let allowed = allowed_kinds(&mut tx, app, now).await?;
    if !allowed.into_iter().any(|kind| checked.filter.accepts(kind)) {
        return Err(Error::Forbidden);
    }
    make_room(&mut tx, app.user_id, &checked, now).await?;
    // The reminders until now come before `after_item`, as if someone had just read the inbox.
    let collected = inbox::add_reminders(&mut tx, Some(app.user_id), app.modules, now).await;
    collected.map_err(anyhow::Error::from)?;
    let expires_at = now + lifetime(ttl_ms);
    let row = NewSubscription {
        id,
        user_id: app.user_id,
        grant_id: app.grant_id,
        url: url.as_str(),
        arguments: &checked.filter.canonical(),
        secret,
        old_secret_until: now + ROTATION,
        verified_at: verified.unwrap_or(now),
        after_item: &Uuid::now_v7().to_string(),
        expires_at,
        now,
    };
    event_subscriptions::save(&mut *tx, &row).await?;
    if let Some(old) = &checked.replaces {
        event_subscriptions::delete(&mut *tx, old).await?;
    }
    tx.commit().await?;
    Ok(Granted {
        id: checked.id,
        refresh_before: iso_moment(expires_at),
    })
}

/// Read again each time, because the app can lose its access while it waits.
async fn allowed_kinds(
    tx: &mut SqliteConnection,
    app: &App<'_>,
    now: i64,
) -> sqlx::Result<Vec<Kind>> {
    access::allowed_kinds(tx, app.user_id, app.grant_id, app.modules, now).await
}

/// Refuses if the user has too many without this one and the one that it replaces. Those that have
/// ended do not count.
async fn make_room(
    tx: &mut SqliteConnection,
    user_id: &str,
    new: &Checked,
    now: i64,
) -> Result<()> {
    event_subscriptions::delete_ended(&mut *tx, now).await?;
    let mut others = event_subscriptions::count_others(&mut *tx, user_id, &new.id).await?;
    if let Some(old) = &new.replaces {
        let old = event_subscriptions::find_active(tx, old, now).await?;
        others -= i64::from(old.is_some());
    }
    match others {
        MAX_ACTIVE.. => Err(Error::TooMany(MAX_ACTIVE)),
        _ => Ok(()),
    }
}

/// Does nothing if the app has no such subscription.
pub async fn unsubscribe(
    db: &SqlitePool,
    app: &App<'_>,
    target: &Target<'_>,
    clock: impl Fn() -> i64,
) -> Result<()> {
    let Checked { id, replaces, .. } = target.check(app)?;
    let mut tx = begin_write(db).await?;
    if allowed_kinds(&mut tx, app, clock()).await?.is_empty() {
        return Err(Error::Forbidden);
    }
    for id in [Some(id), replaces].into_iter().flatten() {
        event_subscriptions::delete(&mut *tx, &id).await?;
    }
    Ok(tx.commit().await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifetime_is_always_within_the_limits() {
        for (asked, granted) in [
            (None, MAX_LIFETIME),
            (Some(f64::MAX), MAX_LIFETIME),
            (Some(3_600_999.0), 3600),
            (Some(f64::MIN), MIN_LIFETIME),
        ] {
            assert_eq!(lifetime(asked), granted, "{asked:?}");
        }
    }
}
