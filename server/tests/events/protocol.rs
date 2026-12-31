//! The way of a connected app that behaves well.

use mydrawers::db::now;
use rmcp::serde_json::{Value, json};

use crate::{
    common::{
        TestApp,
        mcp::{Client, MODERN, token},
    },
    helpers::{
        Setup, URL, assert_signed, assigned, body, connect_client, header, kinds, secret, status,
    },
};

#[tokio::test]
async fn an_app_is_told_about_a_new_item_until_it_unsubscribes() {
    let setup = Setup::new().await;
    let ion = setup.client(&setup.ion);
    let listed = ion.request("events/list", json!({})).await;
    let [event] = &listed["result"]["events"].as_array().unwrap()[..] else {
        panic!("{listed}");
    };

    let mut target = json!({
        "name": event["name"], "arguments": { "kinds": ["task_assigned"] }, "cursor": null,
        "delivery": { "mode": "webhook", "url": URL, "secret": secret(1) },
    });
    let subscribed = ion.request("events/subscribe", target.clone()).await;
    let granted = &subscribed["result"];
    let challenge = setup.receiver.challenges().remove(0);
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
async fn there_are_no_events_without_tasks_and_drawers() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "notes")]).await;
    let token = token(
        &app.state.db,
        &app.user_id,
        "notes:write tasks:write drawers:write",
    )
    .await;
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
    let all = json!({ "kinds": ["drawer_due", "task_assigned", "list_shared", "reminder"] });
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

/// What `{}` meant before the kinds of drawers.
fn all_without_drawers() -> Value {
    json!({ "kinds": ["reminder", "list_shared", "task_assigned"] })
}

#[tokio::test]
async fn a_subscription_to_everything_replaces_the_one_from_before_drawers() {
    let setup = Setup::with("tasks:write drawers:write", "tasks,drawers").await;
    let start = now();
    let subscribe = async |arguments| setup.subscribe_at(start, arguments, 1).await.unwrap().id;
    let old = subscribe(all_without_drawers()).await;
    // The way in which it was stored then, which its id depends on.
    let stored = r#"SELECT COUNT(*) FROM event_subscriptions
        WHERE arguments = '{"kinds":["reminder","list_shared","task_assigned"]}'"#;
    let app = &setup.family.app;
    assert_eq!(app.number(stored).await, 1);
    let some = subscribe(json!({ "kinds": ["reminder"] })).await;
    // The user has as many as he can, so there is room only in place of the old one.
    let more = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 18)
        INSERT INTO event_subscriptions
        SELECT 'other' || i, user_id, grant_id, url || i, arguments, secret, NULL, NULL,
               verified_at, after_item, expires_at, created_at
        FROM event_subscriptions, n WHERE arguments = '{\"kinds\":[\"reminder\"]}'";
    app.execute(more).await;
    let new = subscribe(json!({})).await;
    assert_eq!(setup.subscriptions().await, 20);
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM event_subscriptions WHERE id LIKE 'sub%' ORDER BY created_at, id",
    )
    .fetch_all(setup.family.db())
    .await
    .unwrap();
    assert!(!ids.contains(&old));
    assert!(ids.len() == 2 && ids.contains(&some) && ids.contains(&new));
    // The address had been verified for the old one.
    assert_eq!(setup.receiver.challenges().len(), 1);

    setup.share("Shopping").await;
    assert_eq!(setup.rounds(now()).await.len(), 1);
}

#[tokio::test]
async fn an_app_from_before_drawers_refreshes_everything_with_access_only_to_tasks() {
    for scopes in ["tasks:read", "tasks:write"] {
        let setup = Setup::with(scopes, "tasks,drawers").await;
        let old = setup.subscribe_at(now(), all_without_drawers(), 1).await;
        let old = old.unwrap().id;
        setup.share("Not received").await;
        setup.receiver.answer_events(status(503));
        assert_eq!(setup.rounds(now()).await.len(), 1, "{scopes}");
        setup.receiver.answer_events(status(200));

        let ion = setup.client(&setup.ion);
        let everything = json!({
            "name": "inbox.item_created", "arguments": {},
            "delivery": { "url": URL, "secret": secret(1) },
        });
        let new = ion.request("events/subscribe", everything).await;
        assert!(new["result"]["id"].is_string(), "{scopes}: {new}");
        assert_ne!(new["result"]["id"], old, "{scopes}");
        assert_eq!(setup.subscriptions().await, 1, "{scopes}");

        // Told once about what is new, and never about drawers.
        setup.remind_of_item().await;
        setup.share("Received").await;
        let sent = setup.rounds(now() + 3600).await;
        assert_eq!(kinds(&sent), ["list_shared"], "{scopes}");
        // What the old one was still trying to send waits in the inbox.
        let inbox = ion.ok("inbox_read", json!({})).await;
        assert_eq!(inbox["items"].as_array().unwrap().len(), 2, "{inbox}");
    }
}

#[tokio::test]
async fn an_app_ends_only_its_own_subscription_to_everything_from_before_drawers() {
    let setup = Setup::new().await;
    let ion = setup.client(&setup.ion);
    let old = setup.subscribe_at(now(), all_without_drawers(), 1).await;
    old.unwrap();
    let some = setup.subscribe_at(now(), json!({ "kinds": ["reminder"] }), 1);
    let some = some.await.unwrap().id;
    let client = "INSERT INTO oauth_clients (client_id, kind, name, redirect_uris, created_at)
        VALUES ('other', 'dcr', 'Other', '[]', 0)";
    setup.family.app.execute(client).await;
    let other = connect_client(&setup.family, &setup.family.member, "other", "tasks:read").await;
    let same = json!({
        "name": "inbox.item_created", "arguments": all_without_drawers(),
        "delivery": { "url": URL, "secret": secret(2) },
    });
    let theirs = setup.client(&other).request("events/subscribe", same).await;
    let theirs = theirs["result"]["id"].as_str().unwrap().to_owned();

    let target = json!({ "name": "inbox.item_created", "delivery": { "url": URL } });
    let ended = ion.request("events/unsubscribe", target).await;
    assert_eq!(ended["result"], json!({}), "{ended}");
    let left = sqlx::query_scalar("SELECT id FROM event_subscriptions ORDER BY id");
    let left: Vec<String> = left.fetch_all(setup.family.db()).await.unwrap();
    let mut expected = [some, theirs];
    expected.sort();
    assert_eq!(left, expected);
}
