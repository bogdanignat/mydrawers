//! When a task is due: a date, or a date and a time in the time zone of the user who set the time.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use chrono_tz::Tz;

use super::{
    Error, Result, input,
    model::{Field, TaskUpdate},
};

const DATE: &str = "%Y-%m-%d";
const TIME: &str = "%H:%M";

#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct Schedule {
    pub due_on: Option<String>,
    pub due_time: Option<String>,
    pub timezone: Option<String>,
    pub duration_minutes: Option<i64>,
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
            new.timezone = None;
            new.duration_minutes = None;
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
        if new != *self {
            new.check()?;
        }
        Ok(new)
    }

    fn check(&self) -> Result<()> {
        let problem = match (&self.due_on, &self.due_time) {
            (None, Some(_)) => "A time needs a date too.",
            (_, None) if self.duration_minutes.is_some() => "A duration needs a time too.",
            (_, Some(_)) if self.starts_at().is_none() => {
                "This time does not exist on that day: the clocks skip it when they go forward."
            }
            _ => return Ok(()),
        };
        Err(Error::Invalid(problem))
    }

    /// The exact moment, for a task with a time.
    pub fn starts_at(&self) -> Option<DateTime<Tz>> {
        let day = NaiveDate::parse_from_str(self.due_on.as_ref()?, DATE).ok()?;
        let time = NaiveTime::parse_from_str(self.due_time.as_ref()?, TIME).ok()?;
        let timezone: Tz = self.timezone.as_ref()?.parse().ok()?;
        let local = NaiveDateTime::new(day, time);
        // A time that comes twice, when the clocks go back, means the first one.
        timezone.from_local_datetime(&local).earliest()
    }
}

// chrono also reads other forms, like `2026-1-5`, which would not compare correctly as text.

pub fn date(raw: &str) -> Result<String> {
    let date = NaiveDate::parse_from_str(raw, DATE).ok();
    date.map(|date| date.format(DATE).to_string())
        .filter(|date| date == raw && date.len() == 10)
        .ok_or(Error::Invalid("A date must be a real day, as YYYY-MM-DD."))
}

fn time(raw: &str) -> Result<String> {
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
        assert_eq!(date("2028-02-29").unwrap(), "2028-02-29");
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
