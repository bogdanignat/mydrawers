use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::Failure;
use crate::{
    mcp::{caller::Caller, server::Server},
    notes::{folders, model},
};

#[derive(Serialize, JsonSchema)]
struct Folder {
    id: String,
    name: String,
    /// Missing for a top level folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_id: Option<String>,
}

impl From<model::Folder> for Folder {
    fn from(folder: model::Folder) -> Self {
        Self {
            id: folder.id,
            name: folder.name,
            parent_id: folder.parent_id,
        }
    }
}

#[derive(Serialize, JsonSchema)]
struct FolderList {
    folders: Vec<Folder>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateFolder {
    /// On one line, different from the other folders in the same place.
    #[schemars(length(min = 1, max = 100))]
    name: String,
    /// Id of the folder to create it in. Leave it out for a top level folder.
    parent_id: Option<String>,
}

#[tool_router(router = folder_tools, vis = "pub(super)")]
impl Server {
    /// List all folders of the user, shown as drawers inside Notes in the web app, with their ids.
    /// Folders are personal: nobody else sees them.
    #[tool(
        title = "List folders",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn folders_list(
        &self,
        Extension(caller): Extension<Caller>,
    ) -> Result<Json<FolderList>, Failure> {
        let folders = folders::list(&self.db, &caller.actor).await?;
        let folders = folders.into_iter().map(Folder::from).collect();
        Ok(Json(FolderList { folders }))
    }

    /// Create a folder, shown as a drawer inside Notes in the web app. Call folders_list
    /// first, to reuse a folder that already exists.
    #[tool(
        title = "Create a folder",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn folders_create(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<CreateFolder>,
    ) -> Result<Json<Folder>, Failure> {
        let parent_id = input.parent_id.as_deref();
        let folder = folders::create(&self.db, &caller.actor, parent_id, &input.name).await?;
        Ok(Json(folder.into()))
    }
}
