use std::collections::BTreeMap;

use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::{
    ItemId,
    summary::{Deleted, ItemDetails, item_url},
};
use crate::{
    drawers::{Error, files, items, model::ItemUpdate},
    mcp::{caller::Caller, server::Server, tools::Failure},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
struct NewItem {
    /// On one line.
    #[schemars(length(min = 1, max = 200))]
    title: String,
    /// Plain text.
    #[schemars(length(max = 2000))]
    notes: Option<String>,
    /// Values by the keys of the drawer's fields. All are strings: a number as `"12.5"`, a date as
    /// `"YYYY-MM-DD"`, a choice exactly as in the view_spec.
    #[serde(default)]
    fields: BTreeMap<String, String>,
    /// As YYYY-MM-DD. The drawer's due_label says what it means.
    due_on: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateItems {
    /// Id from drawers_list.
    drawer_id: String,
    #[schemars(length(min = 1, max = 50))]
    items: Vec<NewItem>,
}

#[derive(Serialize, JsonSchema)]
struct CreatedItem {
    id: String,
    title: String,
    version: i64,
    /// The page of the item in the web app, where the user can add files.
    web_url: String,
}

#[derive(Serialize, JsonSchema)]
struct CreatedItems {
    /// In the order in which they were sent.
    items: Vec<CreatedItem>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateItem {
    drawer_id: String,
    item_id: String,
    /// The version you have read. The update is refused if the item was changed since then.
    expected_version: i64,
    #[schemars(length(min = 1, max = 200))]
    title: Option<String>,
    /// The whole new text. Empty to remove it.
    #[schemars(length(max = 2000))]
    notes: Option<String>,
    /// Only the fields that change, as in drawer_items_create. An empty value removes the old one.
    #[serde(default)]
    fields: BTreeMap<String, String>,
    /// As YYYY-MM-DD. Empty to remove it.
    due_on: Option<String>,
}

#[tool_router(router = drawer_item_change_tools, vis = "pub(super)")]
impl Server {
    /// Add items to a drawer, all in one call: either all are saved or none. Read the drawer first,
    /// for the keys of its fields.
    #[tool(
        title = "Add items to a drawer",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn drawer_items_create(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<CreateItems>,
    ) -> Result<Json<CreatedItems>, Failure> {
        let new = input.items.into_iter().map(|item| ItemUpdate {
            title: Some(item.title),
            notes: item.notes,
            fields: item.fields,
            due_on: item.due_on,
        });
        let (actor, new) = (&caller.actor, new.collect());
        let created = items::create(&self.db, actor, &input.drawer_id, new).await?;
        let items = created.into_iter().map(|item| CreatedItem {
            web_url: item_url(&self.public_url, &item),
            id: item.id,
            title: item.content.title,
            version: item.version,
        });
        Ok(Json(CreatedItems {
            items: items.collect(),
        }))
    }

    /// Change an item; what you leave out stays as it is. The old values are not kept.
    #[tool(
        title = "Update an item",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn drawer_items_update(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<UpdateItem>,
    ) -> Result<Json<ItemDetails>, Failure> {
        let nothing = input.title.is_none() && input.notes.is_none() && input.due_on.is_none();
        if nothing && input.fields.is_empty() {
            let message = "There is nothing to change: send a title, notes, fields or due_on.";
            return Err(Error::Invalid(message.to_owned()).into());
        }
        let (actor, version) = (&caller.actor, input.expected_version);
        let update = ItemUpdate {
            title: input.title,
            notes: input.notes,
            fields: input.fields,
            due_on: input.due_on,
        };
        let id = ItemId {
            drawer_id: input.drawer_id,
            item_id: input.item_id,
        };
        let (drawer, item) = self.drawer_item(actor, &id).await?;
        let updated = items::update(&self.db, actor, &item.id, version, update).await?;
        let files = files::list_for_item(&self.db, actor, &updated.id).await?;
        let details = ItemDetails::new(&self.public_url, &drawer.view_spec, updated, files);
        Ok(Json(details))
    }

    /// Delete an item for good, with its files: there is no trash. Only when the user asks for it.
    #[tool(
        title = "Delete an item",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn drawer_items_delete(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<ItemId>,
    ) -> Result<Json<Deleted>, Failure> {
        let (_, item) = self.drawer_item(&caller.actor, &input).await?;
        items::delete(&self.db, &caller.actor, &item.id).await?;
        files::sweep_briefly(&self.db, self.storage.as_ref()).await;
        Ok(Json(Deleted {
            id: item.id,
            deleted: true,
        }))
    }
}
