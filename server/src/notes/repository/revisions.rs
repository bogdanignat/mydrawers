use sqlx::SqliteExecutor;
use uuid::Uuid;

use crate::{
    db::now,
    notes::model::{Actor, Note, RevisionInfo, RevisionText},
};

/// Saves the text that `actor` is about to replace.
pub async fn insert(db: impl SqliteExecutor<'_>, note: &Note, actor: &Actor) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO note_revisions
             (id, note_id, version, title, content_md, actor_type, actor_id, actor_label, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(&note.info.id)
    .bind(note.info.version)
    .bind(&note.info.title)
    .bind(&note.content_md)
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

/// Newest first, from version `from` on.
pub async fn list(
    db: impl SqliteExecutor<'_>,
    note_id: &str,
    from: i64,
) -> sqlx::Result<Vec<RevisionInfo>> {
    sqlx::query_as(
        "SELECT version, title, actor_type, actor_id, actor_label, created_at
         FROM note_revisions WHERE note_id = ? AND version >= ? ORDER BY version DESC",
    )
    .bind(note_id)
    .bind(from)
    .fetch_all(db)
    .await
}

pub async fn latest(
    db: impl SqliteExecutor<'_>,
    note_id: &str,
) -> sqlx::Result<Option<RevisionInfo>> {
    sqlx::query_as(
        "SELECT version, title, actor_type, actor_id, actor_label, created_at
         FROM note_revisions WHERE note_id = ? ORDER BY version DESC LIMIT 1",
    )
    .bind(note_id)
    .fetch_optional(db)
    .await
}

pub async fn text(
    db: impl SqliteExecutor<'_>,
    note_id: &str,
    version: i64,
) -> sqlx::Result<Option<RevisionText>> {
    sqlx::query_as("SELECT title, content_md FROM note_revisions WHERE note_id = ? AND version = ?")
        .bind(note_id)
        .bind(version)
        .fetch_optional(db)
        .await
}

/// Keeps the newest `keep`, those created since `recent` up to `max`, and nothing else.
pub async fn prune(
    db: impl SqliteExecutor<'_>,
    note_id: &str,
    keep: i64,
    recent: i64,
    max: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM note_revisions WHERE id IN (
             SELECT id FROM (
                 SELECT id, created_at, ROW_NUMBER() OVER (ORDER BY version DESC) AS position
                 FROM note_revisions WHERE note_id = ?1
             )
             WHERE position > ?4 OR (position > ?2 AND created_at < ?3)
         )",
    )
    .bind(note_id)
    .bind(keep)
    .bind(recent)
    .bind(max)
    .execute(db)
    .await?;
    Ok(())
}
