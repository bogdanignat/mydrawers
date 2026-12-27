//! Lists and their tasks. MCP goes through these functions, which decide what the actor may see and
//! do.

pub mod access;
pub mod agenda;
mod calendar;
mod content;
pub mod inbox;
mod input;
pub mod lists;
pub mod model;
pub mod occurrences;
pub mod people;
mod reminder;
mod repeat;
mod repository;
mod schedule;
pub mod service;
pub mod status;

use crate::actor::BeginError;

pub type Result<T> = std::result::Result<T, Error>;

/// The messages can be shown to the actor; they never contain internal details.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Also for what exists but the actor may not see, here and below.
    #[error("This list does not exist.")]
    ListNotFound,
    #[error("This task does not exist.")]
    TaskNotFound,
    #[error("You are not allowed to do this.")]
    Forbidden,
    #[error("The {what} was changed in the meantime; its current version is {current_version}.")]
    Conflict {
        what: &'static str,
        current_version: i64,
    },
    #[error("This needs the user's time zone, and he has not set one.")]
    NoTimezone,
    #[error("Only an active member who can see the list can be assigned.")]
    CannotBeAssigned,
    #[error("This task repeats, so it cannot be marked as a whole, only on each day.")]
    Repeats,
    #[error("{0}")]
    Invalid(&'static str),
    /// Which element of a batch was refused. Nothing of the batch is written.
    #[error("{place}[{index}]: {error}")]
    At {
        place: &'static str,
        index: usize,
        error: Box<Error>,
    },
    #[error("Something went wrong. Please try again.")]
    Internal(#[from] anyhow::Error),
}

impl Error {
    /// `place` is the name of the batch, as the client sent it.
    fn at(self, place: &'static str, index: usize) -> Self {
        let error = Box::new(self);
        Self::At {
            place,
            index,
            error,
        }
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
