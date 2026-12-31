//! Changing many items in one call, and undoing it.

use std::collections::BTreeMap;

use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::{
    items_change::{Clearable, checked},
    summary::item_url,
};
use crate::{
    drawers::{
        Error,
        batch::{self, BatchItemUpdate, RevertItem, UpdatedBatchItem},
        model::ItemUpdate,
    },
    mcp::{caller::Caller, server::Server, tools::Failure},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
struct ItemChange {
    /// Id from drawer_items_list. Each item only once in a call.
    item_id: String,
    /// The version you have read. The whole call is refused if the item was changed since then.
    expected_version: i64,
    #[schemars(length(min = 1, max = 200))]
    title: Option<String>,
    /// The whole new text, as Markdown. Empty to remove it.
    #[schemars(length(max = 10000))]
    notes: Option<String>,
    /// Only the fields that change, as in drawer_items_create. An empty value removes the old one.
    #[serde(default)]
    fields: BTreeMap<String, String>,
    /// As YYYY-MM-DD. Empty to remove it, together with the reminder.
    due_on: Option<String>,
    /// Replaces the reminder, as in drawer_items_create.
    #[schemars(range(min = 0, max = 365))]
    remind_days_before: Option<i64>,
    /// What to remove: `reminder`. Not together with remind_days_before.
    #[serde(default)]
    clear: Vec<Clearable>,
}

impl ItemChange {
    fn into_update(self) -> Result<BatchItemUpdate, Error> {
        let update = ItemUpdate {
            title: self.title,
            notes: self.notes,
            fields: self.fields,
            due_on: self.due_on,
            remind_days_before: self.remind_days_before.map(Some),
        };
        Ok(BatchItemUpdate {
            item_id: self.item_id,
            expected_version: self.expected_version,
            update: checked(update, &self.clear)?,
        })
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateItems {
    drawer_id: String,
    #[schemars(length(min = 1, max = 50))]
    items: Vec<ItemChange>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
struct ItemToRevert {
    /// Each item only once in a call.
    item_id: String,
    /// The old version to bring back: one from drawer_items_history, or previous_version from the call
    /// that you undo.
    version: i64,
    /// The current version of the item. The whole call is refused if the item was changed since then.
    expected_version: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RevertItems {
    drawer_id: String,
    #[schemars(length(min = 1, max = 50))]
    items: Vec<ItemToRevert>,
}

#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
struct ChangedItem {
    id: String,
    title: String,
    /// The current version, after this call.
    version: i64,
    /// The one before this call.
    previous_version: i64,
    /// False if the item already had all this. Then its version is the same and there is nothing to undo.
    changed: bool,
    web_url: String,
}

#[derive(Serialize, JsonSchema)]
struct ChangedItems {
    /// In the order in which they were sent.
    items: Vec<ChangedItem>,
}

impl ChangedItems {
    fn new(public_url: &str, items: Vec<UpdatedBatchItem>) -> Self {
        let items = items.into_iter().map(|updated| ChangedItem {
            web_url: item_url(public_url, &updated.item),
            id: updated.item.id,
            title: updated.item.content.title,
            version: updated.item.version,
            previous_version: updated.previous_version,
            changed: updated.changed,
        });
        Self {
            items: items.collect(),
        }
    }
}

#[tool_router(router = drawer_item_batch_tools, vis = "pub(super)")]
impl Server {
    /// Change up to 50 items of a drawer in one call: either all are changed or none. What you leave out
    /// stays as it is. To undo it, call drawer_items_revert with the items that have `changed`: their
    /// previous_version as version, and their version as expected_version.
    #[tool(
        title = "Update many items",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn drawer_items_batch_update(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<UpdateItems>,
    ) -> Result<Json<ChangedItems>, Failure> {
        let updates = input.items.into_iter().enumerate().map(|(index, item)| {
            item.into_update().map_err(|error| Error::At {
                list: "items",
                index,
                error: Box::new(error),
            })
        });
        let updates = updates.collect::<Result<_, _>>()?;
        let (actor, drawer_id) = (&caller.actor, &input.drawer_id);
        let updated = batch::update_items(&self.db, actor, drawer_id, updates).await?;
        Ok(Json(ChangedItems::new(&self.public_url, updated)))
    }

    /// Bring back an old version of up to 50 items of a drawer, all or none: the title, notes, fields,
    /// date and reminder, exactly as they were, even if the drawer has other fields now. Files, comments,
    /// links and values over time stay as they are. What the items have now is kept as an old version, so
    /// this can be undone in the same way.
    #[tool(
        title = "Bring back old versions of items",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn drawer_items_revert(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<RevertItems>,
    ) -> Result<Json<ChangedItems>, Failure> {
        let requests = input.items.into_iter().map(|item| RevertItem {
            item_id: item.item_id,
            version: item.version,
            expected_version: item.expected_version,
        });
        let (actor, requests) = (&caller.actor, requests.collect());
        let reverted = batch::revert_items(&self.db, actor, &input.drawer_id, requests).await?;
        Ok(Json(ChangedItems::new(&self.public_url, reverted)))
    }
}
