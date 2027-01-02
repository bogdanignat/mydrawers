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
    summary::{ItemDetails, item_url},
};
use crate::{
    drawers::{
        Error, files, items,
        model::{Item, ItemUpdate},
    },
    mcp::{caller::Caller, server::Server, tools::Failure},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
struct NewItem {
    /// On one line.
    #[schemars(length(min = 1, max = 200))]
    title: String,
    /// Id from drawer_folders_list, of a folder in this drawer. Leave it out for the top level.
    folder_id: Option<String>,
    /// Markdown, shown formatted and with its line breaks; HTML is shown as text. Put a heading such as
    /// `## Title` before each part, and use a table for what is not a number with a date. Lists start with
    /// `-` or a number and links are `[text](https://...)`; quotes, `~~` and task lists stay plain text.
    #[schemars(length(max = 10000))]
    notes: Option<String>,
    /// Values by the keys of the drawer's fields. All are strings: a number as `"12.5"`, a date as
    /// `"YYYY-MM-DD"`, a choice exactly as in the view_spec.
    #[serde(default)]
    fields: BTreeMap<String, String>,
    /// As YYYY-MM-DD. The drawer's due_label says what it means.
    due_on: Option<String>,
    /// Only with due_on: how many days before it everyone who sees the drawer is reminded, in his
    /// inbox. Only if the user asked for it or agreed to it: ask him or propose it, do not add it on
    /// your own.
    #[schemars(range(min = 0, max = 365))]
    remind_days_before: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateItems {
    /// Id from drawers_list.
    drawer_id: String,
    #[schemars(length(min = 1, max = 50))]
    items: Vec<NewItem>,
}

/// An item that was just created or moved.
#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
pub(super) struct SavedItem {
    id: String,
    title: String,
    /// Missing at the top level of the drawer.
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_id: Option<String>,
    /// Needed by drawer_items_update.
    version: i64,
    /// The page of the item in the web app, where the user can add files.
    web_url: String,
}

impl SavedItem {
    pub(super) fn new(public_url: &str, item: Item) -> Self {
        Self {
            web_url: item_url(public_url, &item),
            id: item.id,
            title: item.content.title,
            folder_id: item.folder_id,
            version: item.version,
        }
    }
}

#[derive(Serialize, JsonSchema)]
struct CreatedItems {
    /// In the order in which they were sent.
    items: Vec<SavedItem>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub(super) enum Clearable {
    Reminder,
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

/// `update` with what has to be removed. Refused if it changes nothing.
pub(super) fn checked(mut update: ItemUpdate, clear: &[Clearable]) -> Result<ItemUpdate, Error> {
    if clear.contains(&Clearable::Reminder) {
        if update.remind_days_before.is_some() {
            let message = "Send either remind_days_before or clear with reminder, not both.";
            return Err(Error::Invalid(message.to_owned()));
        }
        update.remind_days_before = Some(None);
    }
    let nothing = update.title.is_none() && update.notes.is_none() && update.due_on.is_none();
    if nothing && update.fields.is_empty() && update.remind_days_before.is_none() {
        let message = "There is nothing to change: send a title, notes, fields, due_on, \
                       remind_days_before or clear.";
        return Err(Error::Invalid(message.to_owned()));
    }
    Ok(update)
}

#[tool_router(router = drawer_item_change_tools, vis = "pub(super)")]
impl Server {
    /// Add items to a drawer, all in one call: either all are saved or none. Read the drawer first,
    /// for the keys of its fields. An item is a thing with its own page, such as a car or a book, or a whole
    /// document. A document with many rows, entries or sections is still one item: put the short facts for
    /// comparing it with other items in its fields, its numbers with a date on it with drawer_values_save
    /// and the rest in its notes. Only a list of separate things, such as an inventory, has an item for each.
    /// If both ways could fit, or one document would become more than 10 items, do not save yet: tell the
    /// user the options, one sentence for each, and which one you recommend, and let him choose.
    /// Keep the items in folders: call drawer_folders_list before you add them and put each in one that
    /// fits. If none fits, do not save yet: ask the user if he wants a new folder in this drawer. Use the top
    /// level only if he prefers it.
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
        let new = input.items.into_iter().map(|item| {
            let content = ItemUpdate {
                title: Some(item.title),
                notes: item.notes,
                fields: item.fields,
                due_on: item.due_on,
                remind_days_before: item.remind_days_before.map(Some),
            };
            (content, item.folder_id)
        });
        let (actor, new) = (&caller.actor, new.collect());
        let created = items::create_with_folders(&self.db, actor, &input.drawer_id, new).await?;
        let items = created.into_iter();
        let items = items.map(|item| SavedItem::new(&self.public_url, item));
        Ok(Json(CreatedItems {
            items: items.collect(),
        }))
    }

    /// Change an item; what you leave out stays as it is. The old versions can be seen with
    /// drawer_items_history and brought back with drawer_items_revert. For many items, use
    /// drawer_items_batch_update. To put it in another folder, use drawer_items_move.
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
        let (actor, version) = (&caller.actor, input.expected_version);
        let update = ItemUpdate {
            title: input.title,
            notes: input.notes,
            fields: input.fields,
            due_on: input.due_on,
            remind_days_before: input.remind_days_before.map(Some),
        };
        let update = checked(update, &input.clear)?;
        let id = ItemId {
            drawer_id: input.drawer_id,
            item_id: input.item_id,
        };
        let (drawer, item) = self.drawer_item(actor, &id).await?;
        let updated = items::update(&self.db, actor, &item.id, version, update).await?;
        let files = files::list_for_item(&self.db, actor, &updated.id).await?;
        let details = ItemDetails::new(&self.public_url, actor, &drawer.view_spec, updated, files);
        Ok(Json(details))
    }
}
