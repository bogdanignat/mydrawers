//! What signed-in users see around the content of every page.

use super::notes::links::NOTES;
use crate::{
    AppState,
    config::Module,
    notes,
    repo::users::{Role, User},
};

pub struct Shell {
    pub user_id: String,
    pub user_name: String,
    pub is_admin: bool,
    pub has_notes: bool,
    pub has_tasks: bool,
    pub has_drawers: bool,
    /// The address of this page or of the one it belongs to, empty if there is none.
    pub current: String,
    /// The address and the name of the drawer made by the family that this page is in.
    pub custom_drawer: Option<(String, String)>,
    pub search: String,
    /// Whether results replace the content of the page while the user types.
    pub live_search: bool,
}

impl Shell {
    pub async fn open(state: &AppState, user: &User, current: &str) -> notes::Result<Self> {
        let modules = &state.config.modules;
        Ok(Self {
            user_id: user.id.clone(),
            user_name: user.name.clone(),
            is_admin: user.role == Role::Admin,
            has_notes: modules.contains(&Module::Notes),
            has_tasks: modules.contains(&Module::Tasks),
            has_drawers: modules.contains(&Module::Drawers),
            current: current.to_owned(),
            custom_drawer: None,
            search: String::new(),
            live_search: true,
        })
    }

    /// Tasks are not searched.
    pub fn has_search(&self) -> bool {
        self.has_notes || self.has_drawers
    }

    /// The longest query that every module in the search accepts.
    pub fn search_limit(&self) -> usize {
        if self.has_drawers { 200 } else { 500 }
    }

    /// The address and the name of the drawer that this page is in.
    pub fn drawer(&self) -> Option<(&str, &str)> {
        if let Some((href, name)) = &self.custom_drawer {
            return Some((href, name));
        }
        match self.current.split('?').next()? {
            NOTES | "/folders" | "/trash" => Some((NOTES, "Notes")),
            "/todos" => Some(("/todos", "To-dos")),
            "/lists" => Some(("/lists", "Lists")),
            _ => None,
        }
    }
}
