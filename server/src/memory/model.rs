pub use crate::actor::{Actor, RecordedActor, Visibility};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Memory {
    pub id: String,
    pub owner_id: String,
    pub owner_name: String,
    pub visibility: Visibility,
    /// Empty if it has none.
    pub topic: String,
    pub text: String,
    pub version: i64,
    #[sqlx(flatten)]
    pub last_actor: RecordedActor,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What is `None` stays as it is.
#[derive(Debug, Default)]
pub struct MemoryUpdate {
    /// An empty one removes the topic.
    pub topic: Option<String>,
    pub text: Option<String>,
    pub visibility: Option<Visibility>,
}

#[derive(Debug)]
pub struct MemoryPage {
    pub memories: Vec<Memory>,
    pub has_more: bool,
}
