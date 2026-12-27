//! What signed-in users see around the content of every page.

use super::{
    actor,
    notes::folder_tree::{self, FolderRow},
};
use crate::{
    AppState,
    config::Module,
    notes::{self, folders, model::TagCount, service},
    repo::users::{Role, User},
};

pub struct Shell {
    pub user_id: String,
    pub user_name: String,
    pub is_admin: bool,
    /// The search, the folders and the tags are only for the Notes module.
    pub has_notes: bool,
    pub has_tasks: bool,
    pub folders: Vec<FolderRow>,
    pub tags: Vec<TagCount>,
    /// The address of the sidebar link that leads to this page, if there is one.
    pub current: String,
    pub search: String,
    /// Whether results replace the content of the page while the user types.
    pub live_search: bool,
}

impl Shell {
    /// With the links of the modules that are on.
    pub async fn open(state: &AppState, user: &User, current: &str) -> notes::Result<Self> {
        let modules = &state.config.modules;
        let mut shell = Self {
            user_id: user.id.clone(),
            user_name: user.name.clone(),
            is_admin: user.role == Role::Admin,
            has_notes: modules.contains(&Module::Notes),
            has_tasks: modules.contains(&Module::Tasks),
            folders: Vec::new(),
            tags: Vec::new(),
            current: current.to_owned(),
            search: String::new(),
            live_search: true,
        };
        if shell.has_notes {
            let actor = actor(user.clone());
            shell.folders = folder_tree::rows(&folders::list(&state.db, &actor).await?);
            shell.tags = service::tags(&state.db, &actor).await?;
        }
        Ok(shell)
    }
}
