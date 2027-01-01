use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::{reminder::Reminder, repeat::Repeat, summary::TaskSummary};
use crate::{
    mcp::{caller::Caller, server::Server, tools::Failure},
    tasks::{
        model::{Created, TaskUpdate},
        service,
    },
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
struct NewTask {
    /// On one line.
    #[schemars(length(min = 1, max = 200))]
    title: String,
    /// Plain text, at most 4 KB.
    details: Option<String>,
    /// As YYYY-MM-DD.
    due_on: Option<String>,
    /// When the activity starts, as HH:MM in the user's time zone. Needs due_on. Leave it out if the
    /// user gave no time.
    due_time: Option<String>,
    /// Needs due_time.
    #[schemars(range(min = 1, max = 1440))]
    duration_minutes: Option<i64>,
    /// Needs due_on, the first day from which the task repeats.
    repeat: Option<Repeat>,
    /// Needs due_on. Only if the user asked for a reminder or agreed to one: ask him or propose it, do
    /// not add it on your own.
    reminder: Option<Reminder>,
    /// Id from members_list. In a private list, only its owner. This does not share the list.
    assigned_to: Option<String>,
}

impl From<NewTask> for TaskUpdate {
    fn from(task: NewTask) -> Self {
        Self {
            title: Some(task.title),
            details: task.details,
            due_on: task.due_on,
            due_time: task.due_time,
            duration_minutes: task.duration_minutes,
            repeat: task.repeat.map(Into::into),
            reminder: task.reminder.map(Into::into),
            assigned_to: task.assigned_to,
            clear: Vec::new(),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateTasks {
    /// Id from lists_list.
    list_id: String,
    #[schemars(length(min = 1, max = 50))]
    tasks: Vec<NewTask>,
}

#[derive(Serialize, JsonSchema)]
struct CreatedTask {
    /// True if a task with this title and exactly the same date, time, duration and repetition was
    /// already open in the list. It is returned as it was, also its reminder, and nothing was added.
    already_existed: bool,
    #[serde(flatten)]
    task: TaskSummary,
}

#[derive(Serialize, JsonSchema)]
struct CreatedTasks {
    /// In the order in which they were sent.
    tasks: Vec<CreatedTask>,
}

impl From<Created> for CreatedTask {
    fn from(created: Created) -> Self {
        Self {
            already_existed: created.existed,
            task: created.task.into(),
        }
    }
}

#[tool_router(router = task_create_tools, vis = "pub(super)")]
impl Server {
    /// Add tasks to a list, all in one call: either all are saved or none. Find the list with lists_list,
    /// and create one only if none fits. A weekly schedule is made of tasks that repeat weekly, with a time
    /// and a duration: agree on all of it with the user first, then save it in a single call. A task that is
    /// already open in the list, with the same title and schedule, is not added again.
    #[tool(
        title = "Add tasks",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn tasks_create(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<CreateTasks>,
    ) -> Result<Json<CreatedTasks>, Failure> {
        let tasks = input.tasks.into_iter().map(TaskUpdate::from).collect();
        let created = service::create(&self.db, &caller.actor, &input.list_id, tasks).await?;
        let tasks = created.into_iter().map(CreatedTask::from).collect();
        Ok(Json(CreatedTasks { tasks }))
    }
}
