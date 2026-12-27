use chrono::{DateTime, Weekday::Mon};
use mydrawers::tasks::{
    Result,
    agenda::{self, Agenda, Entry, Period},
    lists,
    model::{
        Actor, ListUpdate, Reminder, State, TaskUpdate,
        Visibility::{Private, Shared},
    },
    people, service,
    status::{self, Change},
};

use crate::{
    common::family::Family,
    helpers::{add, assigned, daily, dated, mark, new_list, outcome, titled, weekly},
};

/// Monday, 10:00 in Bucharest.
const NOW: &str = "2027-01-04T08:00:00Z";

async fn read_at(
    family: &Family,
    actor: &Actor,
    period: (Option<&str>, Option<&str>),
    include_others: bool,
    now: &str,
) -> Result<Agenda> {
    let now = DateTime::parse_from_rfc3339(now).unwrap().timestamp();
    let period = Period {
        from: period.0.map(str::to_owned),
        to: period.1.map(str::to_owned),
    };
    agenda::read(family.db(), actor, &period, include_others, now).await
}

async fn read(family: &Family, actor: &Actor, from: &str, to: &str) -> Agenda {
    let period = (Some(from), Some(to));
    let agenda = read_at(family, actor, period, false, NOW).await;
    agenda.unwrap()
}

async fn in_zone(family: &Family, actor: &Actor, zone: &str) {
    let set = people::set_timezone(family.db(), actor, zone).await;
    set.unwrap();
}

fn titles(entries: &[Entry]) -> Vec<&str> {
    let titles = entries.iter().map(|one| one.task.content.title.as_str());
    titles.collect()
}

#[tokio::test]
async fn the_period_is_today_unless_asked_and_at_most_31_days() {
    let family = Family::new().await;
    let owner = &family.owner;
    let today = read_at(&family, owner, (None, None), false, NOW).await;
    assert_eq!(outcome(today), "no time zone");

    in_zone(&family, owner, "Europe/Bucharest").await;
    let list = new_list(&family, Private, &[]).await.id;
    let new = TaskUpdate {
        repeat: daily(),
        ..dated("Pills", "2027-01-01", None)
    };
    add(&family, owner, &list, new).await;
    for (from, to, days) in [
        (None, None, Some(1)),
        (Some("2027-01-02"), None, Some(3)),
        (None, Some("2027-01-05"), Some(2)),
        (Some("2027-01-20"), None, Some(1)),
        (Some("2027-01-01"), Some("2027-01-31"), Some(31)),
        (Some("2027-01-01"), Some("2027-02-01"), None),
        (Some("2027-01-05"), Some("2027-01-04"), None),
        (None, Some("2027-01-03"), None),
        (Some("tomorrow"), None, None),
        (Some("9999-12-31"), None, None),
        (Some("2999-12-31"), None, Some(1)),
    ] {
        let agenda = read_at(&family, owner, (from, to), false, NOW).await;
        match days {
            Some(days) => assert_eq!(agenda.unwrap().entries.len(), days, "{from:?} {to:?}"),
            None => assert_eq!(outcome(agenda), "invalid", "{from:?} {to:?}"),
        }
    }
    // Already Tuesday in Bucharest.
    let late = read_at(&family, owner, (None, None), false, "2027-01-04T22:30:00Z").await;
    let late = late.unwrap();
    assert_eq!(late.now.to_rfc3339(), "2027-01-05T00:30:00+02:00");
    assert_eq!(late.entries[0].day.to_string(), "2027-01-05");
}

#[tokio::test]
async fn entries_are_in_order_with_their_state() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    in_zone(&family, owner, "Europe/Bucharest").await;
    let list = new_list(&family, Private, &["Undated"]).await.id;
    let gym = TaskUpdate {
        repeat: weekly(&[Mon], None),
        ..dated("Gym", "2026-12-28", Some("18:00"))
    };
    let gym = add(&family, owner, &list, gym).await;
    add(&family, owner, &list, dated("Late", "2027-01-05", None)).await;
    let early = dated("Early", "2027-01-04", Some("09:00"));
    let early = add(&family, owner, &list, early).await;
    add(&family, owner, &list, dated("Bread", "2027-01-04", None)).await;
    status::change(db, owner, &[early], Change::Complete)
        .await
        .unwrap();
    mark(&family, owner, &gym, "2027-01-04", State::Skipped)
        .await
        .unwrap();

    let agenda = read(&family, owner, "2027-01-04", "2027-01-11").await;
    let titles = titles(&agenda.entries);
    assert_eq!(titles, ["Bread", "Early", "Gym", "Late", "Gym"]);
    let states: Vec<_> = agenda.entries.iter().map(|one| one.state).collect();
    use State::*;
    assert_eq!(states, [Open, Done, Skipped, Open, Open]);
}

#[tokio::test]
async fn a_task_is_on_the_day_of_the_user_who_reads() {
    let family = Family::new().await;
    let (owner, member) = (&family.owner, &family.member);
    // 26 hours apart, so the same moment is two days later.
    in_zone(&family, owner, "Etc/GMT+12").await;
    in_zone(&family, member, "Pacific/Kiritimati").await;
    let list = new_list(&family, Shared, &[]).await.id;
    let night = |title| TaskUpdate {
        duration_minutes: Some(60),
        ..dated(title, "2027-01-04", Some("23:00"))
    };
    add(&family, owner, &list, night("Once")).await;
    let series = TaskUpdate {
        repeat: weekly(&[Mon], None),
        ..night("Weekly")
    };
    let series = add(&family, owner, &list, series).await;
    add(&family, owner, &list, dated("No time", "2027-01-04", None)).await;
    mark(&family, member, &series, "2027-01-04", State::Done)
        .await
        .unwrap();

    let theirs = read(&family, member, "2027-01-06", "2027-01-06").await;
    assert_eq!(titles(&theirs.entries), ["Once", "Weekly"]);
    let weekly = &theirs.entries[1];
    let starts_at = weekly.starts_at.unwrap().to_rfc3339();
    assert_eq!(starts_at, "2027-01-06T01:00:00+14:00");
    let ends_at = weekly.ends_at.unwrap().to_rfc3339();
    assert_eq!(ends_at, "2027-01-06T02:00:00+14:00");
    assert_eq!(weekly.occurs_on.to_string(), "2027-01-04");
    assert_eq!(weekly.state, State::Done);
    let day = read(&family, member, "2027-01-04", "2027-01-04").await;
    assert_eq!(titles(&day.entries), ["No time"]);
    let own = read(&family, owner, "2027-01-04", "2027-01-04").await;
    assert_eq!(titles(&own.entries), ["No time", "Once", "Weekly"]);
}

#[tokio::test]
async fn a_reminder_is_a_moment_of_the_user_who_reads() {
    let family = Family::new().await;
    let (owner, member) = (&family.owner, &family.member);
    in_zone(&family, owner, "Europe/Bucharest").await;
    in_zone(&family, member, "America/New_York").await;
    let list = new_list(&family, Shared, &[]).await.id;
    let bins = TaskUpdate {
        repeat: weekly(&[Mon], None),
        reminder: Some(Reminder::At("06:30".to_owned())),
        ..dated("Bins", "2027-01-04", None)
    };
    let gym = TaskUpdate {
        reminder: Some(Reminder::Before(90)),
        ..dated("Gym", "2027-01-04", Some("18:00"))
    };
    for new in [bins, gym, dated("Silent", "2027-01-04", None)] {
        add(&family, owner, &list, new).await;
    }
    for (actor, bins, gym) in [
        (
            owner,
            "2027-01-04T06:30:00+02:00",
            "2027-01-04T16:30:00+02:00",
        ),
        // The evening before.
        (
            member,
            "2027-01-03T23:30:00-05:00",
            "2027-01-04T09:30:00-05:00",
        ),
    ] {
        let agenda = read(&family, actor, "2027-01-04", "2027-01-04").await;
        let at = agenda.entries.iter().map(|one| one.reminder_at);
        let at: Vec<_> = at.map(|at| at.map(|at| at.to_rfc3339())).collect();
        assert_eq!(titles(&agenda.entries), ["Bins", "Silent", "Gym"]);
        assert_eq!(at, [Some(bins.to_owned()), None, Some(gym.to_owned())]);
    }
}

#[tokio::test]
async fn it_shows_only_what_concerns_the_user() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    in_zone(&family, member, "Europe/Bucharest").await;
    // Each of them today and, not done, on an earlier day.
    let add_both = async |list: &str, title: &str, who: Option<&Actor>| {
        let mut ids = Vec::new();
        for day in ["2027-01-04", "2027-01-02"] {
            let new = dated(title, day, None);
            let new = match who {
                Some(who) => assigned(new, who),
                None => new,
            };
            ids.push(add(&family, owner, list, new).await);
        }
        ids
    };
    let shared = new_list(&family, Shared, &[]).await.id;
    add_both(&shared, "Anyone", None).await;
    add_both(&shared, "Ion", Some(member)).await;
    add_both(&shared, "Ana", Some(owner)).await;
    let deleted = add_both(&shared, "Deleted", None).await;
    let trashed = status::change(db, owner, &deleted, Change::Trash).await;
    trashed.unwrap();
    let private = new_list(&family, Private, &[]).await.id;
    add_both(&private, "Private", None).await;
    let archived = new_list(&family, Shared, &[]).await.id;
    add_both(&archived, "Archived", None).await;
    let archive = ListUpdate {
        name: None,
        archived: Some(true),
    };
    let update = lists::update(db, owner, &archived, 1, archive).await;
    update.unwrap();

    for (include_others, expected) in [
        (false, &["Anyone", "Ion"][..]),
        (true, &["Ana", "Anyone", "Ion"]),
    ] {
        let agenda = read_at(&family, member, (None, None), include_others, NOW).await;
        let agenda = agenda.unwrap();
        for entries in [&agenda.entries, agenda.overdue.as_ref().unwrap()] {
            let mut titles = titles(entries);
            titles.sort();
            assert_eq!(titles, expected);
        }
    }
}

#[tokio::test]
async fn overdue_has_the_latest_open_tasks_from_before_today() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    in_zone(&family, owner, "Europe/Bucharest").await;
    let list = new_list(&family, Private, &[]).await.id;
    let series = TaskUpdate {
        repeat: daily(),
        ..dated("Series", "2027-01-01", None)
    };
    for new in [
        series,
        dated("Earlier today", "2027-01-04", Some("07:00")),
        dated("Yesterday", "2027-01-03", Some("23:59")),
        dated("Last year", "2026-12-31", None),
    ] {
        add(&family, owner, &list, new).await;
    }
    let done = add(&family, owner, &list, dated("Done", "2027-01-03", None)).await;
    status::change(db, owner, &[done], Change::Complete)
        .await
        .unwrap();

    let today = read(&family, owner, "2027-01-04", "2027-01-05").await;
    let overdue = today.overdue.unwrap();
    assert_eq!(titles(&overdue), ["Yesterday", "Last year"]);
    for (from, to) in [("2027-01-05", "2027-01-06"), ("2027-01-01", "2027-01-03")] {
        let agenda = read(&family, owner, from, to).await;
        assert!(agenda.overdue.is_none(), "{from}");
    }

    let old = (0..50).map(|n| dated(&format!("Old {n}"), "2026-01-01", None));
    let old = service::create(db, owner, &list, old.collect()).await;
    old.unwrap();
    let overdue = read(&family, owner, "2027-01-04", "2027-01-04").await;
    let overdue = overdue.overdue.unwrap();
    assert_eq!(overdue.len(), 50);
    assert_eq!(titles(&overdue)[..2], ["Yesterday", "Last year"]);
}

#[tokio::test]
async fn too_many_entries_are_cut_at_the_end() {
    let family = Family::new().await;
    let owner = &family.owner;
    in_zone(&family, owner, "Europe/Bucharest").await;
    let list = new_list(&family, Private, &[]).await.id;
    let many = (0..11).map(|n| TaskUpdate {
        due_on: Some("2027-01-01".to_owned()),
        repeat: daily(),
        ..titled(&format!("Task {n}"))
    });
    let created = service::create(family.db(), owner, &list, many.collect()).await;
    created.unwrap();
    let whole = read(&family, owner, "2027-01-01", "2027-01-31").await;
    assert_eq!((whole.entries.len(), whole.truncated), (300, true));
    // 27 whole days, then a part of the next one.
    let last = whole.entries.last().unwrap();
    assert_eq!(last.day.to_string(), "2027-01-28");
    let shorter = read(&family, owner, "2027-01-01", "2027-01-27").await;
    assert_eq!((shorter.entries.len(), shorter.truncated), (297, false));
}
