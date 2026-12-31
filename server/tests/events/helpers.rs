use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use base64::{Engine, prelude::BASE64_STANDARD};
use chrono::{Days, Utc};
use hmac::{Hmac, KeyInit, Mac};
use mydrawers::{
    config::Module,
    db::now,
    drawers::model::ItemUpdate,
    events::{
        Result, round,
        subscriptions::{self, Granted},
        target::Target,
    },
    outbound::webhook::{Answer, Message, Posted},
    repo::{
        oauth_grants,
        oauth_tokens::{self, TokenKind},
    },
    secret::token_hash,
    tasks::{
        lists,
        model::{Actor, List, ListKind, TaskUpdate, Visibility},
    },
};
use rmcp::serde_json::{Value, from_slice, from_value, json};
use sha2::Sha256;

use crate::common::{
    config,
    drawers::{add, new_drawer, titled},
    family::Family,
    mcp::Client,
};

pub const URL: &str = "https://receiver.example/hook/private-path";
const CENTURY: i64 = 100 * 365 * 24 * 60 * 60;

pub fn secret(byte: u8) -> String {
    format!("whsec_{}", BASE64_STANDARD.encode([byte; 32]))
}

pub fn status(code: u16) -> Posted {
    let status = StatusCode::from_u16(code).unwrap();
    let body = Vec::new();
    Ok(Answer { status, body })
}

/// Stands for all addresses on the internet. Echoes challenges and accepts events, until it is told
/// otherwise.
#[derive(Clone, Default)]
pub struct Receiver(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    challenges: Vec<Message>,
    events: Vec<Message>,
    to_challenges: Option<Posted>,
    to_events: Option<Posted>,
}

impl Receiver {
    pub fn answer_challenges(&self, answer: Option<Posted>) {
        self.0.lock().unwrap().to_challenges = answer;
    }

    pub fn answer_events(&self, answer: Posted) {
        self.0.lock().unwrap().to_events = Some(answer);
    }

    pub fn challenges(&self) -> Vec<Message> {
        self.0.lock().unwrap().challenges.clone()
    }

    /// Those that came since the last call.
    pub fn events(&self) -> Vec<Message> {
        std::mem::take(&mut self.0.lock().unwrap().events)
    }

    pub fn receive(&self, message: Message) -> Posted {
        let mut state = self.0.lock().unwrap();
        let body: Value = from_slice(&message.body).unwrap();
        if body["type"] != "verification" {
            assert!(!message.read_answer);
            state.events.push(message);
            return state.to_events.clone().unwrap_or(status(200));
        }
        assert!(message.read_answer);
        state.challenges.push(message);
        let echo = json!({ "challenge": body["challenge"] }).to_string();
        state.to_challenges.clone().unwrap_or(Ok(Answer {
            status: StatusCode::OK,
            body: echo.into(),
        }))
    }
}

pub struct App {
    pub token: String,
    pub grant_id: String,
}

pub struct Setup {
    pub family: Family,
    pub receiver: Receiver,
    /// Of the member.
    pub ion: App,
}

impl Setup {
    pub async fn new() -> Self {
        Self::with("tasks:write", "notes,tasks,drawers").await
    }

    /// With the scopes of the member's app, on a server with these modules.
    pub async fn with(scopes: &str, modules: &str) -> Self {
        let mut family = Family::new().await;
        let receiver = Receiver::default();
        let receiving = receiver.clone();
        family.app.state.post_webhook = Arc::new(move |message| {
            let answer = receiving.receive(message);
            Box::pin(async { answer })
        });
        let client = "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
            VALUES ('app', 'dcr', 'App', '[]', 0)";
        family.app.execute(client).await;
        let ion = connect(&family, &family.member, scopes).await;
        let mut setup = Self {
            family,
            receiver,
            ion,
        };
        setup.set_modules(modules);
        setup
    }

    pub fn client(&self, app: &App) -> Client<'_> {
        Client::with_token(&self.family.app, &app.token)
    }

    /// The member's subscription to everything.
    pub async fn subscribe(&self) -> Granted {
        self.subscribe_at(now(), json!({}), 1).await.unwrap()
    }

    pub async fn subscribe_at(&self, now: i64, arguments: Value, key: u8) -> Result<Granted> {
        self.subscribe_with(move || now, arguments, key).await
    }

    pub fn modules(&self) -> &[Module] {
        &self.family.app.state.config.modules
    }

    /// As if the server had been started again with these.
    pub fn set_modules(&mut self, modules: &str) {
        self.family.app.state.config = Arc::new(config(&[("MYDRAWERS_MODULES", modules)]));
    }

    pub fn member_app(&self) -> subscriptions::App<'_> {
        subscriptions::App {
            user_id: &self.family.member.user.id,
            grant_id: &self.ion.grant_id,
            client_id: "app",
            modules: self.modules(),
        }
    }

    pub async fn subscribe_with(
        &self,
        clock: impl Fn() -> i64,
        arguments: Value,
        key: u8,
    ) -> Result<Granted> {
        let state = &self.family.app.state;
        let app = self.member_app();
        let target = Target {
            event: "inbox.item_created",
            arguments: arguments.as_object().unwrap(),
            url: URL,
        };
        let (db, post) = (&state.db, &state.post_webhook);
        subscriptions::subscribe(db, post, &app, &target, &secret(key), None, clock).await
    }

    /// Rounds until nothing is due, like the server. Returns the events that were sent.
    pub async fn rounds(&self, now: i64) -> Vec<Message> {
        let state = &self.family.app.state;
        while round::run(&state.db, &state.post_webhook, self.modules(), move || now)
            .await
            .unwrap()
        {}
        self.receiver.events()
    }

    /// Announced to the member and the admin.
    pub async fn share(&self, name: &str) -> List {
        let (db, owner) = (self.family.db(), &self.family.owner);
        let shared = lists::create(
            db,
            owner,
            name,
            Visibility::Shared,
            ListKind::Todo,
            Vec::new(),
        )
        .await;
        shared.unwrap()
    }

    /// The date of an item in a drawer that everyone sees. The member is reminded of it at once.
    pub async fn remind_of_item(&self) {
        let (family, owner) = (&self.family, &self.family.owner);
        let spec = from_value(json!({ "layout": "list" })).unwrap();
        let shared = mydrawers::drawers::model::Visibility::Shared;
        let drawer = new_drawer(family, owner, shared, spec).await;
        let due_on = Utc::now().date_naive() + Days::new(10);
        let due = ItemUpdate {
            due_on: Some(due_on.to_string()),
            remind_days_before: Some(Some(30)),
            ..titled("Car insurance")
        };
        add(family, owner, &drawer.id, due).await;
    }

    pub async fn subscriptions(&self) -> i64 {
        let all = "SELECT COUNT(*) FROM event_subscriptions";
        self.family.app.number(all).await
    }
}

/// As if the user had approved the app, with tokens that outlive every test.
pub async fn connect(family: &Family, actor: &Actor, scopes: &str) -> App {
    connect_client(family, actor, "app", scopes).await
}

pub async fn connect_client(family: &Family, actor: &Actor, client: &str, scopes: &str) -> App {
    let db = family.db();
    let grant = oauth_grants::insert(db, &actor.user.id, client, "App", scopes).await;
    let grant_id = grant.unwrap();
    let token = format!("mda_{grant_id}");
    for (kind, text) in [(TokenKind::Access, &token), (TokenKind::Refresh, &grant_id)] {
        let hash = token_hash(text);
        let added = oauth_tokens::insert(db, hash, &grant_id, kind, scopes, CENTURY).await;
        added.unwrap();
    }
    App { token, grant_id }
}

pub fn assigned(title: &str, actor: &Actor) -> TaskUpdate {
    TaskUpdate {
        title: Some(title.to_owned()),
        assigned_to: Some(actor.user.id.clone()),
        ..TaskUpdate::default()
    }
}

pub fn header<'a>(message: &'a Message, name: &str) -> &'a str {
    let found = message.headers.iter().find(|(header, _)| *header == name);
    &found.unwrap().1
}

pub fn body(message: &Message) -> Value {
    from_slice(&message.body).unwrap()
}

/// Checks the signatures as a receiver does: one for each key, in this order.
pub fn assert_signed(message: &Message, keys: &[u8]) {
    let signatures = keys.iter().map(|key| {
        let mut mac = Hmac::<Sha256>::new_from_slice(&[*key; 32]).unwrap();
        for part in ["webhook-id", "webhook-timestamp"] {
            mac.update(header(message, part).as_bytes());
            mac.update(b".");
        }
        mac.update(&message.body);
        let signature = BASE64_STANDARD.encode(mac.finalize().into_bytes());
        format!("v1,{signature}")
    });
    let signatures: Vec<_> = signatures.collect();
    assert_eq!(header(message, "webhook-signature"), signatures.join(" "));
}

/// What the messages are about, sorted.
pub fn kinds(messages: &[Message]) -> Vec<String> {
    let kinds = messages.iter().map(|message| {
        let kind = &body(message)["data"]["kind"];
        kind.as_str().unwrap().to_owned()
    });
    let mut kinds: Vec<_> = kinds.collect();
    kinds.sort();
    kinds
}
