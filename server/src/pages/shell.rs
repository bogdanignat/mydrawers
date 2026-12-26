//! What signed-in users see around the content of every page.

use sqlx::SqlitePool;

use super::notes::folder_tree::{self, FolderRow};
use crate::{
    notes::{
        self, folders,
        model::{Actor, TagCount},
        service,
    },
    repo::users::User,
};

pub struct Shell {
    pub user_id: String,
    pub user_name: String,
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
    pub fn without_notes(user: &User) -> Self {
        Self {
            user_id: user.id.clone(),
            user_name: user.name.clone(),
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
