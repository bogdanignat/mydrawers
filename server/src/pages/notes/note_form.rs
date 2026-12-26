use serde::Deserialize;

/// What the user typed about a note, new or not.
#[derive(Default, Deserialize)]
pub struct NoteForm {
    pub title: String,
    pub tags: String,
    pub content: String,
    /// Only the owner's form has it, empty for no folder.
    pub folder: Option<String>,
    /// Without it, an existing note is never at the expected version.
    #[serde(default)]
    pub expected_version: i64,
}

impl NoteForm {
    pub fn tags(&self) -> Vec<String> {
        let tags = self.tags.split(',').map(str::trim);
        let tags = tags.filter(|tag| !tag.is_empty());
        tags.map(str::to_owned).collect()
    }

    /// Browsers send every line break as CRLF.
    pub fn content(&self) -> String {
        self.content.replace("\r\n", "\n")
    }
}
