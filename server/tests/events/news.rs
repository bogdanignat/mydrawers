//! What counts as new.

use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};

use chrono::DateTime;
use mydrawers::{
    db::now,
    events::round,
    repo::event_subscriptions,
    tasks::{
        inbox, lists,
        model::{Reminder, TaskUpdate, Visibility},
        people, service,
    },
};
use rmcp::serde_json::json;
use sqlx::sqlite::SqlitePoolOptions;

use crate::helpers::{Setup, body, status};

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
    let list = lists::create(db, member, "Own", Visibility::Private, Vec::new());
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

#[tokio::test]
async fn reminders_are_sent_when_their_moment_comes() {
    let setup = Setup::new().await;
    remind_twice(&setup).await;
    let eleven = ELEVEN;
    // Nobody had read the inbox since the first reminder came, so it is not there yet.
    setup.subscribe_at(eleven, json!({}), 1).await.unwrap();
    assert!(setup.rounds(eleven).await.is_empty());
    assert!(setup.rounds(eleven + 3599).await.is_empty());
    let sent = setup.rounds(eleven + 3600).await;
    assert_eq!(sent.len(), 1);
    let data = &body(&sent[0])["data"];
    assert_eq!(data["kind"], "reminder");
    assert_eq!(data["at"], "2099-01-05T12:00:00Z");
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

#[tokio::test]
async fn nothing_is_written_without_subscriptions() {
    let setup = Setup::new().await;
    setup.share("Shopping").await;
    // SQLite counts the changes of each connection.
    let options = (*setup.family.db().connect_options()).clone();
    let one = SqlitePoolOptions::new().max_connections(1);
    let db = one.connect_with(options).await.unwrap();
    let post = &setup.family.app.state.post_webhook;
    assert!(!round::run(&db, post, now).await.unwrap());
    let changes = sqlx::query_scalar("SELECT total_changes()");
    let changes: i64 = changes.fetch_one(&db).await.unwrap();
    assert_eq!(changes, 0);
}
