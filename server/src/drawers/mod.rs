//! Drawers and their items. Everything goes through `service` and `items`, which decide what the
//! actor may see and do.

pub mod access;
pub mod items;
pub mod model;
mod repository;
pub mod service;
pub mod view_spec;

use crate::actor::BeginError;

pub type Result<T> = std::result::Result<T, Error>;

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
    /// Which item of a batch was refused. Nothing of the batch is written.
    #[error("items[{index}]: {error}")]
    At { index: usize, error: Box<Error> },
    #[error("Something went wrong. Please try again.")]
    Internal(#[from] anyhow::Error),
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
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
