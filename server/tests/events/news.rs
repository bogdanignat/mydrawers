//! What counts as new.

use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};

use chrono::DateTime;
use mydrawers::{
    db::now,
    repo::event_subscriptions,
    tasks::{
        inbox::{self, Kind, open},
        lists,
        model::{ListKind, Reminder, TaskUpdate, Visibility},
        people, service,
    },
};
use rmcp::serde_json::json;

use crate::helpers::{Setup, URL, body, kinds, secret, status};

#[tokio::test]
async fn what_came_before_the_subscription_is_not_sent() {
    let setup = Setup::new().await;
    // In the same second as the subscription.
    setup.share("Before").await;
    setup.subscribe().await;
    assert!(setup.rounds(now()).await.is_empty());
    let after = setup.share("After").await;
    let sent = setup.rounds(now()).await;
    assert_eq!(sent.len(), 1);
    let inbox = inbox::read(
        setup.family.db(),
        &setup.family.member,
        None,
        &Kind::ALL,
        now(),
    )
    .await;
    let newest = &inbox.unwrap().items[0];
    assert_eq!(newest.list_id, after.id);
    assert_eq!(body(&sent[0])["data"]["item_id"], newest.id);
    // Not even when it is refreshed.
    setup.subscribe().await;
    assert!(setup.rounds(now() + 60).await.is_empty());
}

/// 2099-01-05T11:00:00Z
const ELEVEN: i64 = 4_071_294_000;

/// Reminds the member an hour before `ELEVEN` and an hour after it.
async fn remind_twice(setup: &Setup) {
    let (db, member) = (setup.family.db(), &setup.family.member);
    people::set_timezone(db, member, "UTC").await.unwrap();
    let list = lists::create(
        db,
        member,
        "Own",
        Visibility::Private,
        ListKind::Todo,
        Vec::new(),
    );
    let list = list.await.unwrap().id;
    let remind = |title: &str, time: &str| TaskUpdate {
        title: Some(title.to_owned()),
        due_on: Some("2099-01-05".to_owned()),
        due_time: Some(time.to_owned()),
        reminder: Some(Reminder::Before(0)),
        ..TaskUpdate::default()
    };
    let tasks = vec![remind("Early", "10:00"), remind("Late", "12:00")];
    service::create(db, member, &list, tasks).await.unwrap();
}

/// The first reminder comes while the address is verified, or in the second when that ends.
#[tokio::test]
async fn a_subscription_starts_when_its_address_is_verified() {
    let ten = ELEVEN - 3600;
    for (read_meanwhile, verified_at) in
        [(false, ten), (true, ten), (false, ten + 3), (true, ten + 3)]
    {
        let case = format!("{read_meanwhile} {}", verified_at - ten);
        let mut setup = Setup::new().await;
        remind_twice(&setup).await;
        let time = Arc::new(AtomicI64::new(ten - 5));
        let (db, member) = (setup.family.db().clone(), setup.family.member.clone());
        let (answering, passing) = (setup.receiver.clone(), time.clone());
        setup.family.app.state.post_webhook = Arc::new(move |message| {
            let (db, member) = (db.clone(), member.clone());
            let (answering, passing) = (answering.clone(), passing.clone());
            Box::pin(async move {
                if read_meanwhile {
                    let read = inbox::read(&db, &member, None, &Kind::ALL, ten)
                        .await
                        .unwrap();
                    assert_eq!(read.items.len(), 1);
                }
                passing.fetch_max(verified_at, Ordering::Relaxed);
                answering.receive(message)
            })
        });
        let clock = || time.load(Ordering::Relaxed);
        let granted = setup.subscribe_with(clock, json!({}), 1).await.unwrap();
        let end = DateTime::parse_from_rfc3339(&granted.refresh_before).unwrap();
        assert_eq!(end.timestamp(), verified_at + 30 * 86400, "{case}");
        for moment in [
            "SELECT created_at FROM event_subscriptions",
            "SELECT verified_at FROM event_subscriptions",
        ] {
            assert_eq!(setup.family.app.number(moment).await, verified_at, "{case}");
        }
        assert!(setup.rounds(verified_at + 60).await.is_empty(), "{case}");
        assert_eq!(setup.rounds(ELEVEN + 3600).await.len(), 1, "{case}");
    }
}

#[tokio::test]
async fn an_item_is_new_for_a_subscription_only_once() {
    let setup = Setup::new().await;
    setup.subscribe().await;
    setup.share("Shopping").await;
    let db = setup.family.db();
    let subscription = event_subscriptions::list(db).await.unwrap().remove(0);
    let unsent = async || {
        let mut connection = db.acquire().await.unwrap();
        let items = open::unsent(&mut connection, &subscription, &Kind::ALL, now()).await;
        items.unwrap().len()
    };
    assert_eq!(unsent().await, 1);
    setup.receiver.answer_events(status(503));
    setup.rounds(now()).await;
    // Although it was not received.
    assert_eq!(unsent().await, 0);
}

/// Whatever the app asked for, it is told only about what it may read in the enabled modules.
#[tokio::test]
async fn an_app_is_told_only_about_the_modules_that_it_reads() {
    const ALL: &str = "notes,tasks,drawers";
    const BOTH: &str = "tasks:read drawers:read";
    for (scopes, modules, told, collected) in [
        ("tasks:read", ALL, &["list_shared"][..], 1),
        ("drawers:read", ALL, &["drawer_due"], 1),
        (BOTH, ALL, &["drawer_due", "list_shared"], 1),
        (BOTH, "tasks", &["list_shared"], 0),
        (BOTH, "drawers", &["drawer_due"], 1),
        ("drawers:read", "drawers", &["drawer_due"], 1),
    ] {
        let case = format!("{scopes} on {modules}");
        let setup = Setup::with(scopes, modules).await;
        setup.subscribe().await;
        setup.share("Shopping").await;
        setup.remind_of_item().await;
        assert_eq!(kinds(&setup.rounds(now()).await), told, "{case}");
        let items = "SELECT COUNT(*) FROM inbox_items JOIN users ON users.id = user_id
            WHERE kind = 'drawer_due' AND name = 'Ion'";
        assert_eq!(setup.family.app.number(items).await, collected, "{case}");
        // The others are not even waiting.
        let deliveries = "SELECT COUNT(*) FROM event_deliveries";
        let deliveries = setup.family.app.number(deliveries).await;
        assert_eq!(deliveries, told.len() as i64, "{case}");
    }
}

#[tokio::test]
async fn an_app_of_drawers_is_told_without_the_module_of_tasks() {
    let setup = Setup::with("drawers:write", "drawers").await;
    let ion = setup.client(&setup.ion);
    let listed = ion.request("events/list", json!({})).await;
    let kinds = "/result/events/0/inputSchema/properties/kinds/items/enum";
    assert_eq!(listed.pointer(kinds), Some(&json!(["drawer_due"])));
    let request = json!({
        "name": "inbox.item_created", "arguments": { "kinds": ["drawer_due"] },
        "delivery": { "mode": "webhook", "url": URL, "secret": secret(1) },
    });
    let subscribed = ion.request("events/subscribe", request.clone()).await;
    assert!(subscribed["result"]["id"].is_string(), "{subscribed}");

    setup.remind_of_item().await;
    let sent = setup.rounds(now()).await;
    assert_eq!(sent.len(), 1);
    let id = &body(&sent[0])["data"]["item_id"];
    let inbox = ion.ok("inbox_read", json!({ "id": id })).await;
    assert_eq!(inbox["items"][0]["title"], "Car insurance");
    let ids = json!({ "ids": [id] });
    assert_eq!(ion.ok("inbox_acknowledge", ids.clone()).await, ids);
    let ended = ion.request("events/unsubscribe", request).await;
    assert_eq!(ended["result"], json!({}), "{ended}");
    assert_eq!(setup.subscriptions().await, 0);
}
