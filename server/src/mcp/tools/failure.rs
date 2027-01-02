use rmcp::{
    ErrorData,
    handler::server::tool::IntoCallToolResult,
    model::{CallToolResponse, CallToolResult, ContentBlock},
};

use crate::{
    drawers::{self, FileError},
    memory, notes, tasks,
};

/// An error that the model sees and can act on: what happened, then what to do about it.
pub struct Failure(String);

impl From<notes::Error> for Failure {
    fn from(error: notes::Error) -> Self {
        use notes::Error::*;
        let advice = match &error {
            NotFound => " Use notes_search, notes_list or folders_list to find the right id.",
            Forbidden => {
                " Only the owner of a note, or an admin if the note is shared, can move it to the \
                 trash."
            }
            Conflict { .. } => " Read the note again before updating.",
            TextNotFound => " Read the note again and copy old_text exactly as it is there.",
            TextNotUnique => " Add more of the text around it to old_text.",
            Invalid(_) => "",
            Internal(details) => log(details),
        };
        Self(format!("{error}{advice}"))
    }
}

impl From<tasks::Error> for Failure {
    fn from(error: tasks::Error) -> Self {
        let advice = tasks_advice(&error);
        Self(format!("{error}{advice}"))
    }
}

impl From<drawers::Error> for Failure {
    fn from(error: drawers::Error) -> Self {
        let advice = drawers_advice(&error);
        Self(format!("{error}{advice}"))
    }
}

impl From<FileError> for Failure {
    fn from(error: FileError) -> Self {
        let advice = match error {
            // Unlike for the other tools, it is not about what only an owner may do.
            FileError::Other(drawers::Error::Forbidden) => {
                " The app may no longer add files for this user, who has to connect it again."
            }
            FileError::Other(error) => return error.into(),
            FileError::StorageUnavailable => " Nothing was added: try again later.",
            FileError::TooLarge => " Nothing was added.",
        };
        Self(format!("{error}{advice}"))
    }
}

impl From<memory::Error> for Failure {
    fn from(error: memory::Error) -> Self {
        use memory::Error::*;
        let advice = match &error {
            NotFound => " Use memory_list to find the right id.",
            Forbidden => {
                " Only an admin can delete a shared memory or make it private, and only its owner can \
                 read its old versions."
            }
            Conflict { .. } => " Read it again with memory_list before changing it.",
            Invalid(_) | Full { .. } => "",
            At { .. } => " Nothing in this call was saved.",
            Internal(details) => log(details),
        };
        Self(format!("{error}{advice}"))
    }
}

fn tasks_advice(error: &tasks::Error) -> String {
    use tasks::Error::*;
    let advice = match error {
        ListNotFound => " Use lists_list to find the right id.",
        TaskNotFound => " Use tasks_list to find the right id.",
        Forbidden => {
            " Only the owner of a list can rename or share it. An admin can also archive a shared \
             list or make it private."
        }
        Conflict { .. } => " Read it again with lists_list or tasks_list before changing it.",
        NoTimezone => {
            " Ask the user where he is, save his time zone with profile_update, then try again."
        }
        CannotBeAssigned => " Use members_list to find the right id.",
        Repeats => {
            " For one day, use occurrences_update. To end the task, set the last day in repeat with \
             tasks_update, or delete it with tasks_trash."
        }
        Invalid(_) => "",
        At { error, .. } => {
            return format!("{} Nothing in this call was saved.", tasks_advice(error));
        }
        Internal(details) => log(details),
    };
    advice.to_owned()
}

fn drawers_advice(error: &drawers::Error) -> String {
    use drawers::Error::*;
    let advice = match error {
        NotFound("drawer") => {
            " Use drawers_list to find the right id, or drawers_trash_list if the user may have moved it \
             to the trash."
        }
        NotFound("folder") => " Use drawer_folders_list to find the right id.",
        NotFound("series") => " Use drawer_series_list to find the right key.",
        NotFound("value") => " Use drawer_values_query with the item_id to find its values.",
        NotFound("comment") => " Use drawer_comments_list to find the comments of the item.",
        NotFound("revision") => {
            " Use drawer_items_history without a version to list the versions of the item."
        }
        NotFound(_) => {
            " Use drawer_items_list to find the right id, or drawers_trash_list if the user may have \
             moved it to the trash."
        }
        Forbidden => {
            " Only the owner of a drawer can rename it, change its view_spec or choose with whom it is \
             shared. An admin can also move a `shared` drawer to the trash or make it private. Only \
             the author of a comment or the owner of the drawer can delete it."
        }
        // Also from the tools for values, which drawer_items_read does not show.
        Conflict { what: "item", .. } => {
            " Read it again with drawer_items_read before changing it. If you were saving or deleting \
             values, then read its values too, with drawer_values_query, and send only what still has \
             to change."
        }
        Conflict { .. } => " Read it again with drawers_read before changing it.",
        Invalid(_) => "",
        At { error, .. } => {
            return format!("{} Nothing in this call was saved.", drawers_advice(error));
        }
        Internal(details) => log(details),
    };
    advice.to_owned()
}

fn log(details: &anyhow::Error) -> &'static str {
    tracing::error!("MCP tool failed: {details:#}");
    ""
}

impl IntoCallToolResult for Failure {
    fn into_call_tool_result(self) -> Result<CallToolResponse, ErrorData> {
        let message = ContentBlock::text(self.0);
        Ok(CallToolResult::error(vec![message]).into())
    }
}
