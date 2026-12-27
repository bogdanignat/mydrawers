//! On which days a task comes, and at what moment. Nothing here reads the database or the clock.

use chrono::{
    DateTime, Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone, WeekdaySet,
};
use chrono_tz::{GapInfo, Tz};

use super::schedule::{Schedule, TIME, parse_date};

impl Schedule {
    /// The days between `from` and `to`, both included, on the calendar of the task.
    pub fn days(&self, from: NaiveDate, to: NaiveDate) -> impl Iterator<Item = NaiveDate> + use<> {
        let due_day = self.due_day();
        let repeat = self.repeat.as_ref();
        let last = match repeat {
            None => due_day,
            Some(repeat) => match &repeat.until {
                None => Some(to),
                Some(until) => parse_date(until),
            },
        };
        let weekdays = repeat
            .zip(due_day)
            .and_then(|(repeat, first)| repeat.weekly_on(first))
            .unwrap_or(WeekdaySet::ALL);
        let from = due_day.map(|first| first.max(from));
        let to = last.map(|last| last.min(to));
        let days = from.zip(to).into_iter().flat_map(|(from, to)| {
            let days = from.iter_days();
            days.take_while(move |day| *day <= to)
        });
        days.filter(move |day| weekdays.contains(day.weekday()))
    }

    pub fn comes_on(&self, day: NaiveDate) -> bool {
        self.days(day, day).next().is_some()
    }

    /// `None` without a date, or if the task would never come.
    pub fn first_day(&self) -> Option<NaiveDate> {
        let due_day = self.due_day()?;
        // Every weekday comes within a week.
        self.days(due_day, due_day + Days::new(6)).next()
    }

    /// The exact moment on one of its days, for a task with a time.
    pub fn starts_on(&self, day: NaiveDate) -> Option<DateTime<Tz>> {
        self.moment(day, self.due_time.as_ref()?)
    }

    /// The exact moment of a local time on one of its days.
    pub(super) fn moment(&self, day: NaiveDate, time: &str) -> Option<DateTime<Tz>> {
        let (local, timezone) = self.local(day, time)?;
        if let Some(gap) = GapInfo::new(&local, &timezone) {
            // Measured with the clock from before the gap, which moves it forward by the gap.
            let (_, before) = gap.begin?;
            return Some(timezone.from_utc_datetime(&(local - before.fix())));
        }
        // A time that comes twice, when the clocks go back, means the first one.
        timezone.from_local_datetime(&local).earliest()
    }

    /// The exact moment when the task comes first.
    pub fn starts_at(&self) -> Option<DateTime<Tz>> {
        self.starts_on(self.first_day()?)
    }

    pub(super) fn is_skipped_by_clocks(&self) -> bool {
        let day = self.due_day().zip(self.due_time.as_ref());
        let local = day.and_then(|(day, time)| self.local(day, time));
        local.is_none_or(|(local, timezone)| {
            timezone.from_local_datetime(&local).earliest().is_none()
        })
    }

    fn local(&self, day: NaiveDate, time: &str) -> Option<(NaiveDateTime, Tz)> {
        let time = NaiveTime::parse_from_str(time, TIME).ok()?;
        let timezone = self.timezone.as_ref()?.parse().ok()?;
        Some((day.and_time(time), timezone))
    }
}

#[cfg(test)]
mod tests {
    use chrono::Weekday::{self, *};

    use super::*;
    use crate::tasks::model::{Every, Repeat};

    fn day(text: &str) -> NaiveDate {
        parse_date(text).unwrap()
    }

    fn series(due_on: &str, every: Every, weekdays: &[Weekday], until: Option<&str>) -> Schedule {
        let weekdays: WeekdaySet = weekdays.iter().copied().collect();
        Schedule {
            due_on: Some(due_on.to_owned()),
            repeat: Some(Repeat {
                every,
                weekdays: (!weekdays.is_empty()).then_some(weekdays),
                until: until.map(str::to_owned),
            }),
            ..Schedule::default()
        }
    }

    fn at(time: &str, schedule: Schedule) -> Schedule {
        Schedule {
            due_time: Some(time.to_owned()),
            timezone: Some("Europe/Bucharest".to_owned()),
            ..schedule
        }
    }

    fn days(schedule: &Schedule, from: &str, to: &str) -> Vec<String> {
        let days = schedule.days(day(from), day(to));
        days.map(|day| day.to_string()).collect()
    }

    #[test]
    fn a_weekly_task_comes_on_its_weekdays_until_its_last_day() {
        // 2026-12-30 is a Wednesday.
        let gym = series("2026-12-30", Every::Weekly, &[Mon, Wed], Some("2027-01-11"));
        let all = ["2026-12-30", "2027-01-04", "2027-01-06", "2027-01-11"];
        assert_eq!(days(&gym, "2026-12-01", "2027-02-01"), all);
        assert_eq!(days(&gym, "2027-01-04", "2027-01-06"), all[1..3]);
        assert!(days(&gym, "2027-01-12", "2027-02-01").is_empty());
        assert!(gym.comes_on(day("2027-01-11")) && !gym.comes_on(day("2027-01-05")));
        assert!(!gym.comes_on(day("2026-12-28")));

        let own_day = series("2026-12-30", Every::Weekly, &[], None);
        let all = ["2026-12-30", "2027-01-06", "2027-01-13"];
        assert_eq!(days(&own_day, "2026-12-01", "2027-01-19"), all);
        let later = series("2026-12-30", Every::Weekly, &[Tue], None);
        assert_eq!(later.first_day(), Some(day("2027-01-05")));
        let never = series("2026-12-30", Every::Weekly, &[Tue], Some("2027-01-04"));
        assert_eq!(never.first_day(), None);
    }

    #[test]
    fn daily_and_single_tasks_come_from_their_date_on() {
        let daily = series("2026-12-30", Every::Daily, &[], Some("2027-01-01"));
        let all = ["2026-12-30", "2026-12-31", "2027-01-01"];
        assert_eq!(days(&daily, "2026-01-01", "2027-12-31"), all);
        let once = Schedule {
            repeat: None,
            ..daily
        };
        assert_eq!(days(&once, "2026-01-01", "2027-12-31"), all[..1]);
        assert!(days(&once, "2026-12-31", "2027-12-31").is_empty());
        assert!(days(&Schedule::default(), "2026-01-01", "2026-01-31").is_empty());
    }

    #[test]
    fn a_series_keeps_its_local_time_over_clock_changes() {
        let moments = |time, first: &str, last: &str| {
            let series = at(time, series(first, Every::Daily, &[], None));
            let days = series.days(day(first), day(last));
            let moments = days.map(|day| series.starts_on(day).unwrap().to_rfc3339());
            moments.collect::<Vec<_>>()
        };
        assert_eq!(
            moments("18:00", "2027-03-27", "2027-03-28"),
            ["2027-03-27T18:00:00+02:00", "2027-03-28T18:00:00+03:00"]
        );
        // The clocks go from 03:00 to 04:00.
        assert_eq!(
            moments("03:30", "2027-03-27", "2027-03-29"),
            [
                "2027-03-27T03:30:00+02:00",
                "2027-03-28T04:30:00+03:00",
                "2027-03-29T03:30:00+03:00",
            ]
        );
        // The clocks go from 04:00 back to 03:00.
        assert_eq!(
            moments("03:30", "2027-10-30", "2027-11-01"),
            [
                "2027-10-30T03:30:00+03:00",
                "2027-10-31T03:30:00+03:00",
                "2027-11-01T03:30:00+02:00",
            ]
        );
    }
}
