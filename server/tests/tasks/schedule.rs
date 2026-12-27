use mydrawers::tasks::{
    Result,
    model::{Field, Task, TaskUpdate, Visibility::Private},
    people, service,
};

use crate::{
    common::family::Family,
    helpers::{new_list, outcome, titled},
};

fn at(day: &str, time: &str) -> TaskUpdate {
    TaskUpdate {
        due_on: Some(day.to_owned()),
        due_time: Some(time.to_owned()),
        ..TaskUpdate::default()
    }
}

async fn create(family: &Family, list: &str, when: TaskUpdate) -> Result<Task> {
    let title = titled("Dentist").title;
    let new = vec![TaskUpdate { title, ..when }];
    let created = service::create(family.db(), &family.owner, list, new).await;
    created.map(|mut created| created.remove(0).task)
}

fn starts_at(task: &Task) -> String {
    let moment = task.content.schedule.starts_at();
    moment.unwrap().to_rfc3339()
}

#[tokio::test]
async fn a_time_needs_the_time_zone_of_the_user() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &[]).await.id;
    let refused = create(&family, &list, at("2027-01-15", "09:00")).await;
    assert_eq!(outcome(refused), "no time zone");
    for wrong in ["", "Bucharest", "Europe/Nowhere", "+02:00"] {
        let refused = people::set_timezone(db, owner, wrong).await;
        assert_eq!(outcome(refused), "invalid", "{wrong:?}");
    }

    let profile = people::set_timezone(db, owner, "Europe/Bucharest").await;
    assert_eq!(
        profile.unwrap().timezone.as_deref(),
        Some("Europe/Bucharest")
    );
    let task = create(&family, &list, at("2027-01-15", "09:00")).await;
    let task = task.unwrap();
    assert_eq!(starts_at(&task), "2027-01-15T09:00:00+02:00");

    // A new profile does not move the task, not even when only its day changes.
    let moved = people::set_timezone(db, owner, "America/New_York").await;
    moved.unwrap();
    let day = TaskUpdate {
        due_on: Some("2027-07-15".to_owned()),
        ..TaskUpdate::default()
    };
    let task = service::update(db, owner, &task.id, 1, day).await.unwrap();
    assert_eq!(starts_at(&task), "2027-07-15T09:00:00+03:00");
    let time = TaskUpdate {
        due_time: Some("10:00".to_owned()),
        ..TaskUpdate::default()
    };
    let task = service::update(db, owner, &task.id, 2, time).await.unwrap();
    assert_eq!(starts_at(&task), "2027-07-15T10:00:00-04:00");
}

#[tokio::test]
async fn times_around_clock_changes() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &[]).await.id;
    let set = people::set_timezone(db, owner, "Europe/Bucharest").await;
    set.unwrap();

    let skipped = create(&family, &list, at("2027-03-28", "03:30")).await;
    let message = skipped.unwrap_err().to_string();
    assert!(message.contains("does not exist"), "{message}");
    let task = create(&family, &list, at("2027-03-27", "03:30")).await;
    let day = TaskUpdate {
        due_on: Some("2027-03-28".to_owned()),
        ..TaskUpdate::default()
    };
    let moved = service::update(db, owner, &task.unwrap().id, 1, day).await;
    assert_eq!(outcome(moved), "invalid");

    let twice = create(&family, &list, at("2027-10-31", "03:30")).await;
    assert_eq!(starts_at(&twice.unwrap()), "2027-10-31T03:30:00+03:00");
}

#[tokio::test]
async fn clearing_takes_what_depends_on_the_field() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &[]).await.id;
    let set = people::set_timezone(db, owner, "Europe/Bucharest").await;
    set.unwrap();
    let whole = || TaskUpdate {
        duration_minutes: Some(30),
        ..at("2027-01-15", "09:00")
    };
    let day = Some("2027-01-15".to_owned());
    let time = Some("09:00".to_owned());
    for (field, expected) in [
        (Field::Due, (None, None, None)),
        (Field::Time, (day.clone(), None, None)),
        (Field::Duration, (day, time, None)),
    ] {
        let task = create(&family, &list, whole()).await.unwrap();
        let clear = |update| TaskUpdate {
            clear: vec![field],
            ..update
        };
        let both = service::update(db, owner, &task.id, 1, clear(whole())).await;
        assert_eq!(outcome(both), "invalid", "{field:?}");
        let cleared = service::update(db, owner, &task.id, 1, clear(TaskUpdate::default())).await;
        let schedule = cleared.unwrap().content.schedule;
        assert_eq!(schedule.timezone.is_some(), schedule.due_time.is_some());
        let left = (
            schedule.due_on,
            schedule.due_time,
            schedule.duration_minutes,
        );
        assert_eq!(left, expected, "{field:?}");
    }

    let time_only = TaskUpdate {
        due_on: None,
        ..at("", "09:00")
    };
    let duration_only = TaskUpdate {
        due_time: None,
        ..whole()
    };
    let too_long = TaskUpdate {
        duration_minutes: Some(1441),
        ..whole()
    };
    for wrong in [time_only, duration_only, too_long] {
        let refused = create(&family, &list, wrong).await;
        assert_eq!(outcome(refused), "invalid");
    }
}
