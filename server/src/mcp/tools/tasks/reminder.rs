use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::tasks::model;

/// When the user is told about a task, on each of its days: one of the two.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Reminder {
    /// Only for a task with due_time: how many minutes before it.
    MinutesBefore(#[schemars(range(min = 0, max = 1440))] i64),
    /// Only for a task without due_time: a time on its day, as HH:MM. Send it in the time zone of the
    /// user who is asking; in a task that you read, it is in the task's `timezone`.
    Time(String),
}

impl From<Reminder> for model::Reminder {
    fn from(reminder: Reminder) -> Self {
        match reminder {
            Reminder::MinutesBefore(minutes) => Self::Before(minutes),
            Reminder::Time(time) => Self::At(time),
        }
    }
}

impl From<model::Reminder> for Reminder {
    fn from(reminder: model::Reminder) -> Self {
        match reminder {
            model::Reminder::Before(minutes) => Self::MinutesBefore(minutes),
            model::Reminder::At(time) => Self::Time(time),
        }
    }
}
