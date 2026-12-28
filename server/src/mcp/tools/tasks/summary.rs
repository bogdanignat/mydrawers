use chrono::{DateTime, SecondsFormat};
use chrono_tz::Tz;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use super::{reminder::Reminder, repeat::Repeat};
use crate::{
    mcp::tools::summary::{Visibility, iso_date},
    tasks::model::{self, Actor, List, Task},
};

#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
pub struct Person {
    id: String,
    name: String,
}

impl From<model::Person> for Person {
    fn from(person: model::Person) -> Self {
        Self {
            id: person.id,
            name: person.name,
        }
    }
}

impl From<(String, String)> for Person {
    fn from((id, name): (String, String)) -> Self {
        Self { id, name }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum State {
    Open,
    Done,
    Skipped,
}

impl From<State> for model::State {
    fn from(state: State) -> Self {
        match state {
            State::Open => Self::Open,
            State::Done => Self::Done,
            State::Skipped => Self::Skipped,
        }
    }
}

impl From<model::State> for State {
    fn from(state: model::State) -> Self {
        match state {
            model::State::Open => Self::Open,
            model::State::Done => Self::Done,
            model::State::Skipped => Self::Skipped,
        }
    }
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum ListKind {
    #[default]
    Todo,
    Checklist,
}

impl From<ListKind> for model::ListKind {
    fn from(kind: ListKind) -> Self {
        match kind {
            ListKind::Todo => Self::Todo,
            ListKind::Checklist => Self::Checklist,
        }
    }
}

impl From<model::ListKind> for ListKind {
    fn from(kind: model::ListKind) -> Self {
        match kind {
            model::ListKind::Todo => Self::Todo,
            model::ListKind::Checklist => Self::Checklist,
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct ListSummary {
    id: String,
    name: String,
    /// Name of the user who owns the list.
    owner: String,
    owned_by_you: bool,
    /// `todo`: tasks and schedules. `checklist`: things to check off, such as shopping.
    kind: ListKind,
    /// `shared`: all members see the list and can change its tasks.
    visibility: Visibility,
    archived: bool,
    /// How many tasks are not done.
    open_tasks: i64,
    /// Only a `checklist` can be done: it has items and all of them are checked.
    done: bool,
    /// Grows with every change of the list itself. Needed by lists_update and lists_share.
    version: i64,
    /// Name of the user who made the last change.
    last_changed_by: String,
    /// Last change, as an ISO 8601 date in UTC.
    updated_at: String,
}

impl ListSummary {
    pub fn new(actor: &Actor, list: List) -> Self {
        Self {
            owned_by_you: list.owner_id == actor.user.id,
            kind: list.kind.into(),
            done: list.is_done(),
            id: list.id,
            name: list.name,
            owner: list.owner_name,
            visibility: list.visibility.into(),
            archived: list.archived_at.is_some(),
            open_tasks: list.open_tasks,
            version: list.version,
            last_changed_by: list.last_actor_name,
            updated_at: iso_date(list.updated_at),
        }
    }
}

/// A task. What is empty is left out.
#[derive(Serialize, JsonSchema)]
pub struct TaskSummary {
    id: String,
    title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[schemars(default)]
    details: String,
    list_id: String,
    /// Name of the list.
    list: String,
    /// Whether all members see the task.
    list_shared: bool,
    /// For a repeating task, the first day from which it repeats.
    #[serde(skip_serializing_if = "Option::is_none")]
    due_on: Option<String>,
    /// When the activity starts, in `timezone`.
    #[serde(skip_serializing_if = "Option::is_none")]
    due_time: Option<String>,
    /// IANA name. Only for a task with due_time or with a reminder at a given time.
    #[serde(skip_serializing_if = "Option::is_none")]
    timezone: Option<String>,
    /// The exact moment of due_on and due_time, as an ISO 8601 date with its offset. For a
    /// repeating task, when it comes first.
    #[serde(skip_serializing_if = "Option::is_none")]
    starts_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_minutes: Option<i64>,
    /// Missing if the task does not repeat.
    #[serde(skip_serializing_if = "Option::is_none")]
    repeat: Option<Repeat>,
    /// Missing if the task has no reminder. A time is in `timezone`.
    #[serde(skip_serializing_if = "Option::is_none")]
    reminder: Option<Reminder>,
    /// Who takes care of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    assigned_to: Option<Person>,
    /// Missing if the task is not done.
    #[serde(skip_serializing_if = "Option::is_none")]
    completed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    completed_by: Option<String>,
    /// Missing if the task is not in the trash.
    #[serde(skip_serializing_if = "Option::is_none")]
    trashed_at: Option<String>,
    /// Grows with every change. Needed by tasks_update.
    version: i64,
    /// Name of the user who made the last change.
    last_changed_by: String,
    /// Last change, as an ISO 8601 date in UTC.
    updated_at: String,
}

impl From<Task> for TaskSummary {
    fn from(task: Task) -> Self {
        let content = task.content;
        let schedule = content.schedule;
        let (starts_at, first) = (schedule.starts_at(), schedule.due_day());
        let assignee = content.assigned_to.zip(task.assignee_name);
        Self {
            id: task.id,
            title: content.title,
            details: content.details,
            list_id: task.list_id,
            list: task.list_name,
            list_shared: task.list_visibility == model::Visibility::Shared,
            starts_at: starts_at.map(iso_moment),
            due_on: schedule.due_on,
            due_time: schedule.due_time,
            timezone: schedule.timezone,
            duration_minutes: schedule.duration_minutes,
            repeat: schedule.repeat.map(|repeat| Repeat::new(repeat, first)),
            reminder: schedule.reminder.map(Reminder::from),
            assigned_to: assignee.map(Person::from),
            completed_at: task.completed_at.map(iso_date),
            completed_by: task.completed_by_name,
            trashed_at: task.deleted_at.map(iso_date),
            version: task.version,
            last_changed_by: task.last_actor_name,
            updated_at: iso_date(task.updated_at),
        }
    }
}

/// With the offset of its time zone.
pub fn iso_moment(moment: DateTime<Tz>) -> String {
    moment.to_rfc3339_opts(SecondsFormat::Secs, true)
}
