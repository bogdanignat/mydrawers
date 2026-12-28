use super::schedule::Schedule;
pub use super::{
    reminder::Reminder,
    repeat::{Every, Repeat},
};
use crate::notes::cursor::Cursor;
pub use crate::{
    actor::{Actor, RecordedActor, Visibility},
    repo::members::Person,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum ListKind {
    #[default]
    Todo,
    /// Things to check off, such as a shopping list. The only kind that can be done.
    Checklist,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct List {
    pub id: String,
    pub owner_id: String,
    pub owner_name: String,
    pub name: String,
    pub kind: ListKind,
    pub visibility: Visibility,
    pub version: i64,
    #[sqlx(flatten)]
    pub last_actor: RecordedActor,
    pub last_actor_name: String,
    pub archived_at: Option<i64>,
    pub open_tasks: i64,
    /// Open or done, without those in the trash.
    pub total_tasks: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl List {
    pub fn is_done(&self) -> bool {
        self.kind == ListKind::Checklist && self.total_tasks > 0 && self.open_tasks == 0
    }
}

/// What is `None` stays as it is.
#[derive(Debug, Default)]
pub struct ListUpdate {
    pub name: Option<String>,
    pub kind: Option<ListKind>,
    pub archived: Option<bool>,
}

/// What the members write in a task.
#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct Content {
    pub title: String,
    pub details: String,
    #[sqlx(flatten)]
    pub schedule: Schedule,
    pub assigned_to: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Task {
    pub id: String,
    pub list_id: String,
    pub list_name: String,
    pub list_visibility: Visibility,
    pub list_archived: bool,
    #[sqlx(flatten)]
    pub content: Content,
    pub assignee_name: Option<String>,
    pub completed_at: Option<i64>,
    pub completed_by_name: Option<String>,
    pub version: i64,
    #[sqlx(flatten)]
    pub last_actor: RecordedActor,
    pub last_actor_name: String,
    pub deleted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What is `None` stays as it is; in a new task it stays empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskUpdate {
    pub title: Option<String>,
    pub details: Option<String>,
    pub due_on: Option<String>,
    pub due_time: Option<String>,
    pub duration_minutes: Option<i64>,
    /// Replaces the whole rule.
    pub repeat: Option<Repeat>,
    pub reminder: Option<Reminder>,
    pub assigned_to: Option<String>,
    pub clear: Vec<Field>,
}

/// What can be emptied. Without a date there is no time, no repetition and no reminder; without a
/// time there is no duration and no reminder in minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Details,
    Due,
    Time,
    Duration,
    Repeat,
    Reminder,
    Assignee,
}

#[derive(Debug)]
pub struct Created {
    pub task: Task,
    /// The same task was already open in the list, so it was left as it is.
    pub existed: bool,
}

#[derive(Debug, Clone, Copy, Default, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Open,
    Done,
    /// Open or done.
    All,
    Trashed,
}

#[derive(Debug, Default)]
pub struct TaskFilter {
    /// Without it, tasks in archived lists are left out.
    pub list_id: Option<String>,
    pub status: Status,
    pub assigned_to_me: bool,
    /// Both days are included. Tasks without a date do not match.
    pub due_from: Option<String>,
    pub due_to: Option<String>,
}

#[derive(Debug)]
pub struct TaskPage {
    pub tasks: Vec<Task>,
    /// `None` on the last page.
    pub next: Option<Cursor>,
}

/// A task that does not repeat is open or done; one day of a repeating task can also be skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum State {
    Open,
    Done,
    Skipped,
}

/// One day of a repeating task.
#[derive(Debug, Clone)]
pub struct Occurrence {
    pub task_id: String,
    pub occurs_on: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub timezone: Option<String>,
}
