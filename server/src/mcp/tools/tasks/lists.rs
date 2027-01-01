use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::summary::{ListKind, ListSummary};
use crate::{
    mcp::{
        caller::Caller,
        server::Server,
        tools::{Failure, summary::Visibility},
    },
    tasks::{Error, lists, model::ListUpdate},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListLists {
    /// Also the archived lists.
    #[serde(default)]
    include_archived: bool,
}

#[derive(Serialize, JsonSchema)]
struct Lists {
    lists: Vec<ListSummary>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateList {
    /// On one line.
    #[schemars(length(min = 1, max = 100))]
    name: String,
    /// `shared` only if the user asked for it: all members can then see and change the list.
    #[serde(default)]
    visibility: Visibility,
    /// `todo` for tasks, schedules, reminders and assignments (shown under To-dos), `checklist` for
    /// shopping, packing and other items to check off (shown under Lists). A checklist is done by itself
    /// when all its items are checked, and open again when one is unchecked or added. Defaults to `todo`.
    #[serde(default)]
    kind: ListKind,
    /// Titles of the first tasks, such as the things to buy.
    #[serde(default)]
    #[schemars(length(max = 50), inner(length(min = 1, max = 200)))]
    items: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateList {
    id: String,
    /// The version you have read. The update is refused if the list was changed since then.
    expected_version: i64,
    #[schemars(length(min = 1, max = 100))]
    name: Option<String>,
    /// `todo` or `checklist`, as in lists_create. The tasks stay as they are.
    kind: Option<ListKind>,
    /// True hides the list and keeps its tasks as they are; false brings it back.
    archived: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShareList {
    id: String,
    /// The version you have read. The call is refused if the list was changed since then.
    expected_version: i64,
    visibility: Visibility,
}

#[derive(Serialize, JsonSchema)]
struct Shared {
    id: String,
    visibility: Visibility,
    version: i64,
}

#[tool_router(router = list_tools, vis = "pub(super)")]
impl Server {
    /// List the user's lists of tasks and the ones shared by other members, the oldest first.
    #[tool(
        title = "List the lists",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn lists_list(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<ListLists>,
    ) -> Result<Json<Lists>, Failure> {
        let lists = lists::list(&self.db, &caller.actor, input.include_archived).await?;
        let lists = lists.into_iter();
        Ok(Json(Lists {
            lists: lists
                .map(|list| ListSummary::new(&caller.actor, list))
                .collect(),
        }))
    }

    /// Create a list with its first tasks: a `todo` for tasks and schedules, or a `checklist` for
    /// shopping, packing and other items to check off. Call lists_list first, to reuse a list that
    /// already exists. The list is private unless visibility is `shared`.
    #[tool(
        title = "Create a list",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn lists_create(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<CreateList>,
    ) -> Result<Json<ListSummary>, Failure> {
        let visibility = input.visibility.into();
        let list = lists::create(
            &self.db,
            &caller.actor,
            &input.name,
            visibility,
            input.kind.into(),
            input.items,
        )
        .await?;
        Ok(Json(ListSummary::new(&caller.actor, list)))
    }

    /// Rename a list, change its kind, archive it or bring it back. To share it, use lists_share.
    #[tool(
        title = "Update a list",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn lists_update(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<UpdateList>,
    ) -> Result<Json<ListSummary>, Failure> {
        if input.name.is_none() && input.kind.is_none() && input.archived.is_none() {
            return Err(Error::Invalid(
                "There is nothing to change: send a name, a kind or archived.",
            )
            .into());
        }
        let update = ListUpdate {
            name: input.name,
            kind: input.kind.map(Into::into),
            archived: input.archived,
        };
        let (id, version) = (&input.id, input.expected_version);
        let list = lists::update(&self.db, &caller.actor, id, version, update).await?;
        Ok(Json(ListSummary::new(&caller.actor, list)))
    }

    /// Share a list or make it private again. Only when the user explicitly asks for it. `shared`
    /// means ALL members, not one person: they see all its tasks, the old ones too, and can change
    /// them. `private` takes the list away from everyone but its owner and unassigns the others.
    #[tool(
        title = "Share a list with all members",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn lists_share(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<ShareList>,
    ) -> Result<Json<Shared>, Failure> {
        let ShareList {
            id,
            expected_version,
            visibility,
        } = input;
        let set = lists::set_visibility(
            &self.db,
            &caller.actor,
            &id,
            expected_version,
            visibility.into(),
        );
        let version = set.await?;
        Ok(Json(Shared {
            id,
            visibility,
            version,
        }))
    }
}
