//! Which app is told, about what and where.

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Map, Value, json};
use sqlx::{SqliteConnection, SqlitePool};
use url::Url;
use uuid::Uuid;

use super::{
    Error, ITEM_CREATED, Result, access,
    filter::Filter,
    message::{Recipient, iso_moment},
    signing::SigningKey,
    verification,
};
use crate::{
    db::begin_write,
    outbound::webhook::Post,
    repo::event_subscriptions::{self, NewSubscription},
    secret::token_hash,
};

/// For each user.
pub const MAX_ACTIVE: i64 = 20;
const MAX_URL: usize = 2048;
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
}

/// What a subscription is about. With its user it is always the same subscription.
pub struct Target<'a> {
    pub event: &'a str,
    pub arguments: &'a Map<String, Value>,
    pub url: &'a str,
}

pub struct Granted {
    pub id: String,
    pub refresh_before: String,
}

struct Checked {
    id: String,
    url: Url,
    /// In their canonical form.
    arguments: String,
}

impl Target<'_> {
    fn check(&self, user_id: &str) -> Result<Checked> {
        if self.event != ITEM_CREATED {
            return Err(Error::UnknownEvent);
        }
        let filter = Filter::parse(self.arguments).ok_or(Error::Invalid(
            "The arguments do not match the inputSchema of the event.",
        ))?;
        let url = callback(self.url).ok_or(Error::Invalid(
            "delivery.url must be an https address on port 443, without credentials or a fragment, \
             of at most 2048 characters.",
        ))?;
        let arguments = filter.canonical();
        let identity = json!([user_id, url.as_str(), self.event, arguments]).to_string();
        let id = BASE64_URL_SAFE_NO_PAD.encode(token_hash(&identity));
        Ok(Checked {
            id: format!("sub_{id}"),
            url,
            arguments,
        })
    }
}

fn callback(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    let valid = url.scheme() == "https"
        // The parser leaves out the default one.
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && raw.len().max(url.as_str().len()) <= MAX_URL;
    valid.then_some(url)
}

/// In seconds, never more than what is asked unless that is less than the minimum.
fn lifetime(ttl_ms: Option<f64>) -> i64 {
    let asked = ttl_ms.unwrap_or(f64::INFINITY) / 1000.0;
    asked.clamp(MIN_LIFETIME as f64, MAX_LIFETIME as f64) as i64
}

/// Creates the subscription or refreshes it. Without `ttl_ms` it lasts as long as possible.
pub async fn subscribe(
    db: &SqlitePool,
    post: &Post,
    app: &App<'_>,
    target: &Target<'_>,
    secret: &str,
    ttl_ms: Option<f64>,
    now: i64,
) -> Result<Granted> {
    let Checked { id, url, arguments } = target.check(app.user_id)?;
    let key = SigningKey::parse(secret).ok_or(Error::Invalid(
        "delivery.secret must be whsec_ followed by 24 to 64 bytes in base64.",
    ))?;
    // Checked here too, so that a subscription that would be refused sends nothing.
    let mut tx = begin_write(db).await?;
    make_room(&mut tx, app.user_id, &id, now).await?;
    let verified = event_subscriptions::verified_at(&mut *tx, app.user_id, url.as_str()).await?;
    tx.commit().await?;

    let verified_at = match verified.filter(|at| now - at < VERIFIED_FOR) {
        Some(at) => at,
        None => {
            let recipient = Recipient {
                subscription_id: id.clone(),
                url: url.clone(),
                keys: vec![key],
            };
            verification::verify(post, recipient, now).await?;
            now
        }
    };

    let mut tx = begin_write(db).await?;
    // The address can answer slowly, and the app may have lost its access in the meantime.
    if !access::may_receive(&mut *tx, app.grant_id, now).await? {
        return Err(Error::Forbidden);
    }
    make_room(&mut tx, app.user_id, &id, now).await?;
    let expires_at = now + lifetime(ttl_ms);
    let row = NewSubscription {
        id: &id,
        user_id: app.user_id,
        grant_id: app.grant_id,
        url: url.as_str(),
        arguments: &arguments,
        secret,
        old_secret_until: now + ROTATION,
        verified_at,
        after_item: &Uuid::now_v7().to_string(),
        expires_at,
        now,
    };
    event_subscriptions::save(&mut *tx, &row).await?;
    tx.commit().await?;
    Ok(Granted {
        id,
        refresh_before: iso_moment(expires_at),
    })
}

/// Refuses if the user has too many without `id`. Those that have ended do not count.
async fn make_room(tx: &mut SqliteConnection, user_id: &str, id: &str, now: i64) -> Result<()> {
    event_subscriptions::delete_ended(&mut *tx, now).await?;
    match event_subscriptions::count_others(tx, user_id, id).await? {
        MAX_ACTIVE.. => Err(Error::TooMany(MAX_ACTIVE)),
        _ => Ok(()),
    }
}

/// Does nothing if the user has no such subscription.
pub async fn unsubscribe(db: &SqlitePool, user_id: &str, target: &Target<'_>) -> Result<()> {
    let Checked { id, .. } = target.check(user_id)?;
    Ok(event_subscriptions::delete(db, &id).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifetime_is_always_within_the_limits() {
        for (asked, granted) in [
            (None, MAX_LIFETIME),
            (Some(f64::MAX), MAX_LIFETIME),
            (Some(u64::MAX as f64), MAX_LIFETIME),
            (Some(3_600_999.0), 3600),
            (Some(1.0), MIN_LIFETIME),
            (Some(0.0), MIN_LIFETIME),
            (Some(f64::MIN), MIN_LIFETIME),
        ] {
            assert_eq!(lifetime(asked), granted, "{asked:?}");
        }
    }

    #[test]
    fn only_plain_https_addresses_are_called() {
        for valid in ["https://app.example/hook?a=1", "https://app.example:443/"] {
            assert!(callback(valid).is_some(), "{valid}");
        }
        let long = format!("https://app.example/{}", "x".repeat(MAX_URL));
        // Each character becomes nine.
        let grows = format!("https://app.example/{}", "€".repeat(MAX_URL / 4));
        for invalid in [
            "",
            "app.example/hook",
            "http://app.example/hook",
            "https://app.example:8443/hook",
            "https://ana@app.example/hook",
            "https://:x@app.example/hook",
            "https://app.example/hook#",
            &long,
            &grows,
        ] {
            assert!(callback(invalid).is_none(), "{invalid}");
        }
    }
}
