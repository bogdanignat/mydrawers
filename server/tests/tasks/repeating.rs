use chrono::Weekday::{Fri, Mon, Tue, Wed};
use mydrawers::tasks::{
    lists,
    model::{
        Every, Field, ListUpdate, Occurrence, Repeat, State, TaskUpdate,
        Visibility::{Private, Shared},
    },
    occurrences, people, service,
    status::{self, Change},
};

use crate::{
    common::family::Family,
    helpers::{add, daily, dated, mark, new_list, open, outcome, titled, weekly},
};

fn repeating(repeat: Option<Repeat>) -> TaskUpdate {
    TaskUpdate {
        repeat,
        ..TaskUpdate::default()
    }
}

fn clear(field: Field) -> TaskUpdate {
    TaskUpdate {
        clear: vec![field],
        ..TaskUpdate::default()
    }
}

/// Every marked day, with its state and who marked it.
async fn marks(family: &Family) -> Vec<(String, String, String)> {
    let sql = "SELECT occurs_on, state, users.name FROM task_occurrences
        JOIN users ON users.id = marked_by ORDER BY occurs_on";
    sqlx::query_as(sql).fetch_all(family.db()).await.unwrap()
}

#[tokio::test]
async fn a_rule_that_makes_no_sense_is_refused() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &[]).await.id;
    let on_daily = weekly(&[Mon], None).map(|repeat| Repeat {
        every: Every::Daily,
        ..repeat
    });
    // 2027-01-04 is a Monday.
    for (repeat, expected) in [
        (weekly(&[Mon], Some("2027-01-04")), "ok"),
        (weekly(&[Mon], Some("2027-01-03")), "invalid"),
        (weekly(&[Mon], Some("soon")), "invalid"),
        (weekly(&[Fri], Some("2027-01-07")), "invalid"),
        (weekly(&[], None), "invalid"),
        (on_daily, "invalid"),
    ] {
        let label = format!("{repeat:?}");
        let new = TaskUpdate {
            repeat,
            ..dated("Gym", "2027-01-04", None)
        };
        let created = service::create(db, owner, &list, vec![new]).await;
        assert_eq!(outcome(created), expected, "{label}");
    }
    let undated = TaskUpdate {
        repeat: daily(),
        ..titled("Gym")
    };
    let refused = service::create(db, owner, &list, vec![undated]).await;
    assert_eq!(outcome(refused), "invalid");
}

#[tokio::test]
async fn only_an_equal_schedule_is_a_double() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &[]).await.id;
    for zone in ["Europe/Bucharest", "Europe/Paris"] {
        people::set_timezone(db, owner, zone).await.unwrap();
        let gym = |title, day, time, repeat| TaskUpdate {
            repeat,
            ..dated(title, day, time)
        };
        let all = vec![
            gym("Gym", "2027-01-04", Some("18:00"), None),
            gym("Gym", "2027-01-05", Some("18:00"), None),
            gym("Gym", "2027-01-04", Some("19:00"), None),
            gym("Gym", "2027-01-04", Some("18:00"), daily()),
            gym("Gym", "2027-01-04", Some("18:00"), weekly(&[Mon], None)),
            gym("Swimming", "2027-01-04", Some("18:00"), None),
        ];
        for existed in [false, true] {
            let created = service::create(db, owner, &list, all.clone()).await;
            let created = created.unwrap();
            assert!(created.iter().all(|one| one.existed == existed), "{zone}");
        }
    }
}

#[tokio::test]
async fn a_day_is_marked_and_opened_again_without_a_new_version() {
    let family = Family::new().await;
    let (owner, member) = (&family.owner, &family.member);
    let list = new_list(&family, Shared, &[]).await.id;
    let new = TaskUpdate {
        repeat: weekly(&[Mon, Wed], Some("2027-01-11")),
        ..dated("Gym", "2027-01-04", None)
    };
    let gym = add(&family, owner, &list, new).await;

    let row =
        |state: &str, who: &str| vec![("2027-01-06".to_owned(), state.to_owned(), who.to_owned())];
    for (actor, state, expected) in [
        (owner, State::Done, row("done", "Ana")),
        // Already done, so it stays Ana's.
        (member, State::Done, row("done", "Ana")),
        (member, State::Skipped, row("skipped", "Ion")),
        (owner, State::Open, Vec::new()),
        (owner, State::Open, Vec::new()),
    ] {
        let marked = mark(&family, actor, &gym, "2027-01-06", state).await;
        marked.unwrap();
        assert_eq!(marks(&family).await, expected);
    }
    mark(&family, owner, &gym, "2027-01-11", State::Done)
        .await
        .unwrap();
    let task = open(&family, owner, &list).await.unwrap().remove(0);
    assert_eq!(task.version, 1);

    // Not on that weekday, before the start, after the end, not a day.
    for day in ["2027-01-05", "2026-12-30", "2027-01-13", "2027-1-6", ""] {
        for state in [State::Done, State::Skipped, State::Open] {
            let refused = mark(&family, owner, &gym, day, state).await;
            assert_eq!(outcome(refused), "invalid", "{day:?} {state:?}");
        }
    }
    let one = |occurs_on: &str| Occurrence {
        task_id: gym.clone(),
        occurs_on: occurs_on.to_owned(),
    };
    let batch = [one("2027-01-04"), one("2027-01-05")];
    let refused = occurrences::mark(family.db(), owner, &batch, State::Done).await;
    let message = refused.unwrap_err().to_string();
    assert!(message.starts_with("occurrences[1]: "), "{message}");
    assert_eq!(marks(&family).await.len(), 1);
    let too_many = vec![one("2027-01-04"); 51];
    let refused = occurrences::mark(family.db(), owner, &too_many, State::Done).await;
    assert_eq!(outcome(refused), "invalid");
}

#[tokio::test]
async fn days_are_marked_only_where_the_task_can_be_completed() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let day = "2027-01-04";
    let new = || TaskUpdate {
        repeat: daily(),
        ..dated("Gym", day, None)
    };
    let shared = new_list(&family, Shared, &[]).await.id;
    let private = new_list(&family, Private, &[]).await.id;
    let ours = add(&family, owner, &shared, new()).await;
    let mine = add(&family, owner, &private, new()).await;
    for (actor, task, expected) in [
        (&family.member, &ours, "ok"),
        (&family.admin, &ours, "ok"),
        (&family.member, &mine, "not found"),
        (&family.admin, &mine, "not found"),
        (owner, &mine, "ok"),
    ] {
        let marked = mark(&family, actor, task, day, State::Done).await;
        assert_eq!(outcome(marked), expected, "{}", actor.label);
    }
    let once = add(&family, owner, &private, dated("Dentist", day, None)).await;
    let refused = mark(&family, owner, &once, day, State::Done).await;
    assert_eq!(outcome(refused), "invalid");

    let ids = [mine.clone()];
    for change in [Change::Complete, Change::Reopen] {
        let refused = status::change(db, owner, &ids, change).await;
        assert_eq!(outcome(refused), "repeats");
    }
    status::change(db, owner, &ids, Change::Trash)
        .await
        .unwrap();
    let archive = ListUpdate {
        name: None,
        archived: Some(true),
    };
    lists::update(db, owner, &shared, 1, archive).await.unwrap();
    for task in [&mine, &ours] {
        let refused = mark(&family, owner, task, day, State::Open).await;
        assert_eq!(outcome(refused), "invalid");
    }
    assert_eq!(marks(&family).await.len(), 2);
}

#[tokio::test]
async fn a_repetition_is_replaced_and_removed_with_its_marks() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    people::set_timezone(db, owner, "Europe/Bucharest")
        .await
        .unwrap();
    let list = new_list(&family, Private, &[]).await.id;
    for (field, repeats, marked, dated_left) in [
        (Field::Time, true, 1, true),
        (Field::Repeat, false, 0, true),
        (Field::Due, false, 0, false),
    ] {
        let new = TaskUpdate {
            repeat: weekly(&[Mon], Some("2027-03-01")),
            ..dated("Gym", "2027-01-04", Some("18:00"))
        };
        let gym = add(&family, owner, &list, new).await;
        mark(&family, owner, &gym, "2027-01-11", State::Done)
            .await
            .unwrap();
        let rule = repeating(weekly(&[Mon, Tue], None));
        let changed = service::update(db, owner, &gym, 1, rule).await.unwrap();
        assert_eq!(changed.content.schedule.repeat, weekly(&[Mon, Tue], None));
        assert_eq!(marks(&family).await.len(), 1);

        let both = TaskUpdate {
            repeat: daily(),
            ..clear(field)
        };
        let both = service::update(db, owner, &gym, 2, both).await;
        let expected = if repeats { "ok" } else { "invalid" };
        assert_eq!(outcome(both), expected, "{field:?}");
        let version = if repeats { 3 } else { 2 };
        let cleared = service::update(db, owner, &gym, version, clear(field)).await;
        let schedule = cleared.unwrap().content.schedule;
        assert_eq!(schedule.repeat.is_some(), repeats, "{field:?}");
        assert_eq!(schedule.due_on.is_some(), dated_left, "{field:?}");
        assert_eq!(marks(&family).await.len(), marked, "{field:?}");
        sqlx::query("DELETE FROM tasks").execute(db).await.unwrap();
        assert!(marks(&family).await.is_empty());
    }
}

#[tokio::test]
async fn a_done_task_cannot_start_to_repeat() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &[]).await.id;
    let id = add(&family, owner, &list, dated("Gym", "2027-01-04", None)).await;
    let ids = [id.clone()];
    status::change(db, owner, &ids, Change::Complete)
        .await
        .unwrap();
    let refused = service::update(db, owner, &id, 2, repeating(daily())).await;
    let message = refused.unwrap_err().to_string();
    assert!(message.contains("marked as not done"), "{message}");
    status::change(db, owner, &ids, Change::Reopen)
        .await
        .unwrap();
    let repeats = service::update(db, owner, &id, 3, repeating(daily())).await;
    assert_eq!(outcome(repeats), "ok");
}

#[tokio::test]
async fn only_a_series_may_start_at_a_time_that_the_clocks_skip() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    people::set_timezone(db, owner, "Europe/Bucharest")
        .await
        .unwrap();
    let list = new_list(&family, Private, &[]).await.id;
    let new = TaskUpdate {
        repeat: daily(),
        ..dated("Pills", "2027-03-28", Some("03:30"))
    };
    let created = service::create(db, owner, &list, vec![new]).await.unwrap();
    let task = &created[0].task;
    let starts_at = task.content.schedule.starts_at().unwrap();
    assert_eq!(starts_at.to_rfc3339(), "2027-03-28T04:30:00+03:00");
    let once = service::update(db, owner, &task.id, 1, clear(Field::Repeat)).await;
    assert_eq!(outcome(once), "invalid");
}
