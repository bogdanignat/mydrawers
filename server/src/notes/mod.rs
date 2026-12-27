//! Folders and notes. MCP and the web UI both go through these functions, which decide what the
//! actor may see and do.

pub mod access;
pub mod cursor;
pub mod export;
mod file_name;
pub mod folders;
mod input;
pub mod model;
mod repository;
pub mod revisions;
pub mod search;
pub mod service;
pub mod trash;

use crate::actor::BeginError;

pub type Result<T> = std::result::Result<T, Error>;

/// The messages can be shown to the actor; they never contain internal details.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Also for what exists but the actor may not see.
    #[error("This note or folder does not exist.")]
    NotFound,
    #[error("You are not allowed to do this.")]
    Forbidden,
    #[error("The note was changed in the meantime; its current version is {current_version}.")]
    Conflict { current_version: i64 },
    #[error("The text to replace was not found in the note.")]
    TextNotFound,
    #[error("The text to replace appears more than once in the note.")]
    TextNotUnique,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("Something went wrong. Please try again.")]
    Internal(#[from] anyhow::Error),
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
