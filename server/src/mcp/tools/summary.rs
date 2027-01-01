use chrono::{DateTime, SecondsFormat};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::{
    actor::name_without_email,
    notes::model::{self, Actor, NoteInfo},
    repo::members,
};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
pub enum Visibility {
    #[default]
    Private,
    Shared,
}

impl From<Visibility> for model::Visibility {
    fn from(visibility: Visibility) -> Self {
        match visibility {
            Visibility::Private => Self::Private,
            Visibility::Shared => Self::Shared,
        }
    }
}

impl From<model::Visibility> for Visibility {
    fn from(visibility: model::Visibility) -> Self {
        match visibility {
            model::Visibility::Private => Self::Private,
            model::Visibility::Shared => Self::Shared,
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
pub struct Person {
    id: String,
    name: String,
}

impl From<members::Person> for Person {
    fn from(person: members::Person) -> Self {
        Self {
            id: person.id,
            name: name_without_email(&person.name),
        }
    }
}

impl From<(String, String)> for Person {
    fn from((id, name): (String, String)) -> Self {
        members::Person { id, name }.into()
    }
}

/// A note without its text.
#[derive(Serialize, JsonSchema)]
pub struct NoteSummary {
    id: String,
    title: String,
    /// Name of the user who owns the note.
    owner: String,
    /// False if the note belongs to another user, who shared it.
    owned_by_you: bool,
    visibility: Visibility,
    /// Only for your own notes, when they are in a folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_id: Option<String>,
    tags: Vec<String>,
    /// Grows with every change. Needed by notes_update.
    version: i64,
    /// Name of the user or of the AI client that made the last change.
    last_changed_by: String,
    /// False if someone else made the last change, even to what you own. True does not mean all of it is yours.
    changed_by_you: bool,
    /// Last change, as an ISO 8601 date in UTC.
    updated_at: String,
}

impl NoteSummary {
    pub fn new(actor: &Actor, note: NoteInfo) -> Self {
        Self {
            owned_by_you: note.owner_id == actor.user.id,
            changed_by_you: note.last_actor.is_same_user(actor),
            tags: note.tags().into_iter().map(str::to_owned).collect(),
            id: note.id,
            title: note.title,
            owner: name_without_email(&note.owner_name),
            visibility: note.visibility.into(),
            folder_id: note.folder_id,
            version: note.version,
            last_changed_by: name_without_email(&note.last_actor.label),
            updated_at: iso_date(note.updated_at),
        }
    }
}

pub fn iso_date(unix_seconds: i64) -> String {
    let date = DateTime::from_timestamp_secs(unix_seconds).unwrap_or_default();
    date.to_rfc3339_opts(SecondsFormat::Secs, true)
}
