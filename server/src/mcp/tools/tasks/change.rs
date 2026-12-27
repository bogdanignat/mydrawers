use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::Deserialize;

use super::{reminder::Reminder, repeat::Repeat, summary::TaskSummary};
use crate::{
    mcp::{caller::Caller, server::Server, tools::Failure},
    tasks::{
        Error,
        model::{self, TaskUpdate},
        service,
    },
};

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
enum Field {
    Details,
    Due,
    Time,
    Duration,
    Repeat,
    Reminder,
    Assignee,
}

impl From<Field> for model::Field {
    fn from(field: Field) -> Self {
        match field {
            Field::Details => Self::Details,
            Field::Due => Self::Due,
            Field::Time => Self::Time,
            Field::Duration => Self::Duration,
            Field::Repeat => Self::Repeat,
            Field::Reminder => Self::Reminder,
            Field::Assignee => Self::Assignee,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateTask {
    id: String,
    /// The version you have read. The update is refused if the task was changed since then.
    expected_version: i64,
    /// On one line.
    #[schemars(length(min = 1, max = 200))]
    title: Option<String>,
    /// The whole new text, at most 4 KB.
    details: Option<String>,
    /// As YYYY-MM-DD. A time that the task has stays the same. For a repeating task, the first day
    /// from which it repeats.
    due_on: Option<String>,
    /// When the activity starts, as HH:MM in the time zone of the user who is asking.
    due_time: Option<String>,
    #[schemars(range(min = 1, max = 1440))]
    duration_minutes: Option<i64>,
    /// Replaces the whole rule: send also the parts that stay the same.
    repeat: Option<Repeat>,
    /// Replaces the reminder. Only if the user asked for it or agreed to it: ask him or propose it, do
    /// not add it on your own.
    reminder: Option<Reminder>,
    /// Id from members_list. In a private list, only its owner.
    assigned_to: Option<String>,
    /// Fields to empty. `due` also removes the time, the duration, the repetition and the reminder,
    /// `time` also the duration and a reminder in minutes. Without its repetition, a task also loses
    /// which days were done or skipped.
    #[serde(default)]
    clear: Vec<Field>,
}

#[tool_router(router = task_change_tools, vis = "pub(super)")]
impl Server {
    /// Change a task; what you leave out stays as it is. Read it first with tasks_list or agenda_read,
    /// for its version. To mark it as done, use tasks_complete. For a repeating task, this changes all its
    /// days; for only one of them, use occurrences_update.
    #[tool(
        title = "Update a task",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn tasks_update(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<UpdateTask>,
    ) -> Result<Json<TaskSummary>, Failure> {
        let update = TaskUpdate {
            title: input.title,
            details: input.details,
            due_on: input.due_on,
            due_time: input.due_time,
            duration_minutes: input.duration_minutes,
            repeat: input.repeat.map(Into::into),
            reminder: input.reminder.map(Into::into),
            assigned_to: input.assigned_to,
            clear: input.clear.into_iter().map(model::Field::from).collect(),
        };
        if update == TaskUpdate::default() {
            return Err(
                Error::Invalid("There is nothing to change: send a field or clear.").into(),
            );
        }
        let (id, version) = (&input.id, input.expected_version);
        let task = service::update(&self.db, &caller.actor, id, version, update).await?;
        Ok(Json(task.into()))
    }
}
