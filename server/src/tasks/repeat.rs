//! The rule by which a task repeats.

use chrono::{Datelike, NaiveDate, ParseWeekdayError, Weekday, WeekdaySet};
use sqlx::{Row, sqlite::SqliteRow};

use super::{Error, Result, schedule::date};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Every {
    Daily,
    Weekly,
}

/// It starts on the date of the task.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Repeat {
    pub every: Every,
    /// Only for `Weekly`. Without them, the weekday of the task's date.
    pub weekdays: Option<WeekdaySet>,
    /// The last day, included.
    pub until: Option<String>,
}

impl Repeat {
    pub(super) fn checked(&self) -> Result<Self> {
        match (self.every, self.weekdays) {
            (Every::Daily, Some(_)) => Err(Error::Invalid(
                "Only a task that repeats weekly can have weekdays.",
            )),
            (_, Some(WeekdaySet::EMPTY)) => Err(Error::Invalid(
                "Send at least one weekday, or leave them out.",
            )),
            _ => Ok(Self {
                until: self.until.as_deref().map(date).transpose()?,
                ..self.clone()
            }),
        }
    }

    /// The weekdays of a weekly task whose date is `first`.
    pub fn weekly_on(&self, first: NaiveDate) -> Option<WeekdaySet> {
        let weekly = self.every == Every::Weekly;
        let own = WeekdaySet::single(first.weekday());
        weekly.then(|| self.weekdays.unwrap_or(own))
    }

    pub(super) fn from_row(row: &SqliteRow) -> sqlx::Result<Option<Self>> {
        let Some(every) = row.try_get("repeat_every")? else {
            return Ok(None);
        };
        let weekdays: Option<String> = row.try_get("repeat_weekdays")?;
        let weekdays = weekdays.map(|days| {
            let days = days.split(',').map(str::parse::<Weekday>);
            days.collect::<std::result::Result<_, ParseWeekdayError>>()
        });
        let weekdays = weekdays.transpose();
        Ok(Some(Self {
            every,
            weekdays: weekdays.map_err(|error| sqlx::Error::Decode(Box::new(error)))?,
            until: row.try_get("repeat_until")?,
        }))
    }

    /// As it is stored, and read by `from_row`.
    pub(super) fn weekdays_text(&self) -> Option<String> {
        let days = self.weekdays?.iter(Weekday::Mon);
        let days: Vec<_> = days.map(|day| day.to_string().to_lowercase()).collect();
        Some(days.join(","))
    }
}
