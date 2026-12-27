use chrono::NaiveDate;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::tasks::model;

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl From<Weekday> for chrono::Weekday {
    fn from(day: Weekday) -> Self {
        match day {
            Weekday::Mon => Self::Mon,
            Weekday::Tue => Self::Tue,
            Weekday::Wed => Self::Wed,
            Weekday::Thu => Self::Thu,
            Weekday::Fri => Self::Fri,
            Weekday::Sat => Self::Sat,
            Weekday::Sun => Self::Sun,
        }
    }
}

impl From<chrono::Weekday> for Weekday {
    fn from(day: chrono::Weekday) -> Self {
        match day {
            chrono::Weekday::Mon => Self::Mon,
            chrono::Weekday::Tue => Self::Tue,
            chrono::Weekday::Wed => Self::Wed,
            chrono::Weekday::Thu => Self::Thu,
            chrono::Weekday::Fri => Self::Fri,
            chrono::Weekday::Sat => Self::Sat,
            chrono::Weekday::Sun => Self::Sun,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
enum Every {
    Daily,
    Weekly,
}

/// How a task repeats, from due_on on, at the same local time.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Repeat {
    every: Every,
    /// Only for `weekly`. Without them, the weekday of due_on.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 7))]
    weekdays: Option<Vec<Weekday>>,
    /// The last day, included, as YYYY-MM-DD. Without it, the task repeats forever.
    #[serde(skip_serializing_if = "Option::is_none")]
    until: Option<String>,
}

impl Repeat {
    /// `first` is the date of the task.
    pub fn new(repeat: model::Repeat, first: Option<NaiveDate>) -> Self {
        let weekdays = first.and_then(|first| repeat.weekly_on(first));
        let weekdays = weekdays.map(|days| days.iter(chrono::Weekday::Mon));
        Self {
            every: match repeat.every {
                model::Every::Daily => Every::Daily,
                model::Every::Weekly => Every::Weekly,
            },
            weekdays: weekdays.map(|days| days.map(Weekday::from).collect()),
            until: repeat.until,
        }
    }
}

impl From<Repeat> for model::Repeat {
    fn from(repeat: Repeat) -> Self {
        let weekdays = repeat.weekdays.map(IntoIterator::into_iter);
        Self {
            every: match repeat.every {
                Every::Daily => model::Every::Daily,
                Every::Weekly => model::Every::Weekly,
            },
            weekdays: weekdays.map(|days| days.map(chrono::Weekday::from).collect()),
            until: repeat.until,
        }
    }
}
