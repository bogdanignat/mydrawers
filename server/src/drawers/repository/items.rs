use serde_json::json;
use sqlx::SqliteExecutor;
use uuid::Uuid;

use super::{has_words, visible};
use crate::{
    actor::fold_search,
    db::now,
    drawers::model::{Actor, Content, Item},
};

/// The columns of `Item`.
macro_rules! columns {
    () => {
        "drawer_items.id, drawer_items.drawer_id, drawer_items.folder_id, drawer_items.title,
                drawer_items.notes, drawer_items.fields, drawer_items.due_on,
                drawer_items.remind_days_before, drawer_items.remind_since, drawer_items.version,
                drawer_items.last_actor_type AS actor_type, drawer_items.last_actor_id AS actor_id,
                drawer_items.last_actor_label AS actor_label, drawer_items.created_at,
                drawer_items.updated_at"
    };
}

macro_rules! select {
    () => {
        concat!("SELECT ", columns!(), " FROM drawer_items")
    };
}

/// Items with a stored file whose text was not saved.
macro_rules! lacks_file_text {
    () => {
        "EXISTS (
             SELECT 1 FROM drawer_files
             WHERE drawer_files.item_id = drawer_items.id AND drawer_files.stored_at IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM drawer_file_texts
                               WHERE drawer_file_texts.file_id = drawer_files.id))"
    };
}

pub(super) use {columns, lacks_file_text};

pub async fn find(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<Option<Item>> {
    sqlx::query_as(concat!(
        select!(),
        " JOIN drawers ON drawers.id = drawer_items.drawer_id WHERE drawer_items.id = ?2
           AND drawer_items.trashed_at IS NULL AND ",
        visible!()
    ))
    .bind(user_id)
    .bind(id)
    .fetch_optional(db)
    .await
}

/// Where `matching` looks.
pub enum InFolders {
    All,
    /// Only items without a folder.
    Root,
    /// Only items directly in one of these.
    In(Vec<String>),
}

/// What `matching` finds.
pub struct Wanted<'a> {
    /// All of them, from `fold_search`.
    pub words: &'a [String],
    /// Only items that lack the text of a file.
    pub missing_file_text: bool,
    pub folders: InFolders,
    /// The items with the newest date in this field, or in `due_on`, come first.
    pub newest_by: Option<&'a str>,
    pub limit: u32,
    pub offset: i64,
}

/// Those in a drawer that the user can see, which the caller has checked, without those in the trash. After
/// `newest_by`, the last changed come first. A field can have values from before it became a date.
pub async fn matching(
    db: impl SqliteExecutor<'_>,
    drawer_id: &str,
    wanted: Wanted<'_>,
) -> sqlx::Result<Vec<Item>> {
    let (only_root, folder_ids) = match wanted.folders {
        InFolders::All => (false, None),
        InFolders::Root => (true, None),
        InFolders::In(ids) => (false, Some(json!(ids).to_string())),
    };
    sqlx::query_as(concat!(
        select!(),
        " WHERE drawer_id = ?1 AND trashed_at IS NULL AND ",
        has_words!(),
        " AND (NOT ?3 OR ",
        lacks_file_text!(),
        ") AND (NOT ?7 OR folder_id IS NULL)
           AND (?8 IS NULL OR folder_id IN (SELECT value FROM json_each(?8)))
          ORDER BY CASE ?4 WHEN 'due_on' THEN due_on
                   ELSE (SELECT value FROM json_each(drawer_items.fields)
                         WHERE key = ?4 AND date(value) = value) END DESC NULLS LAST,
                   updated_at DESC, drawer_items.id DESC
          LIMIT ?5 OFFSET ?6"
    ))
    .bind(drawer_id)
    .bind(json!(wanted.words).to_string())
    .bind(wanted.missing_file_text)
    .bind(wanted.newest_by)
    .bind(wanted.limit)
    .bind(wanted.offset)
    .bind(only_root)
    .bind(folder_ids)
    .fetch_all(db)
    .await
}

/// Version 1 of an item. Returns its id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    drawer_id: &str,
    folder_id: Option<&str>,
    content: &Content,
    remind_since: Option<i64>,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO drawer_items
             (id, drawer_id, title, notes, fields, due_on, search_key, version, last_actor_type,
              last_actor_id, last_actor_label, created_at, updated_at, remind_days_before,
              remind_since, folder_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9, ?10, ?11, ?11, ?12, ?13, ?14)",
    )
    .bind(&id)
    .bind(drawer_id)
    .bind(&content.title)
    .bind(&content.notes)
    .bind(json!(content.fields).to_string())
    .bind(&content.due_on)
    .bind(search_key(content))
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(now())
    .bind(content.remind_days_before)
    .bind(remind_since)
    .bind(folder_id)
    .execute(db)
    .await?;
    Ok(id)
}

/// Writes the content of an item as its next version.
pub async fn update(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    id: &str,
    content: &Content,
    remind_since: Option<i64>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE drawer_items SET title = ?, notes = ?, fields = ?, due_on = ?,
             remind_days_before = ?, remind_since = ?, search_key = ?, version = version + 1,
             updated_at = ?, last_actor_type = ?, last_actor_id = ?, last_actor_label = ?
         WHERE id = ?",
    )
    .bind(&content.title)
    .bind(&content.notes)
    .bind(json!(content.fields).to_string())
    .bind(&content.due_on)
    .bind(content.remind_days_before)
    .bind(remind_since)
    .bind(search_key(content))
    .bind(now())
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// Moves an item to a folder of its drawer, or to the top level, as its next version.
pub async fn set_folder(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    id: &str,
    folder_id: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE drawer_items SET folder_id = ?, version = version + 1, updated_at = ?,
             last_actor_type = ?, last_actor_id = ?, last_actor_label = ?
         WHERE id = ?",
    )
    .bind(folder_id)
    .bind(now())
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// The next version of an item whose values were changed. Returns it.
pub async fn raise_version(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    id: &str,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "UPDATE drawer_items SET version = version + 1, updated_at = ?, last_actor_type = ?,
             last_actor_id = ?, last_actor_label = ?
         WHERE id = ? RETURNING version",
    )
    .bind(now())
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(id)
    .fetch_one(db)
    .await
}

pub async fn delete(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM drawer_items WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Deletes an item that this user has just added, only if nobody has changed it, added files to it,
/// commented on it or linked it, and neither it nor its drawer is in the trash. His own file that was not
/// stored does not count.
pub async fn delete_untouched(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<()> {
    // Whatever else an item will have must be added to this condition, unless it raises the version, as
    // saving values does.
    sqlx::query(
        "DELETE FROM drawer_items
         WHERE id = ?1 AND version = 1 AND trashed_at IS NULL
           AND EXISTS (SELECT 1 FROM drawers
                       WHERE drawers.id = drawer_items.drawer_id AND drawers.trashed_at IS NULL)
           AND NOT EXISTS (SELECT 1 FROM drawer_files
                           WHERE item_id = ?1 AND (stored_at IS NOT NULL OR uploaded_by IS NOT ?2))
           AND NOT EXISTS (SELECT 1 FROM drawer_comments WHERE item_id = ?1)
           AND NOT EXISTS (SELECT 1 FROM drawer_item_links WHERE item_a = ?1 OR item_b = ?1)",
    )
    .bind(id)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Also those in the trash.
pub async fn count(db: impl SqliteExecutor<'_>, drawer_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT COUNT(*) FROM drawer_items WHERE drawer_id = ?")
        .bind(drawer_id)
        .fetch_one(db)
        .await
}

/// Of each drawer that the user can see and that has items outside the trash.
pub async fn counts(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
) -> sqlx::Result<Vec<(String, i64)>> {
    sqlx::query_as(concat!(
        "SELECT drawer_id, COUNT(*) FROM drawer_items
         JOIN drawers ON drawers.id = drawer_items.drawer_id
         WHERE drawer_items.trashed_at IS NULL AND ",
        visible!(),
        " GROUP BY drawer_id"
    ))
    .bind(user_id)
    .fetch_all(db)
    .await
}

fn search_key(content: &Content) -> String {
    let mut text = format!("{} {}", content.title, content.notes);
    for value in content.fields.0.values() {
        text.push(' ');
        text.push_str(value);
    }
    fold_search(&text)
}
