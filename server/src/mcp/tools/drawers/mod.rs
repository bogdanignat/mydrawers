//! The tools of the drawers module.

mod batch;
mod charts;
mod comments;
#[expect(
    clippy::module_inception,
    reason = "the tools of the drawers themselves"
)]
mod drawers;
mod files;
mod files_add;
mod files_text;
mod folders;
mod history;
mod items_change;
mod items_find;
mod items_list;
mod items_move;
mod links;
mod people;
#[expect(dead_code, reason = "only the schemas are used")]
mod schema;
mod summary;
mod trash;
mod values_change;
mod values_find;

use rmcp::{
    handler::server::tool::ToolRouter,
    schemars::{self, JsonSchema},
};
use serde::Deserialize;

use crate::{
    drawers::{
        Error, items,
        model::{Actor, Drawer, Item},
        service,
    },
    mcp::server::Server,
};

pub fn tools() -> ToolRouter<Server> {
    Server::drawer_tools()
        + Server::drawer_people_tools()
        + Server::drawer_folder_tools()
        + Server::drawer_item_list_tools()
        + Server::drawer_item_find_tools()
        + Server::drawer_item_change_tools()
        + Server::drawer_item_batch_tools()
        + Server::drawer_item_move_tools()
        + Server::drawer_item_history_tools()
        + Server::drawer_link_tools()
        + Server::drawer_comment_tools()
        + Server::drawer_file_add_tools()
        + Server::drawer_file_tools()
        + Server::drawer_file_text_tools()
        + Server::drawer_trash_tools()
        + Server::drawer_value_find_tools()
        + Server::drawer_value_change_tools()
        + Server::drawer_chart_tools()
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DrawerId {
    /// Id from drawers_list or, to restore it, from drawers_trash_list.
    drawer_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ItemId {
    drawer_id: String,
    /// Id from drawer_items_list or, to restore it, from drawers_trash_list.
    item_id: String,
}

impl Server {
    /// The item, only if it is in this drawer: an item never moves to another one.
    async fn drawer_item(&self, actor: &Actor, id: &ItemId) -> Result<(Drawer, Item), Error> {
        let drawer = service::read(&self.db, actor, &id.drawer_id).await?;
        let item = items::read(&self.db, actor, &id.item_id).await?;
        match item.drawer_id == drawer.id {
            true => Ok((drawer, item)),
            false => Err(Error::NotFound("item")),
        }
    }
}
