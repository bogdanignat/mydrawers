//! The links between items. drawer_items_read shows them.

use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::summary::drawer_url;
use crate::{
    drawers::{links, model::LinkedItem},
    mcp::{caller::Caller, server::Server, tools::Failure},
};

#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
pub struct LinkedItemSummary {
    drawer_id: String,
    drawer_name: String,
    item_id: String,
    title: String,
    /// The page of the linked item in the web app.
    web_url: String,
}

impl LinkedItemSummary {
    pub fn new(public_url: &str, linked: LinkedItem) -> Self {
        let drawer = drawer_url(public_url, &linked.drawer_id);
        Self {
            web_url: format!("{drawer}/items/{}", linked.item_id),
            drawer_id: linked.drawer_id,
            drawer_name: linked.drawer_name,
            item_id: linked.item_id,
            title: linked.title,
        }
    }
}

/// Two items, in any order.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ItemPair {
    drawer_id: String,
    /// Id from drawer_items_list.
    item_id: String,
    /// The drawer of the other item. Can be the same one.
    other_drawer_id: String,
    other_item_id: String,
}

#[derive(Serialize, JsonSchema)]
struct Linked {
    /// Always true, also if they were already linked.
    linked: bool,
}

#[derive(Serialize, JsonSchema)]
struct Unlinked {
    /// False if they were not linked.
    removed: bool,
}

#[tool_router(router = drawer_link_tools, vis = "pub(super)")]
impl Server {
    /// Link two items that belong together, from the same drawer or from different ones, such as a car
    /// and the invoice of its service. The link has no direction: drawer_items_read shows it on both
    /// items, but only to those who see both drawers. An item can have at most 50 links, counting also
    /// those to items in the trash or in drawers that the user cannot see.
    #[tool(
        title = "Link two items",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn drawer_items_link(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<ItemPair>,
    ) -> Result<Json<Linked>, Failure> {
        links::link(
            &self.db,
            &caller.actor,
            &input.drawer_id,
            &input.item_id,
            &input.other_drawer_id,
            &input.other_item_id,
        )
        .await?;
        Ok(Json(Linked { linked: true }))
    }

    /// Remove the link between two items, in any order. The items themselves stay as they are, and
    /// drawer_items_link can link them again.
    #[tool(
        title = "Unlink two items",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn drawer_items_unlink(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<ItemPair>,
    ) -> Result<Json<Unlinked>, Failure> {
        let removed = links::unlink(
            &self.db,
            &caller.actor,
            &input.drawer_id,
            &input.item_id,
            &input.other_drawer_id,
            &input.other_item_id,
        )
        .await?;
        Ok(Json(Unlinked { removed }))
    }
}
