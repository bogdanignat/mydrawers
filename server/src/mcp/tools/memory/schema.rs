//! What the tools for memories receive and return.

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::{
    actor::name_without_email,
    mcp::tools::summary::{Visibility, iso_date},
    memory::model::{Actor, Content, Memory, Saved},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListMemories {
    /// Words that must all appear in the topic or text, at most 20. Accents matter, case does not.
    #[schemars(length(max = 200))]
    pub query: Option<String>,
    /// `private`: only the user's own private memories. `shared`: only those all members see.
    pub visibility: Option<Visibility>,
    /// Id of a memory that the user owns. Returns its versions instead, the newest first. Not together
    /// with query or visibility.
    pub history_of: Option<String>,
    /// Defaults to 50. With history_of, leave it out to get all the versions.
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct NewMemory {
    /// One fact, on one line.
    #[schemars(length(min = 1, max = 300))]
    text: String,
    /// A short label, such as `Food` or `School`. Always `Members` for a shared fact about who a member is
    /// (role, occupation, birthday), with a text that starts with his name: memory_start returns these apart.
    #[schemars(length(max = 40))]
    topic: Option<String>,
    /// `shared`: all members can see and change it, so only for harmless facts that are useful to the
    /// group, such as who each member is, his role, occupation and birthday, and common routines and plans.
    /// `private`, the default: only the user sees it, also when it is about someone else. For health and
    /// allergies, money, relationships, conflicts, personal preferences, when you are not sure, and
    /// whenever the user wants to keep it private, whatever it is about.
    #[serde(default)]
    visibility: Visibility,
}

impl From<NewMemory> for Content {
    fn from(new: NewMemory) -> Self {
        Self {
            visibility: new.visibility.into(),
            topic: new.topic.unwrap_or_default(),
            text: new.text,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveMemories {
    #[schemars(length(min = 1, max = 20))]
    pub memories: Vec<NewMemory>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateMemory {
    pub id: String,
    /// The version you have read. The update is refused if the memory was changed since then.
    pub expected_version: i64,
    /// The whole new text, on one line.
    #[schemars(length(min = 1, max = 300))]
    pub text: Option<String>,
    /// As in memory_save. Empty to remove it.
    #[schemars(length(max = 40))]
    pub topic: Option<String>,
    /// Only an admin can make a shared memory `private`, in a call without text and topic. A private
    /// one can never become `shared`: save it again with memory_save.
    pub visibility: Option<Visibility>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteMemory {
    pub id: String,
    /// The version you have read. Nothing is deleted if the memory was changed since then.
    pub expected_version: i64,
}

#[derive(Serialize, JsonSchema)]
pub struct MemoryItem {
    id: String,
    text: String,
    /// Empty if it has none.
    topic: String,
    visibility: Visibility,
    /// False if the memory belongs to another member, who shared it.
    owned_by_you: bool,
    owner_name: String,
    /// Name of the user or of the AI client that made this version.
    changed_by: String,
    /// False if someone else made this version, even if you own it. True does not mean all of it is yours.
    changed_by_you: bool,
    /// Grows with every change. Needed by memory_update and memory_delete.
    version: i64,
    /// False for an old version, which history_of returns: it was replaced and may no longer be true.
    is_current: bool,
    /// When this version was made, as an ISO 8601 date in UTC.
    updated_at: String,
}

impl MemoryItem {
    pub fn new(actor: &Actor, memory: Memory) -> Self {
        Self {
            owned_by_you: memory.owner_id == actor.user.id,
            changed_by_you: memory.last_actor.is_same_user(actor),
            id: memory.id,
            text: memory.text,
            topic: memory.topic,
            visibility: memory.visibility.into(),
            owner_name: name_without_email(&memory.owner_name),
            changed_by: name_without_email(&memory.last_actor.label),
            version: memory.version,
            is_current: memory.is_current,
            updated_at: iso_date(memory.updated_at),
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct Memories {
    pub memories: Vec<MemoryItem>,
    /// True if there are others: use a query or a higher limit. With history_of, leave limit out to get all
    /// the versions.
    pub has_more: bool,
}

#[derive(Serialize, JsonSchema)]
pub struct SavedMemory {
    /// True if the same fact, with this topic and visibility, was already there. It is returned as it
    /// was, and nothing was added.
    already_existed: bool,
    #[serde(flatten)]
    memory: MemoryItem,
}

impl SavedMemory {
    pub fn new(actor: &Actor, saved: Saved) -> Self {
        Self {
            already_existed: saved.already_existed,
            memory: MemoryItem::new(actor, saved.memory),
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct SavedMemories {
    /// In the order in which they were sent.
    pub memories: Vec<SavedMemory>,
}

#[derive(Serialize, JsonSchema)]
pub struct Updated {
    pub id: String,
    pub version: i64,
}

#[derive(Serialize, JsonSchema)]
pub struct Deleted {
    pub id: String,
    pub deleted: bool,
}
