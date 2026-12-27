//! What counts as new.

use mydrawers::{
    db::now,
    events::round,
    tasks::{
        inbox, lists,
        model::{Reminder, TaskUpdate, Visibility},
        people, service,
    },
};
use rmcp::serde_json::json;
use sqlx::sqlite::SqlitePoolOptions;

use crate::helpers::{Setup, body};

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
    let inbox = inbox::read(setup.family.db(), &setup.family.member, now()).await;
    let newest = &inbox.unwrap().items[0];
    assert_eq!(newest.list_id, after.id);
    assert_eq!(body(&sent[0])["data"]["item_id"], newest.id);
    // Not even when it is refreshed.
    setup.subscribe().await;
    assert!(setup.rounds(now() + 60).await.is_empty());
}

#[tokio::test]
async fn reminders_are_sent_when_their_moment_comes() {
    let setup = Setup::new().await;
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
    // 2099-01-05T11:00:00Z
    let eleven = 4_071_294_000;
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

#[tokio::test]
async fn nothing_is_written_without_subscriptions() {
    let setup = Setup::new().await;
    setup.share("Shopping").await;
    // SQLite counts the changes of each connection.
    let options = (*setup.family.db().connect_options()).clone();
    let one = SqlitePoolOptions::new().max_connections(1);
    let db = one.connect_with(options).await.unwrap();
    let post = &setup.family.app.state.post_webhook;
    assert!(!round::run(&db, post, now()).await.unwrap());
    let changes = sqlx::query_scalar("SELECT total_changes()");
    let changes: i64 = changes.fetch_one(&db).await.unwrap();
    assert_eq!(changes, 0);
}
