//! What counts as new.

use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};

use chrono::{DateTime, Days, Utc};
use mydrawers::{
    db::now,
    drawers::model::{ItemUpdate, Visibility::Shared},
    repo::event_subscriptions,
    tasks::{
        inbox, lists,
        model::{ListKind, Reminder, TaskUpdate, Visibility},
        people, service,
    },
};
use rmcp::serde_json::{from_value, json};

use crate::{
    common::drawers::{add, new_drawer, titled},
    helpers::{Setup, URL, body, secret, status},
};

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
    let inbox = inbox::read(setup.family.db(), &setup.family.member, None, now()).await;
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
                    let read = inbox::read(&db, &member, None, ten).await.unwrap();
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
    let unsent = async || inbox::unsent(db, &subscription, now()).await.unwrap().len();
    assert_eq!(unsent().await, 1);
    setup.receiver.answer_events(status(503));
    setup.rounds(now()).await;
    // Although it was not received.
    assert_eq!(unsent().await, 0);
}

/// Until a subscription checks whether its app may read drawers.
#[tokio::test]
async fn dates_of_items_in_drawers_are_not_sent() {
    let setup = Setup::new().await;
    let (family, owner) = (&setup.family, &setup.family.owner);
    setup.subscribe().await;
    let spec = from_value(json!({ "layout": "list" })).unwrap();
    let drawer = new_drawer(family, owner, Shared, spec).await;
    let due_on = Utc::now().date_naive() + Days::new(10);
    let due = ItemUpdate {
        due_on: Some(due_on.to_string()),
        remind_days_before: Some(Some(30)),
        ..titled("Car insurance")
    };
    add(family, owner, &drawer.id, due).await;
    assert!(setup.rounds(now()).await.is_empty());
    // It is in the inbox of the member, but not on its way to his app.
    let told = "SELECT COUNT(*) FROM inbox_items JOIN users ON users.id = user_id
        WHERE kind = 'drawer_due' AND name = 'Ion'";
    assert_eq!(family.app.number(told).await, 1);
    let deliveries = "SELECT COUNT(*) FROM event_deliveries";
    assert_eq!(family.app.number(deliveries).await, 0);

    let request = json!({
        "name": "inbox.item_created", "arguments": { "kinds": ["drawer_due"] },
        "delivery": { "mode": "webhook", "url": URL, "secret": secret(1) },
    });
    let ion = setup.client(&setup.ion);
    let refused = ion.request("events/subscribe", request).await;
    assert_eq!(refused["error"]["code"], -32602, "{refused}");
    assert_eq!(setup.subscriptions().await, 1);
}
