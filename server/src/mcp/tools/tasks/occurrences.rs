use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::summary::State;
use crate::{
    mcp::{caller::Caller, server::Server, tools::Failure},
    tasks::{model, occurrences},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
struct Occurrence {
    /// A task that repeats.
    task_id: String,
    /// One of its days, as YYYY-MM-DD: occurs_on from agenda_read.
    occurs_on: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateOccurrences {
    #[schemars(length(min = 1, max = 50))]
    occurrences: Vec<Occurrence>,
    /// The new state of all of them. `open` takes back `done` and `skipped`.
    state: State,
}

#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
struct UpdatedOccurrence {
    task_id: String,
    title: String,
    occurs_on: String,
    state: State,
}

#[derive(Serialize, JsonSchema)]
struct UpdatedOccurrences {
    /// In the order in which they were sent.
    occurrences: Vec<UpdatedOccurrence>,
}

#[tool_router(router = occurrence_tools, vis = "pub(super)")]
impl Server {
    /// Mark single days of repeating tasks as done, skipped or open again; the other days stay as
    /// they are. Either all are changed or none. To move only one day, skip it here and add a
    /// separate task with tasks_create.
    #[tool(
        title = "Mark days of repeating tasks",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn occurrences_update(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<UpdateOccurrences>,
    ) -> Result<Json<UpdatedOccurrences>, Failure> {
        let all = input.occurrences.into_iter().map(|one| model::Occurrence {
            task_id: one.task_id,
            occurs_on: one.occurs_on,
        });
        let all: Vec<_> = all.collect();
        let tasks = occurrences::mark(&self.db, &caller.actor, &all, input.state.into()).await?;
        let updated = tasks
            .into_iter()
            .zip(all)
            .map(|(task, one)| UpdatedOccurrence {
                task_id: one.task_id,
                title: task.content.title,
                occurs_on: one.occurs_on,
                state: input.state,
            });
        Ok(Json(UpdatedOccurrences {
            occurrences: updated.collect(),
        }))
    }
}
