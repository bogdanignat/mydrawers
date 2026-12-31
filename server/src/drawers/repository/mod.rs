//! All SQL about drawers, their items, files, values and comments. In every query that reads them for a
//! user, `?1` is that user.

pub mod charts;
pub mod comments;
pub mod drawers;
pub mod files;
pub mod items;
pub mod members;
pub mod search;
pub mod series;
pub mod trash;
pub mod upload_links;
pub mod values;

/// What a user can see: his own drawers, the shared ones and those shared with him, without those in the
/// trash. An item can also be in the trash by itself, so a query about items checks that too.
macro_rules! visible {
    () => {
        "(drawers.trashed_at IS NULL
          AND (drawers.owner_id = ?1 OR drawers.visibility = 'shared'
               OR EXISTS (SELECT 1 FROM drawer_members
                          WHERE drawer_members.drawer_id = drawers.id
                            AND drawer_members.user_id = ?1)))"
    };
}

use visible;
