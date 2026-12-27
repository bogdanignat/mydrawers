//! Reminders. The days are far away, so that nothing had started when the tests save the tasks.

use chrono::DateTime;
use mydrawers::{
    db::now,
    tasks::{
        inbox::{self, Item, Kind},
        lists,
        model::{
            Actor, Field, ListUpdate, Reminder, State, TaskUpdate,
            Visibility::{Private, Shared},
        },
        people, service,
        status::{self, Change},
    },
};

use crate::{
    common::family::Family,
    helpers::{add, assigned, daily, dated, mark, new_list, outcome, titled},
};

const DAY: &str = "2099-01-05";
/// 18:00 in Bucharest.
const EVENING: &str = "2099-01-05T16:00:00Z";
const DAY_SECONDS: i64 = 24 * 60 * 60;

fn unix(moment: &str) -> i64 {
    DateTime::parse_from_rfc3339(moment).unwrap().timestamp()
}

/// The reminders of a user at a moment.
async fn read(family: &Family, actor: &Actor, moment: &str) -> Vec<Item> {
    let inbox = inbox::read(family.db(), actor, None, unix(moment))
        .await
        .unwrap();
    assert!(inbox.items.iter().all(|item| item.kind == Kind::Reminder));
    inbox.items
}

fn titles(items: &[Item]) -> Vec<&str> {
    let titles = items.iter().map(|item| &*item.task.as_ref().unwrap().title);
    titles.collect()
}

fn before(minutes: i64, new: TaskUpdate) -> TaskUpdate {
    TaskUpdate {
        reminder: Some(Reminder::Before(minutes)),
        ..new
    }
}

fn at(time: &str, new: TaskUpdate) -> TaskUpdate {
    TaskUpdate {
        reminder: Some(Reminder::At(time.to_owned())),
        ..new
    }
}

/// Comes an hour before `EVENING`.
fn dentist() -> TaskUpdate {
    before(60, dated("Dentist", DAY, Some("18:00")))
}

fn clear(field: Field) -> TaskUpdate {
    TaskUpdate {
        clear: vec![field],
        ..TaskUpdate::default()
    }
}

async fn in_bucharest() -> Family {
    let family = Family::new().await;
    for actor in [&family.owner, &family.member] {
        let set = people::set_timezone(family.db(), actor, "Europe/Bucharest").await;
        set.unwrap();
    }
    family
}

async fn acknowledge(family: &Family, actor: &Actor, items: &[Item]) {
    let ids: Vec<_> = items.iter().map(|item| item.id.clone()).collect();
    let done = inbox::acknowledge(family.db(), actor, &ids).await;
    done.unwrap();
}

#[tokio::test]
async fn a_time_a_day_and_a_series_are_announced_once() {
    let family = in_bucharest().await;
    let owner = &family.owner;
    let list = new_list(&family, Private, &[]).await.id;
    let pills = TaskUpdate {
        repeat: daily(),
        ..before(0, dated("Pills", "2099-01-04", Some("21:00")))
    };
    for new in [pills, at("08:30", dated("Bins", DAY, None)), dentist()] {
        add(&family, owner, &list, new).await;
    }
    let early = read(&family, owner, "2099-01-05T06:29:59Z").await;
    assert_eq!(titles(&early), ["Pills"]);
    let (one, other) = tokio::join!(read(&family, owner, EVENING), read(&family, owner, EVENING));
    assert_eq!(titles(&one), ["Dentist", "Bins", "Pills"]);
    let ids = |items: &[Item]| {
        let ids = items.iter().map(|item| item.id.clone());
        ids.collect::<Vec<_>>()
    };
    assert_eq!(ids(&one), ids(&other));

    let about: Vec<_> = one
        .iter()
        .rev()
        .map(|item| item.task.as_ref().unwrap())
        .collect();
    assert_eq!(about[0].occurs_on.as_deref(), Some("2099-01-04"));
    assert_eq!(about[1].day.unwrap().to_string(), DAY);
    assert!(about[1].starts_at.is_none() && about[1].occurs_on.is_none());
    let starts_at = about[2].starts_at.unwrap().to_rfc3339();
    assert_eq!(starts_at, "2099-01-05T18:00:00+02:00");
    assert_eq!(one[0].at.to_rfc3339(), "2099-01-05T17:00:00+02:00");

    acknowledge(&family, owner, &one).await;
    assert!(read(&family, owner, EVENING).await.is_empty());
    let night = read(&family, owner, "2099-01-05T19:00:00Z").await;
    assert_eq!(titles(&night), ["Pills"]);
    let day = night[0].task.as_ref().unwrap().day.unwrap();
    assert_eq!(day.to_string(), DAY);
}

#[tokio::test]
async fn after_a_stop_only_the_last_24_hours_are_announced() {
    let family = in_bucharest().await;
    let owner = &family.owner;
    let list = new_list(&family, Private, &[]).await.id;
    let pills = TaskUpdate {
        repeat: daily(),
        ..before(0, dated("Pills", DAY, Some("08:00")))
    };
    add(&family, owner, &list, pills).await;
    assert_eq!(read(&family, owner, EVENING).await.len(), 1);
    // For all users, as when they are delivered.
    let later = unix("2099-01-08T16:00:00Z");
    inbox::collect(family.db(), None, later).await.unwrap();
    let days: Vec<String> = sqlx::query_scalar("SELECT occurs_on FROM inbox_items ORDER BY id")
        .fetch_all(family.db())
        .await
        .unwrap();
    assert_eq!(days, [DAY, "2099-01-08"]);
    // What is older than 30 days is deleted.
    let much_later = read(&family, owner, "2099-03-01T16:00:00Z").await;
    assert_eq!(much_later.len(), 1);
}

#[tokio::test]
async fn what_had_started_when_it_was_saved_is_not_announced() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    people::set_timezone(db, owner, "UTC").await.unwrap();
    let list = new_list(&family, Private, &[]).await.id;
    let gym = TaskUpdate {
        repeat: daily(),
        ..before(0, dated("Gym", "2026-01-01", Some("00:00")))
    };
    let gym = add(&family, owner, &list, gym).await;
    let saved = now();
    let today = inbox::read(db, owner, None, saved).await.unwrap();
    assert!(today.items.is_empty());
    let tomorrow = inbox::read(db, owner, None, saved + DAY_SECONDS)
        .await
        .unwrap();
    assert_eq!(tomorrow.items.len(), 1);
    // The same for a new reminder of an old task.
    let bins = add(&family, owner, &list, dated("Bins", "2026-01-01", None)).await;
    let update = TaskUpdate {
        repeat: daily(),
        ..at("00:00", TaskUpdate::default())
    };
    service::update(db, owner, &bins, 1, update).await.unwrap();
    status::change(db, owner, &[gym], Change::Trash)
        .await
        .unwrap();
    let today = inbox::read(db, owner, None, now()).await.unwrap();
    assert!(today.items.is_empty());
}

#[tokio::test]
async fn it_goes_when_there_is_nothing_left_to_remind_of() {
    let family = in_bucharest().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let list = new_list(&family, Shared, &[]).await.id;
    for change in [Change::Complete, Change::Trash] {
        let id = add(&family, owner, &list, dentist()).await;
        assert_eq!(read(&family, member, EVENING).await.len(), 1);
        status::change(db, owner, &[id], change).await.unwrap();
        assert!(read(&family, member, EVENING).await.is_empty());
        assert_eq!(rows(&family).await, 0, "{change:?}");
    }

    let series = TaskUpdate {
        repeat: daily(),
        ..dentist()
    };
    let series = add(&family, owner, &list, series).await;
    for state in [State::Done, State::Skipped] {
        assert_eq!(read(&family, member, EVENING).await.len(), 1);
        mark(&family, owner, &series, DAY, state).await.unwrap();
        assert!(read(&family, member, EVENING).await.is_empty());
        mark(&family, owner, &series, DAY, State::Open)
            .await
            .unwrap();
    }

    assert_eq!(read(&family, member, EVENING).await.len(), 1);
    let archive = ListUpdate {
        name: None,
        archived: Some(true),
    };
    lists::update(db, owner, &list, 1, archive).await.unwrap();
    assert!(read(&family, member, EVENING).await.is_empty());
}

async fn rows(family: &Family) -> i64 {
    family.app.number("SELECT COUNT(*) FROM inbox_items").await
}

#[tokio::test]
async fn it_follows_the_changes_of_the_task() {
    let family = in_bucharest().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let list = new_list(&family, Shared, &[]).await.id;
    let id = add(&family, owner, &list, dentist()).await;
    let first = read(&family, owner, EVENING).await.remove(0).id;
    let renamed = titled("Dentist, with the X-ray");
    service::update(db, owner, &id, 1, renamed).await.unwrap();
    let same = read(&family, owner, EVENING).await;
    assert_eq!(same[0].id, first);
    assert_eq!(titles(&same), ["Dentist, with the X-ray"]);

    // Moved later: also for who had already confirmed it.
    acknowledge(&family, owner, &same).await;
    assert_eq!(read(&family, member, EVENING).await.len(), 1);
    let later = TaskUpdate {
        due_time: Some("20:00".to_owned()),
        ..TaskUpdate::default()
    };
    service::update(db, owner, &id, 2, later).await.unwrap();
    for actor in [owner, member] {
        assert!(read(&family, actor, EVENING).await.is_empty());
        let moved = read(&family, actor, "2099-01-05T17:00:00Z").await;
        assert_eq!(moved[0].at.to_rfc3339(), "2099-01-05T19:00:00+02:00");
        assert_eq!(moved.len(), 1);
    }

    let night = "2099-01-05T18:00:00Z";
    let theirs = assigned(TaskUpdate::default(), member);
    service::update(db, owner, &id, 3, theirs).await.unwrap();
    assert!(read(&family, owner, night).await.is_empty());
    assert_eq!(read(&family, member, night).await.len(), 1);
    // Private again, so it is the owner's.
    let private = lists::set_visibility(db, owner, &list, 1, Private).await;
    private.unwrap();
    assert!(read(&family, member, night).await.is_empty());
    assert_eq!(read(&family, owner, night).await.len(), 1);

    service::update(db, owner, &id, 5, clear(Field::Reminder))
        .await
        .unwrap();
    assert!(read(&family, owner, night).await.is_empty());
}

#[tokio::test]
async fn only_active_users_who_see_the_task_are_reminded() {
    let family = in_bucharest().await;
    let owner = &family.owner;
    let shared = new_list(&family, Shared, &[]).await.id;
    let private = new_list(&family, Private, &[]).await.id;
    let named = |title: &str| TaskUpdate {
        title: Some(title.to_owned()),
        ..dentist()
    };
    add(&family, owner, &shared, named("All")).await;
    add(
        &family,
        owner,
        &shared,
        assigned(named("Ion"), &family.member),
    )
    .await;
    add(
        &family,
        owner,
        &shared,
        assigned(named("Maria"), &family.admin),
    )
    .await;
    add(&family, owner, &private, named("Private")).await;
    let disable = "UPDATE users SET disabled_at = 1 WHERE role = 'admin'";
    family.app.execute(disable).await;

    let collected = inbox::collect(family.db(), None, unix(EVENING)).await;
    collected.unwrap();
    let reminded: Vec<(String, String)> = sqlx::query_as(
        "SELECT users.name, tasks.title FROM inbox_items JOIN users ON users.id = user_id
         JOIN tasks ON tasks.id = task_id ORDER BY users.name, tasks.title",
    )
    .fetch_all(family.db())
    .await
    .unwrap();
    let reminded: Vec<_> = reminded
        .iter()
        .map(|(who, what)| (&**who, &**what))
        .collect();
    let expected = [
        ("Ana", "All"),
        ("Ana", "Private"),
        ("Ion", "All"),
        ("Ion", "Ion"),
    ];
    assert_eq!(reminded, expected);
    let inbox = read(&family, &family.member, EVENING).await;
    let mut titles = titles(&inbox);
    titles.sort();
    assert_eq!(titles, ["All", "Ion"]);
}

#[tokio::test]
async fn a_reminder_fits_the_schedule_and_the_other_way_round() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &[]).await.id;
    let day = || dated("Bins", DAY, None);
    let create = async |new| {
        let created = service::create(db, owner, &list, vec![new]).await;
        created.map(|mut created| created.remove(0))
    };
    assert_eq!(outcome(create(at("08:30", day())).await), "no time zone");
    people::set_timezone(db, owner, "Europe/Bucharest")
        .await
        .unwrap();
    let time = || dated("Dentist", DAY, Some("18:00"));
    for wrong in [
        at("08:30", titled("Bins")),
        before(10, day()),
        at("08:30", time()),
        at("8:30", day()),
        before(-1, time()),
        before(1441, time()),
    ] {
        let label = format!("{wrong:?}");
        assert_eq!(outcome(create(wrong).await), "invalid", "{label}");
    }

    let bins = create(at("08:30", day())).await.unwrap().task;
    let schedule = &bins.content.schedule;
    assert_eq!(schedule.timezone.as_deref(), Some("Europe/Bucharest"));
    assert!(schedule.starts_at().is_none());
    // The same task, whatever its reminder.
    assert!(create(day()).await.unwrap().existed);
    let timed = TaskUpdate {
        due_time: Some("18:00".to_owned()),
        ..TaskUpdate::default()
    };
    let refused = service::update(db, owner, &bins.id, 1, timed.clone()).await;
    assert_eq!(outcome(refused), "invalid");
    let timed = service::update(db, owner, &bins.id, 1, before(10, timed)).await;
    let timed = timed.unwrap().content.schedule;
    assert_eq!(timed.reminder, Some(Reminder::Before(10)));
    let untimed = service::update(db, owner, &bins.id, 2, clear(Field::Time)).await;
    let untimed = untimed.unwrap().content.schedule;
    assert_eq!((untimed.reminder, untimed.timezone), (None, None));

    let morning = || at("08:30", TaskUpdate::default());
    let set = service::update(db, owner, &bins.id, 3, morning()).await;
    set.unwrap();
    // It has no time, so there is nothing to clear.
    let same = service::update(db, owner, &bins.id, 4, clear(Field::Time)).await;
    assert_eq!(same.unwrap().version, 4);
    let undated = service::update(db, owner, &bins.id, 4, clear(Field::Due)).await;
    assert_eq!(undated.unwrap().content.schedule, Default::default());
}
