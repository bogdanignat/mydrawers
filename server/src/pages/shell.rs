//! What signed-in users see around the content of every page.

use sqlx::SqlitePool;

use super::notes::{
    actor,
    folder_tree::{self, FolderRow},
};
use crate::{
    AppState,
    config::Module,
    notes::{
        self, folders,
        model::{Actor, TagCount},
        service,
    },
    repo::users::{Role, User},
};

pub struct Shell {
    pub user_id: String,
    pub user_name: String,
    pub is_admin: bool,
    /// The search and the sidebar are only for the Notes module.
    pub has_notes: bool,
    pub folders: Vec<FolderRow>,
    pub tags: Vec<TagCount>,
    /// The address of the sidebar link that leads to this page, if there is one.
    pub current: String,
    pub search: String,
    /// Whether results replace the content of the page while the user types.
    pub live_search: bool,
}

impl Shell {
    /// For the pages that exist with or without the Notes module.
    pub async fn open(state: &AppState, user: &User, current: &str) -> notes::Result<Self> {
        match state.config.modules.contains(&Module::Notes) {
            true => Self::load(&state.db, &actor(user.clone()), current).await,
            false => Ok(Self::without_notes(user)),
        }
    }

    pub fn without_notes(user: &User) -> Self {
        Self {
            user_id: user.id.clone(),
            user_name: user.name.clone(),
            is_admin: user.role == Role::Admin,
            has_notes: false,
            folders: Vec::new(),
            tags: Vec::new(),
            current: String::new(),
            search: String::new(),
            live_search: true,
        }
    }

    pub async fn load(db: &SqlitePool, actor: &Actor, current: &str) -> notes::Result<Self> {
        Ok(Self {
            has_notes: true,
            folders: folder_tree::rows(&folders::list(db, actor).await?),
            tags: service::tags(db, actor).await?,
            current: current.to_owned(),
            ..Self::without_notes(&actor.user)
        })
    }
}
