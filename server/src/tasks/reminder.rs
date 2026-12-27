//! When a user is reminded of a task. Nothing here reads the database or the clock.

use chrono::{DateTime, Days, NaiveDate, TimeDelta};
use chrono_tz::Tz;
use sqlx::{Row, sqlite::SqliteRow};

use super::{
    Error, Result,
    schedule::{Schedule, time},
};

const MAX_MINUTES: i64 = 1440;

/// For every day on which the task comes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Reminder {
    /// How many minutes before the start of a task with a time.
    Before(i64),
    /// `HH:MM` on the day of a task without a time.
    At(String),
}

impl Reminder {
    pub(super) fn checked(&self) -> Result<Self> {
        match self {
            Self::Before(0..=MAX_MINUTES) => Ok(self.clone()),
            Self::Before(_) => Err(Error::Invalid(
                "A reminder can come between 0 and 1440 minutes before the task.",
            )),
            Self::At(at) => time(at).map(Self::At),
        }
    }

    pub(super) fn from_row(row: &SqliteRow) -> sqlx::Result<Option<Self>> {
        let minutes: Option<i64> = row.try_get("reminder_minutes")?;
        let time: Option<String> = row.try_get("reminder_time")?;
        Ok(minutes.map(Self::Before).or(time.map(Self::At)))
    }

    pub(super) fn minutes(&self) -> Option<i64> {
        match self {
            Self::Before(minutes) => Some(*minutes),
            Self::At(_) => None,
        }
    }

    pub(super) fn time(&self) -> Option<&str> {
        match self {
            Self::Before(_) => None,
            Self::At(time) => Some(time),
        }
    }
}

/// From one moment to another, both included, in Unix seconds.
pub type Window = (i64, i64);

/// The days, on any calendar, of the tasks that can have a reminder in the window.
pub fn days_of((from, to): Window) -> (NaiveDate, NaiveDate) {
    let day = |moment| DateTime::from_timestamp_secs(moment).unwrap_or_default();
    // A local date is at most one day away from the one in UTC.
    let margin = Days::new(1);
    let last = day(to + MAX_MINUTES * 60).date_naive();
    (day(from).date_naive() - margin, last + margin)
}

impl Schedule {
    /// Why it cannot have the reminder that it has.
    pub(super) fn reminder_problem(&self) -> Option<&'static str> {
        match (self.reminder.as_ref()?, &self.due_on, &self.due_time) {
            (_, None, _) => Some("A reminder needs a date too."),
            (Reminder::Before(_), _, None) => Some(
                "Without a time, the task can only have a reminder at a given time of its day.",
            ),
            (Reminder::At(_), _, Some(_)) => Some(
                "With a time, the task can only have a reminder some minutes before it. Change or \
                 clear the reminder too.",
            ),
            _ => None,
        }
    }

    /// The exact moment of the reminder for one of the task's days.
    pub fn reminder_on(&self, day: NaiveDate) -> Option<DateTime<Tz>> {
        match self.reminder.as_ref()? {
            Reminder::Before(minutes) => Some(self.starts_on(day)? - TimeDelta::minutes(*minutes)),
            Reminder::At(time) => self.moment(day, time),
        }
    }

    /// The reminders in the window: the day of the task and the moment. What had already started at
    /// `since` has none; for a task without a time, what counts is the reminder's own moment.
    pub fn reminders(&self, since: i64, window: Window) -> Vec<(NaiveDate, i64)> {
        let (first, last) = days_of(window);
        let reminders = self.days(first, last).filter_map(|day| {
            let at = self.reminder_on(day)?.timestamp();
            let starts = self.starts_on(day).map_or(at, |start| start.timestamp());
            let comes = starts > since && (window.0..=window.1).contains(&at);
            comes.then_some((day, at))
        });
        reminders.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::model::{Every, Repeat};

    fn unix(moment: &str) -> i64 {
        DateTime::parse_from_rfc3339(moment).unwrap().timestamp()
    }

    fn daily(due_time: Option<&str>, timezone: &str, reminder: Reminder) -> Schedule {
        Schedule {
            due_on: Some("2027-01-01".to_owned()),
            due_time: due_time.map(str::to_owned),
            timezone: Some(timezone.to_owned()),
            repeat: Some(Repeat {
                every: Every::Daily,
                weekdays: None,
                until: None,
            }),
            reminder: Some(reminder),
            ..Schedule::default()
        }
    }

    /// In the 24 hours until `now`, with their moments in UTC.
    fn reminders(schedule: &Schedule, since: &str, now: &str) -> Vec<String> {
        let now = unix(now);
        let all = schedule.reminders(unix(since), (now - 24 * 60 * 60, now));
        let all = all.into_iter().map(|(day, at)| {
            let at = DateTime::from_timestamp_secs(at).unwrap();
            format!("{day} at {}", at.format("%d %H:%M"))
        });
        all.collect()
    }

    #[test]
    fn they_come_on_time_in_every_time_zone() {
        let old = "2026-01-01T00:00:00Z";
        let at = |time: &str| Reminder::At(time.to_owned());
        for (schedule, now, expected) in [
            // 14 hours ahead of UTC, with the longest reminder. Both ends of the window count.
            (
                daily(Some("00:30"), "Pacific/Kiritimati", Reminder::Before(1440)),
                "2027-02-10T10:30:00Z",
                &["2027-02-11 at 09 10:30", "2027-02-12 at 10 10:30"][..],
            ),
            // 12 hours behind it, a second before the next one.
            (
                daily(None, "Etc/GMT+12", at("23:30")),
                "2027-02-10T11:29:59Z",
                &["2027-02-08 at 09 11:30"],
            ),
            // The clocks go from 03:00 to 04:00 on this day.
            (
                daily(None, "Europe/Bucharest", at("03:30")),
                "2027-03-28T12:00:00Z",
                &["2027-03-28 at 28 01:30"],
            ),
            (
                daily(Some("03:30"), "Europe/Bucharest", Reminder::Before(60)),
                "2027-03-28T12:00:00Z",
                &["2027-03-28 at 28 00:30"],
            ),
        ] {
            assert_eq!(reminders(&schedule, old, now), expected, "{schedule:?}");
        }
    }

    #[test]
    fn what_had_already_started_has_none() {
        let gym = daily(Some("08:00"), "UTC", Reminder::Before(60));
        let now = "2027-01-05T07:30:00Z";
        for (since, expected) in [
            ("2027-01-04T07:59:59Z", &["2027-01-05 at 05 07:00"][..]),
            // The moment of the reminder had passed, but the activity had not started.
            ("2027-01-05T07:15:00Z", &["2027-01-05 at 05 07:00"]),
            ("2027-01-05T08:00:00Z", &[]),
        ] {
            assert_eq!(reminders(&gym, since, now), expected, "{since}");
        }
        let bins = daily(None, "UTC", Reminder::At("09:00".to_owned()));
        let now = "2027-01-05T08:59:59Z";
        assert_eq!(
            reminders(&bins, "2027-01-04T08:59:59Z", now),
            ["2027-01-04 at 04 09:00"]
        );
        assert!(reminders(&bins, "2027-01-04T09:00:01Z", now).is_empty());
    }
}
