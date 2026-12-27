use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::summary::TaskSummary;
use crate::{
    mcp::{caller::Caller, server::Server, tools::Failure},
    tasks::status::{Change, change},
};

fn default_done() -> bool {
    true
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CompleteTasks {
    #[schemars(length(min = 1, max = 50))]
    ids: Vec<String>,
    /// False marks them as not done.
    #[serde(default = "default_done")]
    done: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TaskIds {
    #[schemars(length(min = 1, max = 50))]
    ids: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct ChangedTasks {
    tasks: Vec<TaskSummary>,
}

impl Server {
    async fn change_status(
        &self,
        caller: &Caller,
        ids: &[String],
        to: Change,
    ) -> Result<Json<ChangedTasks>, Failure> {
        let tasks = change(&self.db, &caller.actor, ids, to).await?;
        let tasks = tasks.into_iter().map(TaskSummary::from).collect();
        Ok(Json(ChangedTasks { tasks }))
    }
}

#[tool_router(router = task_status_tools, vis = "pub(super)")]
impl Server {
    /// Mark tasks as done, or as not done with done = false. Either all are changed or none. For a
    /// day of a repeating task, use occurrences_update.
    #[tool(
        title = "Complete tasks",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn tasks_complete(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<CompleteTasks>,
    ) -> Result<Json<ChangedTasks>, Failure> {
        let to = match input.done {
            true => Change::Complete,
            false => Change::Reopen,
        };
        self.change_status(&caller, &input.ids, to).await
    }

    /// Delete tasks. This is reversible with tasks_restore. For finished tasks, use tasks_complete
    /// instead.
    #[tool(
        title = "Move tasks to the trash",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn tasks_trash(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<TaskIds>,
    ) -> Result<Json<ChangedTasks>, Failure> {
        self.change_status(&caller, &input.ids, Change::Trash).await
    }

    /// Bring back deleted tasks, which tasks_list shows with status = `trashed`.
    #[tool(
        title = "Restore tasks",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn tasks_restore(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<TaskIds>,
    ) -> Result<Json<ChangedTasks>, Failure> {
        self.change_status(&caller, &input.ids, Change::Restore)
            .await
    }
}
