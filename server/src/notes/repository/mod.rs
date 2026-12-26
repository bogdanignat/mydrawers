//! All SQL about folders and notes. In every query that reads notes, `?1` is the user who reads.

pub mod folders;
pub mod lists;
pub mod notes;
pub mod revisions;

/// What a user can see: his own notes and the shared ones.
macro_rules! visible {
    () => {
        "(notes.owner_id = ?1 OR notes.visibility = 'shared')"
    };
}

/// The columns of `NoteInfo`.
macro_rules! info {
    () => {
        "notes.id, notes.owner_id,
         (SELECT users.name FROM users WHERE users.id = notes.owner_id) AS owner_name,
         CASE WHEN notes.owner_id = ?1 THEN notes.folder_id END AS folder_id,
         notes.title, notes.visibility, notes.version, notes.last_actor_type AS actor_type,
         notes.last_actor_id AS actor_id, notes.last_actor_label AS actor_label,
         notes.deleted_at, notes.deleted_by, notes.created_at, notes.updated_at,
         (SELECT coalesce(group_concat(tag, ',' ORDER BY tag), '')
          FROM note_tags WHERE note_id = notes.id) AS tags"
    };
}

use {info, visible};
