//! The kinds of inbox items, and the modules that they come from.

use crate::config::Module;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Kind {
    Reminder,
    ListShared,
    TaskAssigned,
    DrawerDue,
}

impl Kind {
    pub const ALL: [Self; 4] = [
        Self::Reminder,
        Self::ListShared,
        Self::TaskAssigned,
        Self::DrawerDue,
    ];

    /// The one whose scopes give access to it.
    pub fn module(self) -> Module {
        match self {
            Self::Reminder | Self::ListShared | Self::TaskAssigned => Module::Tasks,
            Self::DrawerDue => Module::Drawers,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reminder => "reminder",
            Self::ListShared => "list_shared",
            Self::TaskAssigned => "task_assigned",
            Self::DrawerDue => "drawer_due",
        }
    }
}

/// Whether any of these modules puts something in the inbox.
pub fn is_used_by(modules: &[Module]) -> bool {
    Kind::ALL
        .iter()
        .any(|kind| modules.contains(&kind.module()))
}
