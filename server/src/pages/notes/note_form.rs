use serde::Deserialize;

use super::chosen;
use crate::notes::{
    Error, Result,
    model::{ContentUpdate, NewNote, NoteUpdate, Visibility},
};

/// More than the longest tags a note can have. Without it, millions of commas would be split.
const MAX_TAGS_CHARS: usize = 2000;

/// What the user typed about a note, new or not.
#[derive(Default, Deserialize)]
pub struct NoteForm {
    pub title: String,
    pub tags: String,
    pub content: String,
    /// Only the owner's form has it, empty for no folder.
    pub folder: Option<String>,
    /// Where the note was when the form was shown.
    #[serde(default)]
    pub original_folder: String,
    /// Without it, an existing note is never at the expected version.
    #[serde(default)]
    pub expected_version: i64,
}

impl NoteForm {
    pub fn new_note(&self) -> Result<NewNote> {
        Ok(NewNote {
            title: self.title.clone(),
            content_md: self.content(),
            folder_id: self.folder.as_deref().and_then(chosen).map(str::to_owned),
            visibility: Visibility::Private,
            tags: self.tags()?,
        })
    }

    pub fn update(&self) -> Result<NoteUpdate> {
        Ok(NoteUpdate {
            title: Some(self.title.clone()),
            content: Some(ContentUpdate::Whole(self.content())),
            tags: Some(self.tags()?),
        })
    }

    /// Follows a note that was moved in the meantime, unless the user chose another folder himself.
    /// Returns `false` if there is nothing to tell him about `current`.
    pub fn follow_move(&mut self, current: &str) -> bool {
        let moved = self.original_folder != current;
        if self.folder.as_ref() == Some(&self.original_folder) {
            self.folder = Some(current.to_owned());
        }
        self.original_folder = current.to_owned();
        moved || self.folder.as_deref() != Some(current)
    }

    fn tags(&self) -> Result<Vec<String>> {
        if self.tags.chars().count() > MAX_TAGS_CHARS {
            return Err(Error::Invalid(
                "The tags can have at most 2000 characters together.",
            ));
        }
        let tags = self.tags.split(',').map(str::trim);
        let tags = tags.filter(|tag| !tag.is_empty());
        Ok(tags.map(str::to_owned).collect())
    }

    /// Browsers send every line break as CRLF.
    fn content(&self) -> String {
        self.content.replace("\r\n", "\n")
    }
}
