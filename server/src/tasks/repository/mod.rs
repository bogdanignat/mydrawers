//! All SQL about lists and tasks. In every query that reads them for a user, `?1` is that user.

pub mod agenda;
pub mod changes;
pub mod inbox;
pub mod lists;
pub mod occurrences;
pub mod reminders;
pub mod tasks;

/// What a user can see: his own lists and the shared ones, with all their tasks.
macro_rules! visible {
    () => {
        "(task_lists.owner_id = ?1 OR task_lists.visibility = 'shared')"
    };
}

use visible;
