//! What is sent to the address of a subscription.

use chrono::{DateTime, SecondsFormat};
use serde_json::{Value, json};
use url::Url;

use super::{ITEM_CREATED, signing::SigningKey};
use crate::{
    outbound::{
        Failure,
        webhook::{Message, Posted},
    },
    repo::event_subscriptions::Subscription,
    tasks::inbox::Notice,
};

pub struct Recipient {
    pub subscription_id: String,
    pub url: Url,
    /// More than one shortly after the secret was changed.
    pub keys: Vec<SigningKey>,
}

impl Recipient {
    /// `None` only if the row was changed by hand.
    pub fn of(subscription: &Subscription, now: i64) -> Option<Self> {
        let old = subscription.old_secret.as_ref();
        let old = old.filter(|_| {
            subscription
                .old_secret_until
                .is_some_and(|until| until > now)
        });
        let secrets = [Some(&subscription.secret), old].into_iter().flatten();
        Some(Self {
            subscription_id: subscription.id.clone(),
            url: subscription.url.parse().ok()?,
            keys: secrets
                .map(|secret| SigningKey::parse(secret))
                .collect::<Option<_>>()?,
        })
    }

    pub fn message(self, id: &str, body: &Value, now: i64) -> Message {
        let body = body.to_string().into_bytes();
        let signatures = self.keys.iter().map(|key| key.sign(id, now, &body));
        let signatures: Vec<_> = signatures.collect();
        Message {
            url: self.url,
            headers: vec![
                ("webhook-id", id.to_owned()),
                ("webhook-timestamp", now.to_string()),
                ("webhook-signature", signatures.join(" ")),
                ("x-mcp-subscription-id", self.subscription_id),
            ],
            body,
            read_answer: false,
        }
    }

    /// The id is the same every time the item is sent.
    pub fn item_created(self, item: &Notice, now: i64) -> Message {
        let id = format!("evt_{}", item.id);
        let at = iso_moment(item.visible_at);
        let body = json!({
            "eventId": id,
            "name": ITEM_CREATED,
            "timestamp": at,
            "data": { "item_id": item.id, "kind": item.kind.as_str(), "at": at },
            "cursor": null,
        });
        self.message(&id, &body, now)
    }
}

/// `None` if the message was received, otherwise a category that says nothing more about the answer.
pub fn problem(posted: &Posted) -> Option<&'static str> {
    let status = match posted {
        Ok(answer) => answer.status,
        Err(Failure::NotPublic | Failure::Unreachable) => return Some("connection_refused"),
        Err(Failure::Timeout) => return Some("timeout"),
        Err(Failure::AnswerTooLong) => return Some("challenge_failed"),
    };
    match status.as_u16() {
        200..=299 => None,
        400..=499 => Some("http_4xx"),
        500.. => Some("http_5xx"),
        _ => Some("http_3xx"),
    }
}

/// In UTC.
pub fn iso_moment(moment: i64) -> String {
    let moment = DateTime::from_timestamp_secs(moment).unwrap_or_default();
    moment.to_rfc3339_opts(SecondsFormat::Secs, true)
}
