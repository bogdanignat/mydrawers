use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use super::view_spec::ViewSpec;
use crate::notes::cursor::Cursor;
pub use crate::{
    actor::{Actor, RecordedActor, Visibility},
    repo::members::Person,
};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Drawer {
    pub id: String,
    pub owner_id: String,
    pub owner_name: String,
    pub name: String,
    pub visibility: Visibility,
    #[sqlx(try_from = "String")]
    pub members: Members,
    #[sqlx(try_from = "String")]
    pub view_spec: ViewSpec,
    pub item_count: i64,
    /// The others see only what was replaced in its items after this time.
    pub history_from: i64,
    pub version: i64,
    #[sqlx(flatten)]
    pub last_actor: RecordedActor,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Those who see a private drawer besides its owner, in the order of their ids. A shared drawer has none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Members(pub Vec<Person>);

impl TryFrom<String> for Members {
    type Error = serde_json::Error;

    fn try_from(json: String) -> Result<Self, Self::Error> {
        serde_json::from_str(&json)
    }
}

/// What is `None` stays as it is.
#[derive(Debug, Default)]
pub struct DrawerUpdate {
    pub name: Option<String>,
    pub visibility: Option<Visibility>,
    pub view_spec: Option<ViewSpec>,
    /// All of them.
    pub member_ids: Option<Vec<String>>,
}

/// Groups items of one drawer, for everyone who sees it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Folder {
    pub id: String,
    pub drawer_id: String,
    /// Empty at the top level.
    pub parent_id: Option<String>,
    pub name: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// The value of each field that has one, by its key. Also has the values of fields that were removed
/// from the drawer, so show only the ones in its `view_spec`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fields(pub BTreeMap<String, String>);

impl TryFrom<String> for Fields {
    type Error = serde_json::Error;

    fn try_from(json: String) -> Result<Self, Self::Error> {
        serde_json::from_str(&json)
    }
}

/// What the members write in an item.
#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct Content {
    pub title: String,
    pub notes: String,
    #[sqlx(try_from = "String")]
    pub fields: Fields,
    pub due_on: Option<String>,
    /// Only with `due_on`.
    pub remind_days_before: Option<i64>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Item {
    pub id: String,
    pub drawer_id: String,
    /// Empty at the top level. Not in the content, so the history of the item does not have it.
    pub folder_id: Option<String>,
    #[sqlx(flatten)]
    pub content: Content,
    /// When the reminder or its date was last changed. Empty without a reminder.
    pub remind_since: Option<i64>,
    pub version: i64,
    #[sqlx(flatten)]
    pub last_actor: RecordedActor,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What an item had before a change, without its content.
#[derive(Debug, sqlx::FromRow)]
pub struct ItemRevisionInfo {
    /// The last version of the item that had this content.
    pub version: i64,
    pub title: String,
    /// Who replaced this content, at `created_at`.
    #[sqlx(flatten)]
    pub replaced_by: RecordedActor,
    pub created_at: i64,
}

/// Like `ItemRevisionInfo`, with the content.
#[derive(Debug, sqlx::FromRow)]
pub struct ItemRevision {
    pub version: i64,
    #[sqlx(flatten)]
    pub content: Content,
    #[sqlx(flatten)]
    pub replaced_by: RecordedActor,
    pub created_at: i64,
}

/// Also describes a new item. What is missing stays as it is.
#[derive(Debug, Default)]
pub struct ItemUpdate {
    pub title: Option<String>,
    pub notes: Option<String>,
    /// Only the fields that change. An empty value removes the one that was there.
    pub fields: BTreeMap<String, String>,
    /// An empty one removes the date, and the reminder with it.
    pub due_on: Option<String>,
    /// `Some(None)` removes the reminder.
    pub remind_days_before: Option<Option<i64>>,
}

/// An item whose date is near, as the inbox shows it.
#[derive(Debug, sqlx::FromRow)]
pub struct DueItem {
    pub drawer_id: String,
    pub drawer_name: String,
    pub item_id: String,
    pub title: String,
    pub due_on: String,
    /// What the date means in this drawer.
    pub due_label: Option<String>,
}

/// Where in a drawer to look for items.
#[derive(Debug)]
pub enum FolderFilter {
    /// Only those without a folder.
    Root,
    /// Only those directly in the folder with this id.
    Direct(String),
    /// Those in the folder with this id and in all its subfolders.
    Subtree(String),
}

#[derive(Debug, Default)]
pub struct ItemFilter {
    /// Words that the item must have, all of them, in any order, in itself or in the texts of its files.
    pub query: String,
    /// Only the items with a stored file that has no text.
    pub missing_file_text: bool,
    /// Only for one drawer. Everywhere in it if missing.
    pub folder: Option<FolderFilter>,
    pub limit: Option<u32>,
    /// How many of the first ones to skip.
    pub offset: u32,
}

/// What `query` and `search::items` look for. Everything given must match.
#[derive(Debug, Default)]
pub struct ItemQuery {
    pub filter: ItemFilter,
    /// Which date is between `date_from` and `date_to`, both included: the key of a date field, or `due_on`,
    /// which is also the default.
    pub date_field: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub field_filters: Vec<FieldFilter>,
    /// The key of a number field to add up.
    pub sum_field: Option<String>,
    /// The key of a field, or `due_on`: a total for each of its values.
    pub group_by: Option<String>,
}

/// Has at least one of `eq`, `min` and `max`, the last two included and not for texts and choices.
#[derive(Debug, Default)]
pub struct FieldFilter {
    pub key: String,
    pub eq: Option<String>,
    pub min: Option<String>,
    pub max: Option<String>,
}

#[derive(Debug, sqlx::FromRow)]
pub struct Comment {
    pub id: String,
    pub text: String,
    #[sqlx(flatten)]
    pub author: RecordedActor,
    /// The user's own name, also when he wrote it through an app.
    pub author_name: String,
    pub created_at: i64,
    /// Whether the actor who reads it may delete it. Not in the database: `comments` decides it.
    #[sqlx(skip)]
    pub can_delete: bool,
}

#[derive(Debug)]
pub struct CommentPage {
    pub comments: Vec<Comment>,
    /// How many the item has, on all pages.
    pub total: i64,
    /// Where the next page starts.
    pub next: Option<Cursor>,
}

/// The other end of a link, as an item shows it.
#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct LinkedItem {
    pub drawer_id: String,
    pub drawer_name: String,
    pub item_id: String,
    pub title: String,
}

#[derive(Debug, sqlx::FromRow)]
pub struct TrashedDrawer {
    pub id: String,
    pub name: String,
    pub trashed_at: i64,
}

#[derive(Debug, sqlx::FromRow)]
pub struct TrashedItem {
    pub id: String,
    pub title: String,
    pub drawer_id: String,
    pub drawer_name: String,
    pub trashed_at: i64,
}

/// What a user has in the trash. The items of the drawers that are there come back with them, so they
/// are not listed.
#[derive(Debug)]
pub struct Trash {
    /// All of them, but only on the first page.
    pub drawers: Vec<TrashedDrawer>,
    pub items: Vec<TrashedItem>,
    /// Where the next page of items starts.
    pub next: Option<Cursor>,
}

/// The types of images that every browser shows and that cannot have scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum ImageType {
    Jpeg,
    Png,
    Webp,
    Gif,
}

impl ImageType {
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
        }
    }
}

/// A file of an item, without its content.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DrawerFile {
    pub id: String,
    pub item_id: String,
    pub name: String,
    pub size_bytes: i64,
    /// Only for images that can be shown.
    pub image_type: Option<ImageType>,
    /// How many characters its text has, if it has one.
    pub text_chars: Option<i64>,
}

/// What is written in a file, as Markdown.
#[derive(Debug, sqlx::FromRow)]
pub struct FileText {
    pub content_md: String,
    #[sqlx(flatten)]
    pub written_by: RecordedActor,
    pub updated_at: i64,
}

#[derive(Debug)]
pub struct ItemPage {
    pub items: Vec<Item>,
    pub has_more: bool,
}
