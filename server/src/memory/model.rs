pub use crate::actor::{Actor, RecordedActor, Visibility};

/// One version of a memory.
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
    /// False only in the history.
    pub is_current: bool,
    /// Who made this version.
    #[sqlx(flatten)]
    pub last_actor: RecordedActor,
    pub created_at: i64,
    /// When this version was made.
    pub updated_at: i64,
}

impl Memory {
    pub fn content(&self) -> Content {
        Content {
            visibility: self.visibility,
            topic: self.topic.clone(),
            text: self.text.clone(),
        }
    }
}

/// What a version can change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    pub visibility: Visibility,
    pub topic: String,
    pub text: String,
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
pub struct Saved {
    pub memory: Memory,
    /// The actor could already see the same fact, so it was left as it is.
    pub already_existed: bool,
}

#[derive(Debug)]
pub struct MemoryPage {
    pub memories: Vec<Memory>,
    pub has_more: bool,
}
