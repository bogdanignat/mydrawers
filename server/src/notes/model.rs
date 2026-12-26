use super::cursor::Cursor;
use crate::repo::users::User;

/// Who makes a change, and through what.
#[derive(Debug, Clone)]
pub struct Actor {
    pub user: User,
    pub kind: ActorKind,
    /// The user's name, or the name of the MCP client.
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum ActorKind {
    User,
    Mcp,
}

/// An actor as recorded on a note or a revision.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RecordedActor {
    #[sqlx(rename = "actor_type")]
    pub kind: ActorKind,
    #[sqlx(rename = "actor_id")]
    pub user_id: String,
    #[sqlx(rename = "actor_label")]
    pub label: String,
}

impl PartialEq<Actor> for RecordedActor {
    fn eq(&self, actor: &Actor) -> bool {
        self.kind == actor.kind && self.user_id == actor.user.id && self.label == actor.label
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Visibility {
    Private,
    Shared,
}

/// Everything about a note except its content.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct NoteInfo {
    pub id: String,
    pub owner_id: String,
    pub owner_name: String,
    /// Always empty for anyone but the owner: folders are personal.
    pub folder_id: Option<String>,
    pub title: String,
    pub visibility: Visibility,
    pub version: i64,
    #[sqlx(flatten)]
    pub last_actor: RecordedActor,
    pub deleted_at: Option<i64>,
    pub deleted_by: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Joined with commas, which a tag cannot contain.
    #[sqlx(rename = "tags")]
    pub(super) joined_tags: String,
}

impl NoteInfo {
    /// In alphabetical order.
    pub fn tags(&self) -> Vec<&str> {
        let tags = self.joined_tags.split(',');
        tags.filter(|tag| !tag.is_empty()).collect()
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Note {
    #[sqlx(flatten)]
    pub info: NoteInfo,
    pub content_md: String,
    pub(super) shared_from_version: Option<i64>,
}

#[derive(Debug)]
pub struct NewNote {
    pub title: String,
    pub content_md: String,
    pub folder_id: Option<String>,
    pub visibility: Visibility,
    pub tags: Vec<String>,
}

/// What is `None` stays as it is.
#[derive(Debug, Default)]
pub struct NoteUpdate {
    pub title: Option<String>,
    pub content: Option<ContentUpdate>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug)]
pub enum ContentUpdate {
    Whole(String),
    /// `old_text` must appear exactly once.
    Replace {
        old_text: String,
        new_text: String,
    },
}

#[derive(Debug, Clone, Copy, Default, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Listed {
    /// Owned by the actor, private or shared.
    Mine,
    /// Shared by anyone, the actor included.
    Shared,
    #[default]
    All,
}

#[derive(Debug, Default)]
pub struct NoteFilter {
    /// Only a folder of the actor can match.
    pub folder_id: Option<String>,
    pub tag: Option<String>,
    pub listed: Listed,
}

#[derive(Debug)]
pub struct NotePage {
    pub notes: Vec<NoteInfo>,
    /// `None` on the last page.
    pub next: Option<Cursor>,
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct TagCount {
    pub tag: String,
    pub notes: i64,
}

/// A text that was replaced, without its content.
#[derive(Debug, sqlx::FromRow)]
pub struct RevisionInfo {
    /// The last version of the note that had this text.
    pub version: i64,
    pub title: String,
    /// Who replaced this text, at `created_at`.
    #[sqlx(flatten)]
    pub replaced_by: RecordedActor,
    pub created_at: i64,
}

#[derive(Debug, sqlx::FromRow)]
pub struct RevisionText {
    pub title: String,
    pub content_md: String,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Folder {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub created_at: i64,
    pub updated_at: i64,
}
