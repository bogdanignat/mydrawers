//! Tells the connected AI apps that the inbox of their user has something new, with the webhooks of
//! MCP Events. The messages leave this server, so they have no titles and no names: an app reads the
//! details from the inbox.

mod access;
mod delivery;
mod filter;
mod message;
pub mod round;
mod signing;
pub mod subscriptions;
pub mod target;
mod verification;
pub mod worker;

/// The only event.
pub const ITEM_CREATED: &str = "inbox.item_created";

pub type Result<T> = std::result::Result<T, Error>;

/// The messages can be shown to the app; they never contain internal details.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("There is no such event.")]
    UnknownEvent,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("The app is no longer connected, or can no longer read these inbox items.")]
    Forbidden,
    #[error("The user already has {0} subscriptions. End one of them first.")]
    TooMany(i64),
    /// With the category of the problem.
    #[error("The callback address could not be verified.")]
    Callback(&'static str),
    #[error("Something went wrong. Please try again.")]
    Internal(#[from] anyhow::Error),
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::Internal(error.into())
    }
}
