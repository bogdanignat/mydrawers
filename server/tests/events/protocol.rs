//! The way of a connected app that behaves well.

use chrono::DateTime;
use mydrawers::db::now;
use rmcp::serde_json::{Value, json};

use crate::{
    common::{
        TestApp,
        mcp::{Client, LEGACY, MODERN, token},
    },
    helpers::{Setup, URL, assert_signed, assigned, body, header, secret},
};

fn unix(moment: &Value) -> i64 {
    let moment = DateTime::parse_from_rfc3339(moment.as_str().unwrap());
    moment.unwrap().timestamp()
}

#[tokio::test]
async fn an_app_is_told_about_a_new_item_until_it_unsubscribes() {
    let setup = Setup::new().await;
    let ion = setup.client(&setup.ion);
    let hello = json!({
        "protocolVersion": LEGACY, "capabilities": {},
        "clientInfo": { "name": "test", "version": "1" },
    });
    let info = ion.request("initialize", hello).await;
    assert_eq!(info["result"]["capabilities"]["events"], json!({}));
    let listed = ion.request("events/list", json!({})).await;
    let [event] = &listed["result"]["events"].as_array().unwrap()[..] else {
        panic!("{listed}");
    };
    assert_eq!(event["name"], "inbox.item_created");
    assert_eq!(event["delivery"], json!(["webhook"]));

    let mut target = json!({
        "name": event["name"], "arguments": { "kinds": ["task_assigned"] }, "cursor": null,
        "delivery": { "mode": "webhook", "url": URL, "secret": secret(1) },
    });
    let subscribed = ion.request("events/subscribe", target.clone()).await;
    let granted = &subscribed["result"];
    let expected = json!({
        "id": granted["id"], "refreshBefore": granted["refreshBefore"],
        "cursor": null, "truncated": false,
    });
    assert_eq!(granted, &expected);
    let days = (unix(&granted["refreshBefore"]) - now()) as f64 / 86400.0;
    assert!((29.9..=30.0).contains(&days), "{days}");
    let challenge = setup.receiver.challenges().remove(0);
    assert!(header(&challenge, "webhook-id").starts_with("msg_verification_"));
    assert_eq!(header(&challenge, "x-mcp-subscription-id"), granted["id"]);
    assert_signed(&challenge, &[1]);

    let list = setup.share("Secret plans").await;
    let family = &setup.family;
    let new = vec![assigned("Buy a <gift>", &family.member)];
    let created = mydrawers::tasks::service::create(family.db(), &family.owner, &list.id, new);
    created.await.unwrap();
    let sent = setup.rounds(now()).await;
    // Not about the list, because of the filter.
    let [message] = &sent[..] else {
        panic!("{}", sent.len());
    };
    let about = json!({ "id": body(message)["data"]["item_id"] });
    let inbox = ion.ok("inbox_read", about).await;
    let item = &inbox["items"][0];
    assert_eq!(item["title"], "Buy a <gift>");
    let id = format!("evt_{}", item["id"].as_str().unwrap());
    let event = json!({
        "eventId": id, "name": "inbox.item_created", "timestamp": item["at"], "cursor": null,
        "data": { "item_id": item["id"], "kind": "task_assigned", "at": item["at"] },
    });
    assert_eq!(body(message), event);
    assert_eq!(message.url.as_str(), URL);
    assert_eq!(header(message, "webhook-id"), id);
    assert_eq!(header(message, "x-mcp-subscription-id"), granted["id"]);
    assert_signed(message, &[1]);

    let ids = json!({ "ids": [item["id"]] });
    assert_eq!(ion.ok("inbox_acknowledge", ids.clone()).await, ids);
    target["delivery"] = json!({ "url": URL });
    for _ in 0..2 {
        let ended = ion.request("events/unsubscribe", target.clone()).await;
        assert_eq!(ended["result"], json!({}), "{ended}");
    }
    assert_eq!(setup.subscriptions().await, 0);
}

#[tokio::test]
async fn clients_without_initialize_discover_the_events() {
    let setup = Setup::new().await;
    let ion = setup.client(&setup.ion).modern();
    let versions = json!({ "supportedVersions": [MODERN] });
    let info = ion.request("server/discover", versions).await;
    assert_eq!(
        info["result"]["capabilities"]["events"],
        json!({}),
        "{info}"
    );
    let target = json!({
        "name": "inbox.item_created", "arguments": null,
        "delivery": { "url": URL, "secret": secret(1) },
    });
    let subscribed = ion.request("events/subscribe", target.clone()).await;
    assert!(subscribed["result"]["id"].is_string(), "{subscribed}");
    let ended = ion.request("events/unsubscribe", target).await;
    assert!(ended["result"].is_object(), "{ended}");
    assert_eq!(setup.subscriptions().await, 0);
}

#[tokio::test]
async fn there_are_no_events_without_tasks() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "notes")]).await;
    let token = token(&app.state.db, &app.user_id, "notes:write tasks:write").await;
    let client = Client::with_token(&app, &token).modern();
    let info = client.request("server/discover", json!({})).await;
    let capabilities = info["result"]["capabilities"].as_object().unwrap();
    assert!(!capabilities.contains_key("events"), "{info}");
    let listed = client.request("events/list", json!({})).await;
    assert_eq!(listed["error"]["code"], -32601, "{listed}");
}

#[tokio::test]
async fn subscribing_again_refreshes_the_same_subscription() {
    let setup = Setup::new().await;
    let start = now();
    let all = json!({ "kinds": ["task_assigned", "list_shared", "reminder"] });
    let first = setup.subscribe_at(start, json!({}), 1).await.unwrap();
    let again = setup.subscribe_at(start + 60, all, 1).await.unwrap();
    assert_eq!(first.id, again.id);
    assert_ne!(first.refresh_before, again.refresh_before);
    let other = json!({ "kinds": ["reminder"] });
    let other = setup.subscribe_at(start, other, 1).await.unwrap();
    assert_ne!(first.id, other.id);
    // The address is the same, so it is not asked again for a whole day.
    let almost = start + 24 * 60 * 60 - 1;
    setup.subscribe_at(almost, json!({}), 1).await.unwrap();
    assert_eq!(setup.receiver.challenges().len(), 1);
    setup.subscribe_at(almost + 1, json!({}), 1).await.unwrap();
    assert_eq!(setup.receiver.challenges().len(), 2);
}

#[tokio::test]
async fn both_secrets_sign_shortly_after_a_change() {
    let setup = Setup::new().await;
    let start = now();
    setup.subscribe().await;
    setup.subscribe_at(start, json!({}), 2).await.unwrap();
    // The same one again does not end the change earlier.
    setup.subscribe_at(start, json!({}), 2).await.unwrap();
    assert_eq!(setup.receiver.challenges().len(), 1);
    setup.share("First").await;
    let sent = setup.rounds(start + 599).await;
    assert_signed(&sent[0], &[2, 1]);
    let old = "SELECT COUNT(*) FROM event_subscriptions WHERE old_secret IS NOT NULL";
    assert_eq!(setup.family.app.number(old).await, 1);
    setup.share("Second").await;
    let sent = setup.rounds(start + 601).await;
    assert_eq!(sent.len(), 1);
    assert_signed(&sent[0], &[2]);
    assert_eq!(setup.family.app.number(old).await, 0);
}
