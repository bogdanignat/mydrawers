//! What a user has to do on some days, on the calendar of his own time zone.

use std::collections::HashMap;

use chrono::{DateTime, Days, NaiveDate, TimeDelta};
use chrono_tz::Tz;
use sqlx::SqlitePool;

use super::{
    Error, Result,
    model::{Actor, State, Task},
    repository::agenda,
    schedule::{DATE, date, parse_date},
};
use crate::repo::members;

const MAX_DAYS: i64 = 31;
const MAX_ENTRIES: usize = 300;
const MAX_OVERDUE: usize = 50;
/// The same moment can be two days apart on two calendars: the offsets go from -12 to +14 hours.
const MARGIN: Days = Days::new(2);

/// Both days are included. Without them, today.
#[derive(Debug, Default)]
pub struct Period {
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug)]
pub struct Agenda {
    /// In the time zone of the user, like all moments here.
    pub now: DateTime<Tz>,
    /// By day; in a day, first those without a time.
    pub entries: Vec<Entry>,
    /// There were too many, and the last ones are missing.
    pub truncated: bool,
    /// Tasks from before today that do not repeat and are still open, the last ones first. Only if
    /// the period includes today.
    pub overdue: Option<Vec<Entry>>,
}

/// A task on one day.
#[derive(Debug)]
pub struct Entry {
    pub task: Task,
    pub day: NaiveDate,
    pub starts_at: Option<DateTime<Tz>>,
    pub ends_at: Option<DateTime<Tz>>,
    pub reminder_at: Option<DateTime<Tz>>,
    /// The day on the calendar of the task, which names the occurrence.
    pub occurs_on: NaiveDate,
    pub state: State,
}

/// `now` is in Unix seconds. Tasks that others have to take care of are left out, unless
/// `include_others`.
pub async fn read(
    db: &SqlitePool,
    actor: &Actor,
    period: &Period,
    include_others: bool,
    now: i64,
) -> Result<Agenda> {
    // One transaction, so that the tasks and their marks belong together.
    let mut tx = db.begin().await?;
    let user_id = &actor.user.id;
    let timezone = members::timezone(&mut *tx, user_id).await?;
    let timezone: Tz = timezone
        .and_then(|name| name.parse().ok())
        .ok_or(Error::NoTimezone)?;
    let now = DateTime::from_timestamp_secs(now).unwrap_or_default();
    let now = now.with_timezone(&timezone);
    let today = now.date_naive();
    let (from, to) = days(period, today)?;

    let (first, last) = (from - MARGIN, to + MARGIN);
    let wide = (&*text(first), &*text(last));
    let tasks = agenda::tasks(&mut *tx, user_id, include_others, wide).await?;
    let marks = agenda::marks(&mut *tx, user_id, include_others, wide).await?;
    let marks = marks.into_iter().map(|(id, day, state)| ((id, day), state));
    let marks: HashMap<_, _> = marks.collect();
    let mut slots: Vec<_> = tasks
        .iter()
        .flat_map(|task| {
            let days = task.content.schedule.days(first, last);
            days.map(move |day| Slot::new(task, day, timezone))
        })
        .filter(|slot| (from..=to).contains(&slot.day))
        .collect();
    slots.sort_by(|one, other| one.order().cmp(&other.order()));
    let truncated = slots.len() > MAX_ENTRIES;
    slots.truncate(MAX_ENTRIES);

    let overdue = match (from..=to).contains(&today) {
        true => {
            let to = text(today + MARGIN);
            let tasks = agenda::unfinished(&mut *tx, user_id, include_others, &to).await?;
            Some(overdue(&tasks, today, timezone))
        }
        false => None,
    };
    Ok(Agenda {
        now,
        entries: slots.iter().map(|slot| slot.entry(&marks)).collect(),
        truncated,
        overdue,
    })
}

fn overdue(tasks: &[Task], today: NaiveDate, timezone: Tz) -> Vec<Entry> {
    let slots = tasks.iter().filter_map(|task| {
        let day = task.content.schedule.first_day()?;
        Some(Slot::new(task, day, timezone))
    });
    let mut slots: Vec<_> = slots.filter(|slot| slot.day < today).collect();
    slots.sort_by(|one, other| other.order().cmp(&one.order()));
    slots.truncate(MAX_OVERDUE);
    let no_marks = HashMap::new();
    slots.iter().map(|slot| slot.entry(&no_marks)).collect()
}

fn days(period: &Period, today: NaiveDate) -> Result<(NaiveDate, NaiveDate)> {
    let day = |raw: &Option<String>| match raw {
        Some(raw) => date(raw).map(|day| parse_date(&day)),
        None => Ok(None),
    };
    let from = day(&period.from)?.unwrap_or(today);
    let to = day(&period.to)?.unwrap_or(today.max(from));
    match (to - from).num_days() {
        ..0 => Err(Error::Invalid(
            "The last day cannot be before the first one. Without a first day, that is today.",
        )),
        0..MAX_DAYS => Ok((from, to)),
        _ => Err(Error::Invalid("Ask for at most 31 days at once.")),
    }
}

fn text(day: NaiveDate) -> String {
    day.format(DATE).to_string()
}

/// An entry before it is known if there is room for it.
struct Slot<'a> {
    task: &'a Task,
    occurs_on: NaiveDate,
    day: NaiveDate,
    starts_at: Option<DateTime<Tz>>,
    /// Of the user who reads.
    timezone: Tz,
}

impl<'a> Slot<'a> {
    fn new(task: &'a Task, occurs_on: NaiveDate, timezone: Tz) -> Self {
        let starts_at = task.content.schedule.starts_on(occurs_on);
        let starts_at = starts_at.map(|start| start.with_timezone(&timezone));
        Self {
            task,
            occurs_on,
            day: starts_at.map_or(occurs_on, |start| start.date_naive()),
            starts_at,
            timezone,
        }
    }

    fn order(&self) -> (NaiveDate, Option<DateTime<Tz>>, &str) {
        (self.day, self.starts_at, &self.task.id)
    }

    fn entry(&self, marks: &HashMap<(String, String), State>) -> Entry {
        let schedule = &self.task.content.schedule;
        let duration = schedule.duration_minutes.map(TimeDelta::minutes);
        let reminder_at = schedule.reminder_on(self.occurs_on);
        let mark = (self.task.id.clone(), text(self.occurs_on));
        let state = match schedule.repeat {
            Some(_) => marks.get(&mark).copied().unwrap_or(State::Open),
            None if self.task.completed_at.is_some() => State::Done,
            None => State::Open,
        };
        Entry {
            task: self.task.clone(),
            day: self.day,
            starts_at: self.starts_at,
            ends_at: self
                .starts_at
                .zip(duration)
                .map(|(start, length)| start + length),
            reminder_at: reminder_at.map(|at| at.with_timezone(&self.timezone)),
            occurs_on: self.occurs_on,
            state,
        }
    }
}
