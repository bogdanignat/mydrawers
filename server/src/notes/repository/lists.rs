//! Queries over all the notes a user can see.

use sqlx::SqliteExecutor;

use super::{info, visible};
use crate::notes::{
    cursor::Cursor,
    model::{Note, NoteFilter, NoteInfo, TagCount},
    search::{MARK_END, MARK_START},
};

/// Newest first, after `cursor`.
pub async fn active(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    filter: &NoteFilter,
    cursor: Option<&Cursor>,
    limit: u32,
) -> sqlx::Result<Vec<NoteInfo>> {
    sqlx::query_as(concat!(
        "SELECT ",
        info!(),
        " FROM notes WHERE notes.deleted_at IS NULL AND ",
        visible!(),
        " AND (?2 IS NULL OR (notes.owner_id = ?1 AND notes.folder_id = ?2))
          AND (?3 IS NULL
               OR EXISTS (SELECT 1 FROM note_tags WHERE note_id = notes.id AND tag = ?3))
          AND CASE ?4 WHEN 'mine' THEN notes.owner_id = ?1
                      WHEN 'shared' THEN notes.visibility = 'shared'
                      ELSE 1 END
          AND (?5 IS NULL OR (notes.updated_at, notes.id) < (?5, ?6))
          ORDER BY notes.updated_at DESC, notes.id DESC LIMIT ?7"
    ))
    .bind(user_id)
    .bind(&filter.folder_id)
    .bind(&filter.tag)
    .bind(filter.listed)
    .bind(cursor.map(|cursor| cursor.updated_at))
    .bind(cursor.map(|cursor| &cursor.id))
    .bind(limit)
    .fetch_all(db)
    .await
}

/// The last deleted first. Admins also see the shared notes of others.
pub async fn trashed(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    is_admin: bool,
) -> sqlx::Result<Vec<NoteInfo>> {
    sqlx::query_as(concat!(
        "SELECT ",
        info!(),
        " FROM notes WHERE notes.deleted_at IS NOT NULL AND (notes.owner_id = ?1 OR ?2) AND ",
        visible!(),
        " ORDER BY notes.deleted_at DESC, notes.id DESC"
    ))
    .bind(user_id)
    .bind(is_admin)
    .fetch_all(db)
    .await
}

pub async fn tags(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<Vec<TagCount>> {
    sqlx::query_as(concat!(
        "SELECT note_tags.tag, COUNT(*) AS notes
         FROM note_tags JOIN notes ON notes.id = note_tags.note_id
         WHERE notes.deleted_at IS NULL AND ",
        visible!(),
        " GROUP BY note_tags.tag ORDER BY note_tags.tag"
    ))
    .bind(user_id)
    .fetch_all(db)
    .await
}

#[derive(sqlx::FromRow)]
pub struct Match {
    #[sqlx(flatten)]
    pub info: NoteInfo,
    /// With the matched words between `MARK_START` and `MARK_END`.
    pub snippet: String,
}

/// The best match first; a word in the title counts more. `query` is an FTS5 expression.
pub async fn matching(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    query: &str,
    limit: u32,
) -> sqlx::Result<Vec<Match>> {
    sqlx::query_as(concat!(
        "SELECT snippet(notes_fts, 1, ?3, ?4, '…', 32) AS snippet, ",
        info!(),
        " FROM notes_fts JOIN notes ON notes.seq = notes_fts.rowid
          WHERE notes_fts MATCH ?2 AND notes.deleted_at IS NULL AND ",
        visible!(),
        " ORDER BY bm25(notes_fts, 10.0, 1.0), notes.updated_at DESC, notes.id DESC LIMIT ?5"
    ))
    .bind(user_id)
    .bind(query)
    .bind(MARK_START.to_string())
    .bind(MARK_END.to_string())
    .bind(limit)
    .fetch_all(db)
    .await
}

/// The total size of the contents that `with_content` would load.
pub async fn content_bytes(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<i64> {
    sqlx::query_scalar(concat!(
        "SELECT coalesce(SUM(octet_length(notes.content_md)), 0)
         FROM notes WHERE notes.deleted_at IS NULL AND ",
        visible!()
    ))
    .bind(user_id)
    .fetch_one(db)
    .await
}

/// The oldest first.
pub async fn with_content(db: impl SqliteExecutor<'_>, user_id: &str) -> sqlx::Result<Vec<Note>> {
    sqlx::query_as(concat!(
        "SELECT notes.content_md, notes.shared_from_version, ",
        info!(),
        " FROM notes WHERE notes.deleted_at IS NULL AND ",
        visible!(),
        " ORDER BY notes.id"
    ))
    .bind(user_id)
    .fetch_all(db)
    .await
}
