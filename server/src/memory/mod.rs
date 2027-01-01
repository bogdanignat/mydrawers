//! Short facts about the group and its members, for the AI apps. Everything goes through `service` and
//! `start`, which decide what the actor may see and do.

mod access;
mod input;
pub mod model;
mod repository;
pub mod service;
pub mod start;

use crate::actor::BeginError;

pub type Result<T> = std::result::Result<T, Error>;

/// The messages can be shown to the actor; they never contain internal details.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Also for what exists but the actor may not see.
    #[error("This memory does not exist.")]
    NotFound,
    #[error("You are not allowed to do this.")]
    Forbidden,
    #[error("The memory was changed in the meantime; its current version is {current_version}.")]
    Conflict { current_version: i64 },
    #[error("{0}")]
    Invalid(&'static str),
    /// `free`: how many more memories the user can have. Nothing of the batch is written.
    #[error(
        "A user can have at most 500 memories, and only {free} more will fit. Nothing in this \
         call was saved: send fewer, update a memory, or delete one that is no longer needed."
    )]
    Full { free: i64 },
    /// Which memory of a batch was refused. Nothing of the batch is written.
    #[error("memories[{index}]: {error}")]
    At { index: usize, error: Box<Error> },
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
