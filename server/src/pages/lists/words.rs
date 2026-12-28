//! The schedule of a task, in words.

use chrono::{NaiveDate, Weekday};

use crate::tasks::model::Content;

/// The date and time as they were written, because they are not a moment in UTC.
pub fn due(content: &Content) -> Option<String> {
    let schedule = &content.schedule;
    let day = readable(schedule.due_on.as_ref()?);
    let start = match schedule.repeat {
        Some(_) => "From",
        None => "Due",
    };
    Some(match (&schedule.due_time, &schedule.timezone) {
        (Some(time), Some(timezone)) => format!("{start} {day}, {time} ({timezone})"),
        _ => format!("{start} {day}"),
    })
}

pub fn repeats(content: &Content) -> Option<String> {
    let repeat = content.schedule.repeat.as_ref()?;
    let mut words = match repeat.weekly_on(content.schedule.due_day()?) {
        None => "Repeats every day".to_owned(),
        Some(days) => {
            let days: Vec<_> = days.iter(Weekday::Mon).map(|day| day.to_string()).collect();
            format!("Repeats every week on {}", days.join(", "))
        }
    };
    if let Some(until) = &repeat.until {
        words += &format!(" until {}", readable(until));
    }
    Some(words)
}

fn readable(date: &str) -> String {
    match date.parse::<NaiveDate>() {
        Ok(day) => day.format("%-d %b %Y").to_string(),
        Err(_) => date.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::model::{Every, Repeat};

    #[test]
    fn schedules_are_written_in_words() {
        let mut content = Content::default();
        assert_eq!((due(&content), repeats(&content)), (None, None));

        // A Monday. The time zone alone can belong to the reminder.
        content.schedule.due_on = Some("2027-01-04".to_owned());
        content.schedule.timezone = Some("Europe/Bucharest".to_owned());
        assert_eq!(due(&content).unwrap(), "Due 4 Jan 2027");
        content.schedule.due_time = Some("18:00".to_owned());
        let expected = "Due 4 Jan 2027, 18:00 (Europe/Bucharest)";
        assert_eq!(due(&content).unwrap(), expected);

        for (every, weekdays, until, expected) in [
            (Every::Daily, None, None, "Repeats every day"),
            (Every::Weekly, None, None, "Repeats every week on Mon"),
            (
                Every::Weekly,
                Some([Weekday::Fri, Weekday::Tue].into_iter().collect()),
                Some("2027-03-01".to_owned()),
                "Repeats every week on Tue, Fri until 1 Mar 2027",
            ),
        ] {
            content.schedule.repeat = Some(Repeat {
                every,
                weekdays,
                until,
            });
            assert_eq!(repeats(&content).unwrap(), expected);
        }
        assert!(due(&content).unwrap().starts_with("From 4 Jan 2027, 18:00"));
    }
}
