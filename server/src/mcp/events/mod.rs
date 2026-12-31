//! MCP Events, only with webhooks. The draft of the protocol:
//! <https://github.com/modelcontextprotocol/experimental-ext-triggers-events>.

mod catalog;

use rmcp::{
    ErrorData,
    handler::server::common::reject_cursor,
    model::{ErrorCode, PaginatedRequestParams},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use sqlx::SqlitePool;

use super::{caller::Caller, internal_error, tools::ToolAccess};
use crate::{
    auth::scopes::Access,
    config::Module,
    db::now,
    events::{
        Error, ITEM_CREATED,
        subscriptions::{self, App},
        target::Target,
    },
    outbound::webhook::Post,
};

const CALLBACK_FAILED: ErrorCode = ErrorCode(-32015);
const NOT_FOUND: ErrorCode = ErrorCode(-32023);
const FORBIDDEN: ErrorCode = ErrorCode(-32024);
const LIMIT_REACHED: ErrorCode = ErrorCode(-32025);
const UNSUPPORTED: ErrorCode = ErrorCode(-32026);

pub enum Method {
    List,
    Subscribe,
    Unsubscribe,
}

impl Method {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "events/list" => Some(Self::List),
            "events/subscribe" => Some(Self::Subscribe),
            "events/unsubscribe" => Some(Self::Unsubscribe),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct Subscribe {
    name: String,
    /// `null` is the same as none.
    arguments: Option<Map<String, Value>>,
    delivery: Delivery,
    /// `null` asks for no end, which is never given.
    #[serde(rename = "ttlMs")]
    ttl_ms: Option<f64>,
}

#[derive(Deserialize)]
struct Delivery {
    /// A webhook if it is missing: there is nothing else.
    mode: Option<String>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    secret: String,
}

#[derive(Deserialize)]
struct Unsubscribe {
    name: String,
    /// `null` is the same as none.
    arguments: Option<Map<String, Value>>,
    delivery: Address,
}

#[derive(Deserialize)]
struct Address {
    url: String,
}

pub async fn answer(
    db: &SqlitePool,
    post: &Post,
    modules: &[Module],
    caller: &Caller,
    method: Method,
    params: Option<Value>,
) -> Result<Value, ErrorData> {
    match method {
        Method::List => {
            let page = params.map(|params| parse::<PaginatedRequestParams>(Some(params)));
            let page = page.transpose()?;
            reject_cursor(page.as_ref())?;
            let kinds = caller.inbox_kinds(Access::Read);
            let events = match kinds.is_empty() {
                true => Vec::new(),
                false => vec![catalog::item_created(&kinds)],
            };
            Ok(json!({ "events": events }))
        }
        Method::Subscribe => {
            let app = app(caller, modules)?;
            let asked: Subscribe = parse(params)?;
            let target = Target {
                event: &asked.name,
                arguments: &asked.arguments.unwrap_or_default(),
                url: &asked.delivery.url,
            };
            if !target.names_only(&caller.inbox_kinds(Access::Read)) {
                let message = "This access token cannot read items of all these kinds. events/list has \
                    those that it can.";
                return Err(ErrorData::new(FORBIDDEN, message, None));
            }
            let mode = asked.delivery.mode.as_deref().unwrap_or("webhook");
            if asked.name == ITEM_CREATED && mode != "webhook" {
                let data = json!({ "feature": "deliveryMode" });
                let message = "This event is delivered only with a webhook.";
                return Err(ErrorData::new(UNSUPPORTED, message, Some(data)));
            }
            let (secret, ttl_ms) = (&asked.delivery.secret, asked.ttl_ms);
            let granted =
                subscriptions::subscribe(db, post, &app, &target, secret, ttl_ms, now).await?;
            Ok(json!({
                "id": granted.id,
                "refreshBefore": granted.refresh_before,
                "cursor": null,
                "truncated": false,
            }))
        }
        Method::Unsubscribe => {
            let app = app(caller, modules)?;
            let asked: Unsubscribe = parse(params)?;
            let target = Target {
                event: &asked.name,
                arguments: &asked.arguments.unwrap_or_default(),
                url: &asked.delivery.url,
            };
            subscriptions::unsubscribe(db, &app, &target, now).await?;
            Ok(json!({}))
        }
    }
}

/// Only a connected app has a user who can disconnect it, and with it the webhook.
fn app<'a>(caller: &'a Caller, modules: &'a [Module]) -> Result<App<'a>, ErrorData> {
    if caller.inbox_kinds(Access::Read).is_empty() {
        let message = ToolAccess::Inbox.refusal(caller);
        return Err(ErrorData::new(FORBIDDEN, message, None));
    }
    let Some(app) = &caller.app else {
        let message = "Personal access tokens cannot subscribe to events. \
            The user has to connect the app by signing in.";
        return Err(ErrorData::new(FORBIDDEN, message, None));
    };
    Ok(App {
        user_id: &caller.actor.user.id,
        grant_id: &app.grant_id,
        client_id: &app.client_id,
        modules,
    })
}

/// The details are left out, because they could repeat the secret.
fn parse<T: DeserializeOwned>(params: Option<Value>) -> Result<T, ErrorData> {
    serde_json::from_value(params.unwrap_or_default())
        .map_err(|_| ErrorData::invalid_params("The parameters are not valid.", None))
}

impl From<Error> for ErrorData {
    fn from(error: Error) -> Self {
        let message = error.to_string();
        let (code, data) = match error {
            Error::UnknownEvent => (NOT_FOUND, Some(json!({ "kind": "event" }))),
            Error::Invalid(_) => (ErrorCode::INVALID_PARAMS, None),
            Error::Forbidden => (FORBIDDEN, None),
            Error::TooMany(max) => (
                LIMIT_REACHED,
                Some(json!({ "limit": "subscriptions", "max": max })),
            ),
            Error::Callback(reason) => (CALLBACK_FAILED, Some(json!({ "reason": reason }))),
            Error::Internal(error) => return internal_error(error),
        };
        Self::new(code, message, data)
    }
}
