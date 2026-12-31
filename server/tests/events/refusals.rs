//! Who cannot subscribe, and to what.

use std::sync::Arc;

use axum::http::StatusCode;
use mydrawers::{
    db::now,
    events::Error,
    outbound::{Failure, webhook::Answer},
};
use rmcp::serde_json::{Value, json};

use crate::{
    common::{log::Log, mcp::Client},
    helpers::{Setup, URL, connect, connect_client, secret, status},
};

/// A valid request with one part replaced.
fn request(path: &str, value: Value) -> Value {
    let mut request = json!({
        "name": "inbox.item_created", "arguments": {},
        "delivery": { "mode": "webhook", "url": URL, "secret": secret(1) },
    });
    if !path.is_empty() {
        *request.pointer_mut(path).unwrap() = value;
    }
    request
}

#[tokio::test]
async fn nothing_is_saved_without_a_verified_address() {
    let setup = Setup::new().await;
    let log = Log::start();
    let echo = |body: &str| {
        let body = body.into();
        let status = StatusCode::OK;
        Ok(Answer { status, body })
    };
    for (answer, reason) in [
        (echo(r#"{"challenge":"other"}"#), "challenge_failed"),
        (echo(""), "challenge_failed"),
        (status(302), "challenge_failed"),
        (status(404), "http_4xx"),
        (Err(Failure::Timeout), "timeout"),
        (Err(Failure::NotPublic), "connection_refused"),
    ] {
        setup.receiver.answer_challenges(Some(answer));
        let ion = setup.client(&setup.ion);
        let refused = ion
            .request("events/subscribe", request("", Value::Null))
            .await;
        assert_eq!(refused["error"]["code"], -32015, "{refused}");
        assert_eq!(refused["error"]["data"], json!({ "reason": reason }));
    }
    let log = log.text();
    assert!(log.contains("receiver.example") && log.contains("timeout"));
    assert!(log.contains("http_3xx"));
    assert!(!log.contains("private-path") && !log.contains("whsec_"));

    // An answer to an earlier challenge is worth nothing.
    let old = setup.receiver.challenges().remove(0).body;
    setup.receiver.answer_challenges(Some(Ok(Answer {
        status: StatusCode::OK,
        body: old,
    })));
    assert!(setup.subscribe_at(now(), json!({}), 1).await.is_err());
    assert_eq!(setup.subscriptions().await, 0);
}

/// The grant changes while the address of the subscription answers the challenge.
async fn with_grant_changed_meanwhile(change: &'static str) -> Setup {
    let mut setup = Setup::with("tasks:write drawers:write", "tasks,drawers").await;
    let db = setup.family.db().clone();
    let answering = setup.family.app.state.post_webhook.clone();
    setup.family.app.state.post_webhook = Arc::new(move |message| {
        let (db, answer) = (db.clone(), answering(message));
        Box::pin(async move {
            sqlx::query(change).execute(&db).await.unwrap();
            answer.await
        })
    });
    setup
}

#[tokio::test]
async fn an_app_that_is_disconnected_meanwhile_is_not_subscribed() {
    let setup = with_grant_changed_meanwhile("UPDATE oauth_grants SET revoked_at = 1").await;
    let refused = setup.subscribe_at(now(), json!({}), 1).await;
    assert!(matches!(refused, Err(Error::Forbidden)));
    assert_eq!(setup.receiver.challenges().len(), 1);
    assert_eq!(setup.subscriptions().await, 0);
}

#[tokio::test]
async fn an_app_that_loses_the_kind_meanwhile_is_not_subscribed_to_it() {
    let only_drawers = "UPDATE oauth_grants SET scopes = 'drawers:write'";
    let setup = with_grant_changed_meanwhile(only_drawers).await;
    let subscribe = async |kind| {
        let arguments = json!({ "kinds": [kind] });
        setup.subscribe_at(now(), arguments, 1).await
    };
    let refused = subscribe("reminder").await;
    assert!(matches!(refused, Err(Error::Forbidden)));
    assert_eq!(setup.receiver.challenges().len(), 1);
    assert_eq!(setup.subscriptions().await, 0);
    // The app is still connected.
    assert!(subscribe("drawer_due").await.is_ok());
}

#[tokio::test]
async fn only_connected_apps_that_read_tasks_or_drawers_can_subscribe() {
    let setup = Setup::new().await;
    let family = &setup.family;
    let personal = Client::new(&family.app, &family.member, "tasks:write").await;
    let notes = connect(family, &family.member, "notes:write").await;
    let notes = setup.client(&notes);
    for (client, listed, why) in [(&personal, 1, "Personal"), (&notes, 0, "no access")] {
        let events = client.request("events/list", json!({})).await;
        let events = &events["result"]["events"];
        assert_eq!(events.as_array().unwrap().len(), listed);
        for method in ["events/subscribe", "events/unsubscribe"] {
            let refused = client.request(method, request("", Value::Null)).await;
            assert_eq!(refused["error"]["code"], -32024, "{refused}");
            let message = refused["error"]["message"].as_str().unwrap();
            assert!(message.contains(why), "{message}");
        }
    }
    assert!(setup.receiver.challenges().is_empty());
}

#[tokio::test]
async fn an_app_cannot_ask_for_kinds_that_it_may_not_read() {
    const ALL: &str = "notes,tasks,drawers";
    let every = ["reminder", "list_shared", "task_assigned", "drawer_due"];
    let both = "tasks:write drawers:write";
    for (scopes, modules, readable) in [
        ("tasks:write", ALL, &every[..3]),
        ("drawers:write", ALL, &every[3..]),
        (both, "tasks", &every[..3]),
        (both, "drawers", &every[3..]),
    ] {
        let case = format!("{scopes} on {modules}");
        let setup = Setup::with(scopes, modules).await;
        let ion = setup.client(&setup.ion);
        let listed = ion.request("events/list", json!({})).await;
        for schema in [
            "inputSchema/properties/kinds/items",
            "payloadSchema/properties/kind",
        ] {
            let kinds = listed.pointer(&format!("/result/events/0/{schema}/enum"));
            assert_eq!(kinds, Some(&json!(readable)), "{case}");
        }
        let subscribe = async |kinds: Value| {
            let request = request("/arguments", json!({ "kinds": kinds }));
            ion.request("events/subscribe", request).await
        };
        for kind in every.iter().filter(|kind| !readable.contains(kind)) {
            for kinds in [json!([kind]), json!([readable[0], kind])] {
                let refused = subscribe(kinds).await;
                assert_eq!(refused["error"]["code"], -32024, "{case}: {refused}");
            }
        }
        assert!(setup.receiver.challenges().is_empty(), "{case}");
        assert_eq!(setup.subscriptions().await, 0, "{case}");
        let allowed = subscribe(json!(readable)).await;
        assert!(allowed["result"]["id"].is_string(), "{case}: {allowed}");
    }
}

#[tokio::test]
async fn others_have_their_own_subscriptions() {
    let setup = Setup::new().await;
    let mine = setup.subscribe().await.id;
    let maria = connect(&setup.family, &setup.family.admin, "tasks:read").await;
    let maria = setup.client(&maria);
    let same = request("", Value::Null);
    maria.request("events/unsubscribe", same.clone()).await;
    assert_eq!(setup.subscriptions().await, 1);
    let theirs = maria.request("events/subscribe", same).await;
    assert_ne!(theirs["result"]["id"], mine);
    // What one user had verified counts for nobody else.
    assert_eq!(setup.receiver.challenges().len(), 2);
    assert_eq!(setup.subscriptions().await, 2);
}

#[tokio::test]
async fn another_app_of_the_user_cannot_touch_a_subscription() {
    let setup = Setup::new().await;
    let mine = setup.subscribe().await.id;
    let client = "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
        VALUES ('other', 'dcr', 'Other', '[]', 0)";
    setup.family.app.execute(client).await;
    let member = &setup.family.member;
    let other = connect_client(&setup.family, member, "other", "tasks:read").await;
    let other = setup.client(&other);
    let ended = other.request("events/unsubscribe", request("", Value::Null));
    assert_eq!(ended.await["result"], json!({}));
    assert_eq!(setup.subscriptions().await, 1);
    let with_its_secret = request("/delivery/secret", json!(secret(2)));
    let theirs = other.request("events/subscribe", with_its_secret).await;
    assert!(theirs["result"]["id"].is_string(), "{theirs}");
    assert_ne!(theirs["result"]["id"], mine);
    let replaced = "SELECT COUNT(*) FROM event_subscriptions WHERE old_secret IS NOT NULL";
    assert_eq!(setup.family.app.number(replaced).await, 0);
    assert_eq!(setup.subscriptions().await, 2);
}

#[tokio::test]
async fn an_app_that_is_connected_again_keeps_its_subscription() {
    let setup = Setup::new().await;
    let before = setup.subscribe().await.id;
    let again = connect(&setup.family, &setup.family.member, "tasks:read").await;
    let subscribed = setup.client(&again);
    let subscribed = subscribed.request("events/subscribe", request("", Value::Null));
    assert_eq!(subscribed.await["result"]["id"], before);
    assert_eq!(setup.subscriptions().await, 1);
}

#[tokio::test]
async fn a_user_can_ask_for_twenty_verifications_an_hour() {
    let setup = Setup::new().await;
    setup.receiver.answer_challenges(Some(status(404)));
    let ion = setup.client(&setup.ion);
    let subscribe = async |client: &Client<'_>| {
        let refused = client.request("events/subscribe", request("", Value::Null));
        refused.await["error"].clone()
    };
    for _ in 0..20 {
        assert_eq!(subscribe(&ion).await["data"]["reason"], "http_4xx");
    }
    let limited = subscribe(&ion).await;
    assert_eq!(limited["code"], -32015, "{limited}");
    assert_eq!(limited["data"]["reason"], "rate_limited");
    assert_eq!(setup.receiver.challenges().len(), 20);

    let maria = connect(&setup.family, &setup.family.admin, "tasks:read").await;
    let maria = subscribe(&setup.client(&maria)).await;
    assert_eq!(maria["data"]["reason"], "http_4xx");
    let hour = "UPDATE login_attempts SET created_at = created_at - 3600";
    setup.family.app.execute(hour).await;
    assert_eq!(subscribe(&ion).await["data"]["reason"], "http_4xx");
}

#[tokio::test]
async fn invalid_requests_get_the_right_error_and_send_nothing() {
    let setup = Setup::new().await;
    let ion = setup.client(&setup.ion);
    for (path, value, code) in [
        ("/name", json!("inbox.other"), -32023),
        ("/name", json!(1), -32602),
        ("/arguments", json!({ "kinds": [] }), -32602),
        ("/delivery", json!(secret(1)), -32602),
        ("/delivery", json!({ "mode": "poll" }), -32026),
        ("/delivery/secret", json!("whsec_short"), -32602),
        ("/delivery/secret", Value::Null, -32602),
        ("/delivery/url", json!("http://app.example/"), -32602),
    ] {
        let invalid = request(path, value);
        let refused = ion.request("events/subscribe", invalid.clone()).await;
        assert_eq!(refused["error"]["code"], code, "{invalid}: {refused}");
        assert!(!refused.to_string().contains("whsec_B"), "{refused}");
    }
    let unknown = ion.request("events/poll", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32601, "{unknown}");
    assert!(setup.receiver.challenges().is_empty());
}

#[tokio::test]
async fn a_user_has_at_most_twenty_subscriptions() {
    let setup = Setup::new().await;
    let ion = setup.client(&setup.ion);
    let subscribe = async |number: u32| {
        let url = json!(format!("https://receiver.example/{number}"));
        let request = request("/delivery/url", url);
        ion.request("events/subscribe", request).await
    };
    for number in 0..20 {
        assert!(subscribe(number).await["result"].is_object());
    }
    let refused = subscribe(20).await;
    assert_eq!(refused["error"]["code"], -32025, "{refused}");
    assert_eq!(setup.receiver.challenges().len(), 20);
    // Refreshing one of them still works, and one that has expired makes room.
    assert!(subscribe(3).await["result"].is_object());
    let expire = "UPDATE event_subscriptions SET expires_at = 1 WHERE url LIKE '%/7'";
    setup.family.app.execute(expire).await;
    // The twenty verifications of this hour are used up.
    let hour = "UPDATE login_attempts SET created_at = created_at - 3600";
    setup.family.app.execute(hour).await;
    assert!(subscribe(20).await["result"].is_object());
}
