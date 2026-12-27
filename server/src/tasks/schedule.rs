//! When a task is due: a date, or a date and a time in the time zone of the user who set the time.
//! It can repeat from that date on, and have a reminder.

use chrono::{Datelike, NaiveDate, NaiveTime};
use chrono_tz::Tz;
use sqlx::{FromRow, Row, sqlite::SqliteRow};

use super::{
    Error, Result, input,
    model::{Field, Reminder, Repeat, TaskUpdate},
};

pub const DATE: &str = "%Y-%m-%d";
pub const TIME: &str = "%H:%M";

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Schedule {
    pub due_on: Option<String>,
    pub due_time: Option<String>,
    pub timezone: Option<String>,
    pub duration_minutes: Option<i64>,
    pub repeat: Option<Repeat>,
    pub reminder: Option<Reminder>,
}

impl FromRow<'_, SqliteRow> for Schedule {
    fn from_row(row: &SqliteRow) -> sqlx::Result<Self> {
        Ok(Self {
            due_on: row.try_get("due_on")?,
            due_time: row.try_get("due_time")?,
            timezone: row.try_get("timezone")?,
            duration_minutes: row.try_get("duration_minutes")?,
            repeat: Repeat::from_row(row)?,
            reminder: Reminder::from_row(row)?,
        })
    }
}

impl Schedule {
    /// `timezone` is the one of the user who makes the change.
    pub fn changed(&self, update: &TaskUpdate, timezone: Option<&str>) -> Result<Self> {
        let clears = |field| update.clear.contains(&field);
        let mut new = self.clone();
        if clears(Field::Due) {
            new = Self::default();
        }
        if clears(Field::Time) {
            new.due_time = None;
            new.duration_minutes = None;
            new.reminder = new.reminder.filter(|one| one.minutes().is_none());
        }
        if clears(Field::Reminder) {
            new.reminder = None;
        }
        if clears(Field::Duration) {
            new.duration_minutes = None;
        }
        if let Some(due_on) = &update.due_on {
            new.due_on = Some(date(due_on)?);
        }
        if let Some(due_time) = &update.due_time {
            new.due_time = Some(time(due_time)?);
            new.timezone = Some(timezone.ok_or(Error::NoTimezone)?.to_owned());
        }
        if let Some(minutes) = update.duration_minutes {
            new.duration_minutes = Some(input::duration(minutes)?);
        }
        if clears(Field::Repeat) {
            new.repeat = None;
        }
        if let Some(repeat) = &update.repeat {
            new.repeat = Some(repeat.checked()?);
        }
        if let Some(reminder) = &update.reminder {
            new.reminder = Some(reminder.checked()?);
            if reminder.time().is_some() {
                new.timezone = Some(timezone.ok_or(Error::NoTimezone)?.to_owned());
            }
        }
        new.drop_unused_timezone();
        if new != *self {
            new.check()?;
        }
        Ok(new)
    }

    fn check(&self) -> Result<()> {
        let problem = match (&self.due_on, &self.due_time) {
            (None, Some(_)) => "A time needs a date too.",
            (_, None) if self.duration_minutes.is_some() => "A duration needs a time too.",
            (None, _) if self.repeat.is_some() => "A task that repeats needs a date too.",
            _ if self.ends_before_it_starts() => {
                "The last day of the repetition cannot be before the date of the task."
            }
            _ if self.repeat.is_some() && self.first_day().is_none() => {
                "With these weekdays, the task never comes until the last day of the repetition."
            }
            (_, Some(_)) if self.repeat.is_none() && self.is_skipped_by_clocks() => {
                "This time does not exist on that day: the clocks skip it when they go forward."
            }
            _ => match self.reminder_problem() {
                Some(problem) => problem,
                None => return Ok(()),
            },
        };
        Err(Error::Invalid(problem))
    }

    fn ends_before_it_starts(&self) -> bool {
        let until = self
            .repeat
            .as_ref()
            .and_then(|repeat| repeat.until.as_ref());
        until.is_some_and(|until| Some(until) < self.due_on.as_ref())
    }

    /// With the weekdays of a weekly task written out, so that equal schedules compare as equal.
    pub fn explicit(&self) -> Self {
        let mut new = self.clone();
        if let (Some(repeat), Some(first)) = (&mut new.repeat, self.due_day()) {
            repeat.weekdays = repeat.weekly_on(first);
        }
        new
    }

    /// What tells it apart from other tasks with the same title: everything but the reminder.
    pub fn activity(&self) -> Self {
        let mut new = self.explicit();
        new.reminder = None;
        new.drop_unused_timezone();
        new
    }

    /// Only a time needs one, of the task or of its reminder.
    fn drop_unused_timezone(&mut self) {
        let reminder_time = self.reminder.as_ref().and_then(Reminder::time);
        if self.due_time.is_none() && reminder_time.is_none() {
            self.timezone = None;
        }
    }

    pub fn due_day(&self) -> Option<NaiveDate> {
        parse_date(self.due_on.as_ref()?)
    }
}

pub fn parse_date(date: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(date, DATE).ok()
}

// chrono also reads other forms, like `2026-1-5`, which would not compare correctly as text.

pub fn date(raw: &str) -> Result<String> {
    // Days near the ends of the calendar would leave the form when others are counted from them.
    let date = parse_date(raw).filter(|date| (1970..=2999).contains(&date.year()));
    date.map(|date| date.format(DATE).to_string())
        .filter(|date| date == raw)
        .ok_or(Error::Invalid(
            "A date must be a real day between 1970 and 2999, as YYYY-MM-DD.",
        ))
}

pub fn time(raw: &str) -> Result<String> {
    let time = NaiveTime::parse_from_str(raw, TIME).ok();
    time.map(|time| time.format(TIME).to_string())
        .filter(|time| time == raw)
        .ok_or(Error::Invalid(
            "A time must be between 00:00 and 23:59, as HH:MM.",
        ))
}

pub fn timezone(raw: &str) -> Result<&'static str> {
    let timezone: Option<Tz> = raw.parse().ok();
    timezone.map(Tz::name).ok_or(Error::Invalid(
        "The time zone must be an IANA name, such as Europe/Bucharest.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_form_of_dates_and_times_is_accepted() {
        for valid in ["2028-02-29", "1970-01-01", "2999-12-31"] {
            assert_eq!(date(valid).unwrap(), valid);
        }
        for invalid in [
            "",
            "2026-02-29",
            "2026-1-5",
            "26-01-05",
            " 2026-01-05",
            "2026-01-05 ",
            "+2026-01-05",
            "-0001-01-01",
            "12026-01-01",
            "1969-12-31",
            "3000-01-01",
            "9999-12-31",
            "05.01.2026",
            "2026-01-05T10:00",
        ] {
            assert!(date(invalid).is_err(), "{invalid:?}");
        }
        assert_eq!(time("00:00").unwrap(), "00:00");
        for invalid in ["", "24:00", "9:00", "09:00:00", "09:60", "9 AM", "09:00 "] {
            assert!(time(invalid).is_err(), "{invalid:?}");
        }
    }
}
