//! Drawers, their folders and items, and the files, values, comments and links of these. Everything goes
//! through `service`, `folders`, `items`, `item_move`, `batch`, `query`, `revisions`, `search`, `files`,
//! `values`, `charts`, `comments`, `links` and `trash`, which decide what the actor may see and do.

pub mod accent;
pub mod access;
pub mod batch;
pub mod chart_spec;
pub mod charts;
pub mod comments;
pub mod decimal;
pub mod files;
pub mod folders;
pub mod image_type;
pub mod item_move;
pub mod items;
pub mod links;
pub mod members;
pub mod model;
pub mod query;
pub mod reminders;
mod repository;
pub mod revisions;
pub mod search;
pub mod service;
pub mod trash;
pub mod values;
pub mod view_spec;

use crate::actor::BeginError;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The messages can be shown to the actor; they never contain internal details.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Also for what exists but the actor may not see.
    #[error("This {0} does not exist.")]
    NotFound(&'static str),
    #[error("You are not allowed to do this.")]
    Forbidden,
    #[error("The {what} was changed in the meantime; its current version is {current_version}.")]
    Conflict {
        what: &'static str,
        current_version: i64,
    },
    #[error("{0}")]
    Invalid(String),
    /// What was refused in which list of a batch. Nothing of the batch is written.
    #[error("{list}[{index}]: {error}")]
    At {
        list: &'static str,
        index: usize,
        error: Box<Error>,
    },
    #[error("Something went wrong. Please try again.")]
    Internal(#[from] anyhow::Error),
}

/// Why the content of a file cannot be saved or read. Not in `Error`, because most of what is done with
/// drawers never touches the storage.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    /// There is none, or it does not answer as it should.
    #[error("The storage for files is not available now.")]
    StorageUnavailable,
    #[error("A file can have at most 25 MB.")]
    TooLarge,
    #[error(transparent)]
    Other(#[from] Error),
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

fn at(list: &'static str, index: usize, error: Error) -> Error {
    Error::At {
        list,
        index,
        error: Box::new(error),
    }
}

impl From<BeginError> for Error {
    fn from(error: BeginError) -> Self {
        match error {
            BeginError::Disabled => Self::Forbidden,
            BeginError::Database(error) => error.into(),
        }
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(error.into())
    }
}
