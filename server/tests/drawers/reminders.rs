//! The dates of items in the inboxes of those who see their drawers.

use std::sync::Arc;

use chrono::{DateTime, Days, Utc};
use mydrawers::{
    config::Module,
    drawers::{
        items,
        model::{
            Actor, Item, ItemUpdate,
            Visibility::{Private, Shared},
        },
    },
    tasks::{
        inbox::{self, Kind},
        lists,
        model::{ListKind, Reminder, TaskUpdate},
        people, service,
    },
};
use serde_json::{Value, json};

use crate::{
    add,
    common::{config, drawers::share_with, family::Family, mcp::Client},
    drawer, outcome, titled,
};

const DUE: &str = "2099-03-10";
/// 09:00 in UTC, 30 days before `DUE`.
const MORNING: &str = "2099-02-08T09:00:00Z";
const DAY_SECONDS: i64 = 24 * 60 * 60;

fn unix(moment: &str) -> i64 {
    DateTime::parse_from_rfc3339(moment).unwrap().timestamp()
}

fn due(day: &str, remind_days_before: i64) -> ItemUpdate {
    ItemUpdate {
        due_on: Some(day.to_owned()),
        remind_days_before: Some(Some(remind_days_before)),
        ..titled("Car insurance")
    }
}

/// An item of the owner in a shared drawer.
async fn insurance(family: &Family) -> Item {
    let drawer = drawer(family, &family.owner, Shared).await;
    add(family, &family.owner, &drawer.id, due(DUE, 30)).await
}

/// The inbox at a moment: only the ids, because nothing else but items of drawers is in it.
async fn told(family: &Family, actor: &Actor, moment: i64) -> Vec<String> {
    let inbox = inbox::read(family.db(), actor, None, &Kind::ALL, moment)
        .await
        .unwrap();
    assert!(inbox.items.iter().all(|item| item.kind == Kind::DrawerDue));
    inbox.items.into_iter().map(|item| item.id).collect()
}

/// The owner; the others have no time zone.
async fn in_bucharest(family: &Family) {
    let set = people::set_timezone(family.db(), &family.owner, "Europe/Bucharest").await;
    set.unwrap();
}

async fn set_since(family: &Family, moment: &str) {
    sqlx::query("UPDATE drawer_items SET remind_since = ?")
        .bind(unix(moment))
        .execute(family.db())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_reminder_needs_a_date_and_a_number_of_days_within_a_year() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let drawer = drawer(&family, owner, Private).await;
    for (days, expected) in [(0, "ok"), (365, "ok"), (-1, "invalid"), (366, "invalid")] {
        let created = items::create(db, owner, &drawer.id, vec![due(DUE, days)]).await;
        assert_eq!(outcome(created), expected, "{days}");
    }
    let undated = ItemUpdate {
        due_on: None,
        ..due(DUE, 30)
    };
    let created = items::create(db, owner, &drawer.id, vec![undated]).await;
    assert_eq!(outcome(created), "invalid");

    let item = add(&family, owner, &drawer.id, titled("Passport")).await;
    let reminder = |days| ItemUpdate {
        remind_days_before: Some(days),
        ..ItemUpdate::default()
    };
    let refused = items::update(db, owner, &item.id, 1, reminder(Some(30))).await;
    assert_eq!(outcome(refused), "invalid");
    let set = items::update(db, owner, &item.id, 1, due(DUE, 30)).await;
    assert_eq!(set.unwrap().content.remind_days_before, Some(30));
    let removed = items::update(db, owner, &item.id, 2, reminder(None)).await;
    let removed = removed.unwrap();
    assert_eq!(removed.content.due_on.as_deref(), Some(DUE));
    assert_eq!(
        (removed.content.remind_days_before, removed.remind_since),
        (None, None)
    );
}

#[tokio::test]
async fn a_reminder_goes_with_its_date_and_counts_from_their_last_change() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let item = insurance(&family).await;
    assert!(item.remind_since.is_some());
    let old = "2026-01-01T00:00:00Z";
    set_since(&family, old).await;

    let renamed = items::update(db, owner, &item.id, 1, titled("Warranty")).await;
    assert_eq!(renamed.unwrap().remind_since, Some(unix(old)));
    let later = ItemUpdate {
        due_on: Some("2099-04-10".to_owned()),
        ..ItemUpdate::default()
    };
    let later = items::update(db, owner, &item.id, 2, later).await.unwrap();
    assert_eq!(later.content.remind_days_before, Some(30));
    assert!(later.remind_since > Some(unix(old)));

    // What a form sends that knows nothing about reminders.
    let undated = ItemUpdate {
        due_on: Some(String::new()),
        ..titled("Warranty")
    };
    let undated = items::update(db, owner, &item.id, 3, undated).await;
    let undated = undated.unwrap();
    assert_eq!(undated.content.due_on, None);
    assert_eq!(
        (undated.content.remind_days_before, undated.remind_since),
        (None, None)
    );
}

#[tokio::test]
async fn everyone_who_sees_the_drawer_is_told_once_in_his_own_morning() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    in_bucharest(&family).await;
    let item = insurance(&family).await;
    share_with(&family, &item.drawer_id, &[member]).await;

    let morning = unix(MORNING);
    // Two hours ahead of UTC, the time zone of those who have not set one.
    let earlier = morning - 2 * 60 * 60;
    assert!(told(&family, owner, earlier - 1).await.is_empty());
    let first = told(&family, owner, earlier).await;
    assert_eq!(first.len(), 1);
    assert!(told(&family, member, morning - 1).await.is_empty());
    assert_eq!(told(&family, member, morning).await.len(), 1);
    for later in [morning, morning + DAY_SECONDS] {
        inbox::collect(db, None, &Module::ALL, later).await.unwrap();
        assert_eq!(told(&family, owner, later).await, first);
    }
    // The admin does not see the drawer.
    assert!(told(&family, &family.admin, morning).await.is_empty());
    let items = "SELECT COUNT(*) FROM inbox_items";
    assert_eq!(family.app.number(items).await, 2);
}

#[tokio::test]
async fn the_morning_follows_summer_time() {
    let family = Family::new().await;
    let owner = &family.owner;
    in_bucharest(&family).await;
    let drawer = drawer(&family, owner, Private).await;
    add(&family, owner, &drawer.id, due("2099-07-10", 30)).await;
    // Three hours ahead of UTC.
    let morning = unix("2099-06-10T06:00:00Z");
    assert!(told(&family, owner, morning - 1).await.is_empty());
    assert_eq!(told(&family, owner, morning).await.len(), 1);
}

#[tokio::test]
async fn after_a_stop_of_more_than_two_weeks_it_is_too_late() {
    for (late, expected) in [(0, 1), (1, 0)] {
        let family = Family::new().await;
        insurance(&family).await;
        let moment = unix(MORNING) + 14 * DAY_SECONDS + late;
        let told = told(&family, &family.owner, moment).await;
        assert_eq!(told.len(), expected, "{late}");
    }
}

#[tokio::test]
async fn a_reminder_set_late_comes_at_once_unless_the_date_has_passed() {
    for (since, expected) in [
        // More than 14 days after the day of the reminder.
        ("2099-03-05T10:00:00Z", 1),
        ("2099-03-10T23:59:59Z", 1),
        ("2099-03-11T00:00:00Z", 0),
    ] {
        let family = Family::new().await;
        let owner = &family.owner;
        insurance(&family).await;
        set_since(&family, since).await;
        let since = unix(since);
        assert!(told(&family, owner, since - 1).await.is_empty(), "{since}");
        assert_eq!(told(&family, owner, since).await.len(), expected, "{since}");
    }
}

#[tokio::test]
async fn the_date_passes_at_midnight_in_the_time_zone_of_the_user() {
    for (day, since, expected) in [
        ("2099-03-10", "2099-03-10T21:59:59Z", 1),
        ("2099-03-10", "2099-03-10T23:30:00Z", 0),
        // Midnight comes an hour earlier in the summer.
        ("2099-07-10", "2099-07-10T20:59:59Z", 1),
        ("2099-07-10", "2099-07-10T21:30:00Z", 0),
    ] {
        let family = Family::new().await;
        let (owner, member) = (&family.owner, &family.member);
        in_bucharest(&family).await;
        let drawer = drawer(&family, owner, Shared).await;
        add(&family, owner, &drawer.id, due(day, 30)).await;
        set_since(&family, since).await;
        let since = unix(since);
        assert_eq!(told(&family, owner, since).await.len(), expected, "{since}");
        // In UTC it is still the same day.
        assert_eq!(told(&family, member, since).await.len(), 1, "{since}");
    }
}

#[tokio::test]
async fn the_newest_come_first_together_with_reminders_of_tasks() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    people::set_timezone(db, owner, "UTC").await.unwrap();
    let drawer = insurance(&family).await.drawer_id;
    let next_day = || due("2099-03-11", 30);
    add(&family, owner, &drawer, next_day()).await;
    let list = lists::create(db, owner, "Own", Private, ListKind::Todo, Vec::new());
    let list = list.await.unwrap().id;
    let task = TaskUpdate {
        title: Some("Call".to_owned()),
        due_on: Some("2099-02-08".to_owned()),
        due_time: Some("10:00".to_owned()),
        reminder: Some(Reminder::Before(0)),
        ..TaskUpdate::default()
    };
    service::create(db, owner, &list, vec![task]).await.unwrap();

    let (first, second) = (unix(MORNING), unix(MORNING) + DAY_SECONDS);
    let read = async || {
        let inbox = inbox::read(db, owner, None, &Kind::ALL, second)
            .await
            .unwrap();
        let items = inbox.items.iter();
        let items: Vec<_> = items.map(|item| (item.kind, item.at.timestamp())).collect();
        (items, inbox.truncated)
    };
    let newest = (Kind::DrawerDue, second);
    let task = (Kind::Reminder, first + 60 * 60);
    let expected = vec![newest, task, (Kind::DrawerDue, first)];
    assert_eq!(read().await, (expected, false));

    // With 102 in all, the two oldest are left out, also the one of the task.
    for count in [50, 49] {
        let more = (0..count).map(|_| next_day()).collect();
        items::create(db, owner, &drawer, more).await.unwrap();
    }
    assert_eq!(read().await, (vec![newest; 100], true));
}

#[tokio::test]
async fn a_confirmed_one_does_not_come_back_after_it_was_cleaned_up() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    insurance(&family).await;
    let morning = unix(MORNING);
    let ids = told(&family, owner, morning).await;
    assert_eq!(
        inbox::acknowledge(db, owner, &ids, &Kind::ALL)
            .await
            .unwrap(),
        ids
    );
    let kept = "SELECT COUNT(*) FROM inbox_items";
    for (days, left) in [(1, 1), (29, 1), (31, 0), (32, 0)] {
        let later = morning + days * DAY_SECONDS;
        assert!(told(&family, owner, later).await.is_empty(), "{days}");
        // Only the one of the owner: nobody else has read his inbox.
        assert_eq!(family.app.number(kept).await, left, "{days}");
    }
}

#[tokio::test]
async fn what_no_longer_holds_is_not_told() {
    let family = Family::new().await;
    let member = &family.member;
    let item = insurance(&family).await;
    let morning = unix(MORNING);
    let ids = told(&family, member, morning).await;
    for (change, back) in [
        (
            "UPDATE drawer_items SET trashed_at = 1",
            "UPDATE drawer_items SET trashed_at = NULL",
        ),
        (
            "UPDATE drawers SET trashed_at = 1",
            "UPDATE drawers SET trashed_at = NULL",
        ),
        (
            "UPDATE drawers SET visibility = 'private'",
            "UPDATE drawers SET visibility = 'shared'",
        ),
        (
            "UPDATE drawer_items SET due_on = '2099-03-11'",
            "UPDATE drawer_items SET due_on = '2099-03-10'",
        ),
        (
            "UPDATE drawer_items SET remind_days_before = 7",
            "UPDATE drawer_items SET remind_days_before = 30",
        ),
        (
            "UPDATE drawer_items SET remind_days_before = NULL, remind_since = NULL",
            "UPDATE drawer_items SET remind_days_before = 30, remind_since = 1",
        ),
    ] {
        family.app.execute(change).await;
        assert!(told(&family, member, morning).await.is_empty(), "{change}");
        family.app.execute(back).await;
        assert_eq!(told(&family, member, morning).await, ids, "{back}");
    }

    share_with(&family, &item.drawer_id, &[member]).await;
    assert_eq!(told(&family, member, morning).await, ids);
    share_with(&family, &item.drawer_id, &[]).await;
    assert!(told(&family, member, morning).await.is_empty());
}

#[tokio::test]
async fn a_disabled_user_is_not_told() {
    let family = Family::new().await;
    insurance(&family).await;
    let disable = "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'";
    family.app.execute(disable).await;
    let collected = inbox::collect(family.db(), None, &Module::ALL, unix(MORNING)).await;
    collected.unwrap();
    let names = "SELECT group_concat(name, ' ' ORDER BY name) FROM inbox_items
        JOIN users ON users.id = user_id";
    let names: String = sqlx::query_scalar(names)
        .fetch_one(family.db())
        .await
        .unwrap();
    assert_eq!(names, "Ana Maria");
}

#[tokio::test]
async fn an_app_sets_reads_and_removes_a_reminder() {
    let family = Family::new().await;
    let drawer = drawer(&family, &family.owner, Private).await.id;
    let client = Client::new(&family.app, &family.owner, "drawers:write tasks:write").await;
    let day = Utc::now().date_naive() + Days::new(10);
    let day = day.to_string();
    let new = json!({ "title": "Vehicle inspection", "due_on": day, "remind_days_before": 30 });
    let new = json!({ "drawer_id": drawer, "items": [new] });
    let created = client.ok("drawer_items_create", new).await;
    let id = &created["items"][0]["id"];
    let item = json!({ "drawer_id": drawer, "item_id": id });
    let read = client.ok("drawer_items_read", item.clone()).await;
    assert_eq!(read["remind_days_before"], 30);

    let inbox = client.ok("inbox_read", json!({})).await;
    let told = &inbox["items"][0];
    let expected = json!({
        "id": told["id"], "kind": "drawer_due", "at": told["at"], "drawer_id": drawer,
        "drawer": "Books", "item_id": id, "due_label": "Return by", "title": "Vehicle inspection",
        "day": day,
    });
    assert_eq!(*told, expected);

    let mut both = item.clone();
    both["expected_version"] = json!(1);
    both["remind_days_before"] = json!(7);
    both["clear"] = json!(["reminder"]);
    let refused = client.call("drawer_items_update", both).await;
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(refused.to_string().contains("not both"), "{refused}");

    // Still the first version: the refused one changed nothing.
    let mut clear = item;
    clear["expected_version"] = json!(1);
    clear["clear"] = json!(["reminder"]);
    let cleared = client.ok("drawer_items_update", clear).await;
    assert_eq!(cleared.get("remind_days_before"), None);
    assert_eq!(cleared["due_on"], day);
    let inbox = client.ok("inbox_read", json!({})).await;
    assert_eq!(inbox["items"], json!([]));
}

/// Something new for the member from a list and from a drawer.
async fn news(family: &Family) {
    let (db, owner) = (family.db(), &family.owner);
    let list = lists::create(db, owner, "Trip", Shared, ListKind::Todo, Vec::new());
    list.await.unwrap();
    let drawer = drawer(family, owner, Shared).await;
    let day = Utc::now().date_naive() + Days::new(10);
    add(family, owner, &drawer.id, due(&day.to_string(), 30)).await;
}

/// The ids and the kinds in the inbox of the member, sorted by kind.
async fn seen(client: &Client<'_>) -> Vec<(String, String)> {
    let inbox = client.ok("inbox_read", json!({})).await;
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let items = inbox["items"].as_array().unwrap().iter();
    let mut items: Vec<_> = items
        .map(|item| (text(&item["kind"]), text(&item["id"])))
        .collect();
    items.sort();
    items
}

fn kinds(items: &[(String, String)]) -> Vec<&str> {
    items.iter().map(|(kind, _)| kind.as_str()).collect()
}

const DRAWERS_IN_INBOX: &str = "SELECT COUNT(*) FROM inbox_items WHERE kind = 'drawer_due'";

#[tokio::test]
async fn an_app_reads_and_confirms_only_what_belongs_to_its_modules() {
    let both = &["drawer_due", "list_shared"][..];
    for (scopes, reads, confirms) in [
        ("tasks:read drawers:read", both, &[][..]),
        ("tasks:write drawers:write", both, both),
        ("tasks:write drawers:read", both, &["list_shared"]),
        ("tasks:read drawers:write", both, &["drawer_due"]),
        ("tasks:write", &["list_shared"], &["list_shared"]),
        ("drawers:write", &["drawer_due"], &["drawer_due"]),
        ("tasks:read", &["list_shared"], &[]),
        ("drawers:read", &["drawer_due"], &[]),
    ] {
        let family = Family::new().await;
        news(&family).await;
        let client = Client::new(&family.app, &family.member, scopes).await;
        assert_eq!(kinds(&seen(&client).await), reads, "{scopes}");
        let collected = i64::from(reads.contains(&"drawer_due"));
        assert_eq!(family.app.number(DRAWERS_IN_INBOX).await, collected);

        let everything = Client::new(&family.app, &family.member, "tasks:read drawers:read").await;
        let all = seen(&everything).await;
        assert_eq!(kinds(&all), both, "{scopes}");
        for (kind, id) in &all {
            let one = client.ok("inbox_read", json!({ "id": id })).await;
            let found = one["items"].as_array().unwrap().len();
            assert_eq!(found, usize::from(reads.contains(&&**kind)), "{scopes}");
        }
        let ids: Vec<_> = all.iter().map(|(_, id)| id).collect();
        let ids = json!({ "ids": ids });
        if confirms.is_empty() {
            let refused = client.refused("inbox_acknowledge", ids).await;
            assert!(refused.contains("can only read the inbox"), "{refused}");
        } else {
            let confirmed = client.ok("inbox_acknowledge", ids).await;
            let expected = all.iter().filter(|(kind, _)| confirms.contains(&&**kind));
            let expected: Vec<_> = expected.map(|(_, id)| id).collect();
            assert_eq!(confirmed, json!({ "ids": expected }), "{scopes}");
        }
        let left = seen(&everything).await;
        let expected = both.iter().filter(|kind| !confirms.contains(kind));
        assert_eq!(
            kinds(&left),
            expected.copied().collect::<Vec<_>>(),
            "{scopes}"
        );
    }
}

#[tokio::test]
async fn a_disabled_module_has_nothing_in_the_inbox() {
    for (modules, expected, collected) in
        [("tasks", "list_shared", 0), ("drawers", "drawer_due", 1)]
    {
        let mut family = Family::new().await;
        family.app.state.config = Arc::new(config(&[("MYDRAWERS_MODULES", modules)]));
        news(&family).await;
        let scopes = "tasks:write drawers:write";
        let client = Client::new(&family.app, &family.member, scopes).await;
        let items = seen(&client).await;
        assert_eq!(kinds(&items), [expected]);
        assert_eq!(family.app.number(DRAWERS_IN_INBOX).await, collected);

        // Also not what was collected while it was enabled.
        let member = &family.member;
        let all = inbox::read(
            family.db(),
            member,
            None,
            &Kind::ALL,
            Utc::now().timestamp(),
        )
        .await;
        let ids: Vec<_> = all.unwrap().items.into_iter().map(|item| item.id).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(kinds(&seen(&client).await), [expected]);
        let confirmed = client.ok("inbox_acknowledge", json!({ "ids": ids })).await;
        assert_eq!(confirmed, json!({ "ids": [items[0].1] }));
    }
}
