//! All SQL about drawers, their folders, items, files, values, comments and links. In every query that reads
//! them for a user, `?1` is that user.

pub mod charts;
pub mod comments;
pub mod drawers;
pub mod file_texts;
pub mod files;
pub mod folders;
pub mod items;
pub mod links;
pub mod members;
pub mod reminders;
pub mod revisions;
pub mod search;
pub mod series;
pub mod trash;
pub mod upload_links;
pub mod values;

/// What a user can see: his own drawers, the shared ones and those shared with him, without those in the
/// trash. An item can also be in the trash by itself, so a query about items checks that too. The user is
/// `?1`, or the given column in a query about more users.
macro_rules! visible {
    () => {
        visible!("?1")
    };
    ($user:literal) => {
        concat!(
            "(drawers.trashed_at IS NULL
              AND (drawers.owner_id = ",
            $user,
            " OR drawers.visibility = 'shared'
                   OR EXISTS (SELECT 1 FROM drawer_members
                              WHERE drawer_members.drawer_id = drawers.id
                                AND drawer_members.user_id = ",
            $user,
            ")))"
        )
    };
}

/// Items with all the words in the JSON array `?2`, which must be from `fold_search`. Each can be in the item
/// itself or in the text of one of its files.
macro_rules! has_words {
    () => {
        "NOT EXISTS (
             SELECT 1 FROM json_each(?2) AS word
             WHERE instr(drawer_items.search_key, word.value) = 0
               AND NOT EXISTS (
                   SELECT 1 FROM drawer_file_texts
                   JOIN drawer_files ON drawer_files.id = drawer_file_texts.file_id
                   WHERE drawer_file_texts.item_id = drawer_items.id
                     AND drawer_files.item_id = drawer_items.id
                     AND drawer_files.stored_at IS NOT NULL
                     AND instr(drawer_file_texts.search_key, word.value) > 0))"
    };
}

use has_words;
use visible;
