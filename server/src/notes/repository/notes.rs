//! One note: reading it and every write to it.

use sqlx::{SqliteConnection, SqliteExecutor};
use uuid::Uuid;

use super::{info, visible};
use crate::{
    db::now,
    notes::model::{Actor, NewNote, Note, Visibility},
};

pub async fn find(
    db: impl SqliteExecutor<'_>,
    user_id: &str,
    id: &str,
) -> sqlx::Result<Option<Note>> {
    sqlx::query_as(concat!(
        "SELECT notes.content_md, notes.shared_from_version, ",
        info!(),
        " FROM notes WHERE notes.id = ?2 AND ",
        visible!()
    ))
    .bind(user_id)
    .bind(id)
    .fetch_optional(db)
    .await
}

/// Version 1 of a note owned by the actor, without its tags. Returns its id.
pub async fn insert(
    db: impl SqliteExecutor<'_>,
    actor: &Actor,
    note: &NewNote,
) -> sqlx::Result<String> {
    let id = Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO notes
             (id, owner_id, folder_id, title, content_md, visibility, shared_from_version, version,
              last_actor_type, last_actor_id, last_actor_label, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, iif(?6 = 'shared', 1, NULL), 1, ?7, ?2, ?8, ?9, ?9)",
    )
    .bind(&id)
    .bind(&actor.user.id)
    .bind(&note.folder_id)
    .bind(&note.title)
    .bind(&note.content_md)
    .bind(note.visibility)
    .bind(actor.kind)
    .bind(&actor.label)
    .bind(now())
    .execute(db)
    .await?;
    Ok(id)
}

/// Records a change made by the functions below, which have to run before it.
pub async fn bump_version(
    db: impl SqliteExecutor<'_>,
    id: &str,
    actor: &Actor,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE notes SET version = version + 1, updated_at = ?, last_actor_type = ?,
             last_actor_id = ?, last_actor_label = ?
         WHERE id = ?",
    )
    .bind(now())
    .bind(actor.kind)
    .bind(&actor.user.id)
    .bind(&actor.label)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn set_text(
    db: impl SqliteExecutor<'_>,
    id: &str,
    title: &str,
    content_md: &str,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE notes SET title = ?, content_md = ? WHERE id = ?")
        .bind(title)
        .bind(content_md)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn set_tags(db: &mut SqliteConnection, id: &str, tags: &[String]) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM note_tags WHERE note_id = ?")
        .bind(id)
        .execute(&mut *db)
        .await?;
    for tag in tags {
        sqlx::query("INSERT INTO note_tags (note_id, tag) VALUES (?, ?)")
            .bind(id)
            .bind(tag)
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}

pub async fn set_folder(
    db: impl SqliteExecutor<'_>,
    id: &str,
    folder_id: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE notes SET folder_id = ? WHERE id = ?")
        .bind(folder_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// A shared note is shared from the version that `bump_version` is about to give it.
pub async fn set_visibility(
    db: impl SqliteExecutor<'_>,
    id: &str,
    visibility: Visibility,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE notes SET visibility = ?1,
             shared_from_version = iif(?1 = 'shared', version + 1, NULL)
         WHERE id = ?2",
    )
    .bind(visibility)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// Moves the note to the trash, or out of it if nobody deleted it.
pub async fn set_deleted_by(
    db: impl SqliteExecutor<'_>,
    id: &str,
    user_id: Option<&str>,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE notes SET deleted_at = ?, deleted_by = ? WHERE id = ?")
        .bind(user_id.map(|_| now()))
        .bind(user_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Tags and revisions go with the note.
pub async fn delete(db: impl SqliteExecutor<'_>, id: &str) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM notes WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Returns how many notes were deleted.
pub async fn delete_trashed(db: impl SqliteExecutor<'_>, owner_id: &str) -> sqlx::Result<u64> {
    let deleted = sqlx::query("DELETE FROM notes WHERE owner_id = ? AND deleted_at IS NOT NULL")
        .bind(owner_id)
        .execute(db)
        .await?;
    Ok(deleted.rows_affected())
}
