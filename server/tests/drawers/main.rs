//! Drawers and their items, through their services.

#[path = "../common/mod.rs"]
mod common;

mod access;
mod batch;
mod changes;
mod comments;
mod comments_tools;
mod file_texts;
mod files;
mod files_add;
mod folders_tools;
mod links;
mod members;
mod query;
mod reminders;
mod revisions;
mod search;
mod tools;
mod trash;
mod uploads;
mod values;
mod values_tools;
mod view_spec;

use common::{
    drawers::{add, fields, new_drawer, titled},
    family::Family,
};
use mydrawers::drawers::{
    Error, Result,
    model::{Actor, Drawer, ViewSpec, Visibility},
};
use serde_json::{Value, from_value, json};

fn outcome<T>(result: Result<T>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(error) => refusal(error),
    }
}

fn refusal(error: Error) -> &'static str {
    match error {
        Error::NotFound(_) => "not found",
        Error::Forbidden => "forbidden",
        Error::Conflict { .. } => "conflict",
        Error::Invalid(_) => "invalid",
        Error::At { error, .. } => refusal(*error),
        Error::Internal(error) => panic!("{error:?}"),
    }
}

/// Every column of every drawer, folder, item, revision, chosen member, series, value, comment, link and text
/// of a file.
async fn state(family: &Family) -> String {
    let sql = "SELECT coalesce(group_concat(line, char(10) ORDER BY line), '') FROM (
            SELECT concat_ws('|', id, owner_id, name, visibility, view_spec, history_from, version,
                last_actor_type, last_actor_id, last_actor_label, created_at, updated_at,
                trashed_at) AS line
            FROM drawers
            UNION ALL
            SELECT concat_ws('|', id, drawer_id, parent_id, name, name_key, created_at, updated_at)
            FROM drawer_folders
            UNION ALL
            SELECT concat_ws('|', id, drawer_id, folder_id, title, notes, fields, due_on, remind_days_before,
                remind_since, search_key, version,
                last_actor_type, last_actor_id, last_actor_label, created_at, updated_at, trashed_at)
            FROM drawer_items
            UNION ALL
            SELECT concat_ws('|', id, item_id, version, title, notes, fields, due_on,
                remind_days_before, actor_type, actor_id, actor_label, created_at)
            FROM drawer_item_revisions
            UNION ALL
            SELECT concat_ws('|', drawer_id, user_id) FROM drawer_members
            UNION ALL
            SELECT concat_ws('|', id, drawer_id, key, label, unit) FROM drawer_series
            UNION ALL
            SELECT concat_ws('|', id, drawer_id, series_id, item_id, measured_at, value, low, high, note)
            FROM drawer_values
            UNION ALL
            SELECT concat_ws('|', id, item_id, actor_type, actor_id, actor_label, text, created_at)
            FROM drawer_comments
            UNION ALL
            SELECT concat_ws('|', item_a, item_b, actor_type, actor_id, actor_label, created_at)
            FROM drawer_item_links
            UNION ALL
            SELECT concat_ws('|', file_id, item_id, content_md, search_key, char_count, size_bytes,
                actor_type, actor_id, actor_label, updated_at)
            FROM drawer_file_texts)";
    let query = sqlx::query_scalar(sql);
    query.fetch_one(family.db()).await.unwrap()
}

fn spec(json: Value) -> ViewSpec {
    from_value(json).unwrap()
}

/// With one field of each kind.
fn books() -> Value {
    json!({
        "layout": "shelf",
        "fields": [
            { "key": "author", "label": "Author", "kind": "text" },
            { "key": "pages", "label": "Pages", "kind": "number" },
            { "key": "bought", "label": "Bought", "kind": "date" },
            { "key": "status", "label": "Status", "kind": "choice", "choices": ["To read", "Read"] },
        ],
        "subtitle": "author",
        "badge": "status",
        "columns": ["author", "pages"],
        "due_label": "Return by",
    })
}

async fn drawer(family: &Family, owner: &Actor, visibility: Visibility) -> Drawer {
    new_drawer(family, owner, visibility, spec(books())).await
}
