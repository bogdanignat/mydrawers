use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use super::{
    Failure,
    summary::{NoteSummary, Visibility},
};
use crate::{
    mcp::{caller::Caller, server::Server},
    notes::{
        self, Error,
        model::{ContentUpdate, NewNote, NoteUpdate},
        service, trash,
    },
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateNote {
    /// On one line. Do not repeat it at the beginning of the content.
    #[schemars(length(min = 1, max = 200))]
    title: String,
    /// Markdown, at most 256 KB.
    content: String,
    /// Id of one of the user's folders, from folders_list. Leave it out for no folder.
    folder_id: Option<String>,
    /// `shared` only if the user asked to share the note: all users can then read and change it.
    #[serde(default)]
    visibility: Visibility,
    /// Saved in lowercase, without commas.
    #[serde(default)]
    #[schemars(length(max = 20), inner(length(min = 1, max = 50)))]
    tags: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateNote {
    id: String,
    /// The version you have read. The update is refused if the note was changed since then.
    expected_version: i64,
    #[schemars(length(min = 1, max = 200))]
    title: Option<String>,
    /// The whole new Markdown text. Not together with old_text and new_text.
    content: Option<String>,
    /// Text to replace, exactly as it is in the note, where it must appear only once.
    #[schemars(length(min = 1))]
    old_text: Option<String>,
    /// What to put instead of old_text; empty to delete it.
    new_text: Option<String>,
    /// All tags of the note from now on; the ones left out are removed.
    #[schemars(length(max = 20), inner(length(min = 1, max = 50)))]
    tags: Option<Vec<String>>,
}

impl UpdateNote {
    fn into_update(self) -> notes::Result<NoteUpdate> {
        let content = match (self.content, self.old_text, self.new_text) {
            (None, None, None) if self.title.is_none() && self.tags.is_none() => {
                return Err(Error::Invalid(
                    "There is nothing to change: send a title, content, old_text with new_text, or \
                     tags.",
                ));
            }
            (None, None, None) => None,
            (Some(content), None, None) => Some(ContentUpdate::Whole(content)),
            (None, Some(old_text), Some(new_text)) => {
                Some(ContentUpdate::Replace { old_text, new_text })
            }
            _ => {
                return Err(Error::Invalid(
                    "Send either content, or old_text together with new_text.",
                ));
            }
        };
        Ok(NoteUpdate {
            title: self.title,
            content,
            tags: self.tags,
        })
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppendToNote {
    id: String,
    /// Markdown to add after the current text, on a new line.
    #[schemars(length(min = 1))]
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TrashNote {
    id: String,
}

#[derive(Serialize, JsonSchema)]
struct Trashed {
    id: String,
    message: &'static str,
}

#[tool_router(router = change_tools, vis = "pub(super)")]
impl Server {
    /// Create a note. It is private unless visibility is `shared`. Choose now: the visibility of an
    /// existing note can be changed only by the user, in the web UI.
    /// Keep notes in folders: call folders_list first and choose one that fits. If none fits, do not save
    /// yet: ask the user if he wants a new folder. Leave the note out of folders only if he prefers it.
    #[tool(
        title = "Create a note",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn notes_create(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<CreateNote>,
    ) -> Result<Json<NoteSummary>, Failure> {
        let note = NewNote {
            title: input.title,
            content_md: input.content,
            folder_id: input.folder_id,
            visibility: input.visibility.into(),
            tags: input.tags,
        };
        let note = service::create(&self.db, &caller.actor, note).await?;
        Ok(Json(NoteSummary::new(&caller.actor, note.info)))
    }

    /// Change the title, text or tags of a note; what you leave out stays as it is. Read the note
    /// first, for its version. For a long note or a small change, replace only a part with old_text
    /// and new_text instead of sending the whole content. To add at the end, use notes_append.
    #[tool(
        title = "Update a note",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn notes_update(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<UpdateNote>,
    ) -> Result<Json<NoteSummary>, Failure> {
        let (id, version) = (input.id.clone(), input.expected_version);
        let update = input.into_update()?;
        let note = service::update(&self.db, &caller.actor, &id, version, update).await?;
        Ok(Json(NoteSummary::new(&caller.actor, note.info)))
    }

    /// Add text at the end of a note. Nothing is overwritten, so you do not have to read it first.
    #[tool(
        title = "Append to a note",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn notes_append(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<AppendToNote>,
    ) -> Result<Json<NoteSummary>, Failure> {
        if input.text.is_empty() {
            return Err(Error::Invalid("The text to add cannot be empty.").into());
        }
        let note = service::append(&self.db, &caller.actor, &input.id, &input.text).await?;
        Ok(Json(NoteSummary::new(&caller.actor, note.info)))
    }

    /// Move a note to the trash. This is reversible: the user can restore it from the web UI.
    #[tool(
        title = "Move a note to the trash",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn notes_trash(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<TrashNote>,
    ) -> Result<Json<Trashed>, Failure> {
        trash::put(&self.db, &caller.actor, &input.id).await?;
        Ok(Json(Trashed {
            id: input.id,
            message: "The note is in the trash. The user can restore it from the web UI.",
        }))
    }
}
