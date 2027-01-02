//! Moving items between the folders of their drawer.

use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::items_change::SavedItem;
use crate::{
    drawers::{Error, item_move},
    mcp::{caller::Caller, server::Server, tools::Failure},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MoveItems {
    drawer_id: String,
    /// Ids from drawer_items_list, all of this drawer.
    #[schemars(length(min = 1, max = 100))]
    item_ids: Vec<String>,
    /// Id from drawer_folders_list, of a folder in the same drawer. Either this or to_root is needed.
    folder_id: Option<String>,
    /// If true, moves them to the top level of the drawer, out of any folder. Not together with folder_id.
    to_root: Option<bool>,
}

#[derive(Serialize, JsonSchema)]
struct MovedItems {
    /// In the order in which they were sent, each once.
    items: Vec<SavedItem>,
}

/// The folder to move to, or nothing for the top level, which must be asked for.
fn destination(folder_id: Option<&str>, to_root: bool) -> Result<Option<&str>, Error> {
    let message = match (folder_id, to_root) {
        (Some(_), true) => "Send either folder_id or to_root, not both.",
        (None, false) => "Send either folder_id or to_root: true.",
        (folder_id, _) => return Ok(folder_id),
    };
    Err(Error::Invalid(message.to_owned()))
}

#[tool_router(router = drawer_item_move_tools, vis = "pub(super)")]
impl Server {
    /// Move items to a folder of their drawer, or to its top level. Send all of them in one call, up to 100:
    /// either all are moved or none. An item cannot be moved to another drawer.
    #[tool(
        title = "Move items to a folder",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn drawer_items_move(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<MoveItems>,
    ) -> Result<Json<MovedItems>, Failure> {
        let to_root = input.to_root.unwrap_or_default();
        let folder_id = destination(input.folder_id.as_deref(), to_root)?;
        let (actor, drawer_id, ids) = (&caller.actor, &input.drawer_id, &input.item_ids);
        let moved = item_move::move_many(&self.db, actor, drawer_id, ids, folder_id).await?;
        let items = moved.into_iter();
        let items = items.map(|item| SavedItem::new(&self.public_url, item));
        Ok(Json(MovedItems {
            items: items.collect(),
        }))
    }
}
