//! All SQL about drawers, their items and files. In every query that reads them for a user, `?1` is that
//! user.

pub mod drawers;
pub mod files;
pub mod items;

/// What a user can see: his own drawers and the shared ones, with all their items.
macro_rules! visible {
    () => {
        "(drawers.owner_id = ?1 OR drawers.visibility = 'shared')"
    };
}

use visible;
