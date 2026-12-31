//! What a subscription is about, and where its messages go.

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Map, Value, json};
use url::Url;

use super::{Error, ITEM_CREATED, Result, filter::Filter, subscriptions::App};
use crate::{secret::token_hash, tasks::inbox::Kind};

const MAX_URL: usize = 2048;
/// What a subscription to everything was stored with before the kinds of drawers.
const ALL_WITHOUT_DRAWERS: &str = r#"{"kinds":["reminder","list_shared","task_assigned"]}"#;

/// With its app it is always the same subscription, also after the user connects the app again. Another
/// app of the same user has its own, which this one can neither change nor end.
pub struct Target<'a> {
    pub event: &'a str,
    pub arguments: &'a Map<String, Value>,
    pub url: &'a str,
}

pub(super) struct Checked {
    pub id: String,
    pub url: Url,
    pub filter: Filter,
    /// For a subscription to everything, the id of the same one from before the kinds of drawers: `{}`
    /// was stored then with three kinds and now with four, which gives another id for the same user, app
    /// and address. With both, the app would be told twice. Only this pair is recognized: other
    /// subscriptions whose kinds overlap stay next to each other.
    pub replaces: Option<String>,
}

impl Target<'_> {
    /// Whether the arguments name no other kinds than these. Without arguments an app asks for whatever
    /// it may read. Those that are not valid are refused by `check`.
    pub fn names_only(&self, allowed: &[Kind]) -> bool {
        let named = Filter::parse(self.arguments).filter(|_| !self.arguments.is_empty());
        let mut kinds = Kind::ALL.into_iter();
        named.is_none_or(|named| kinds.all(|kind| allowed.contains(&kind) || !named.accepts(kind)))
    }

    pub(super) fn check(&self, app: &App<'_>) -> Result<Checked> {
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
        let id = |arguments: &str| {
            let (user, client) = (app.user_id, app.client_id);
            let identity = json!([user, client, url.as_str(), self.event, arguments]).to_string();
            let hash = BASE64_URL_SAFE_NO_PAD.encode(token_hash(&identity));
            format!("sub_{hash}")
        };
        let everything = Kind::ALL.into_iter().all(|kind| filter.accepts(kind));
        Ok(Checked {
            id: id(&filter.canonical()),
            replaces: everything.then(|| id(ALL_WITHOUT_DRAWERS)),
            url,
            filter,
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

#[cfg(test)]
mod tests {
    use super::*;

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
