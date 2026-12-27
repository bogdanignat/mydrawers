//! What the modules share: who makes a change, who else may see it, and how names are checked.

use sqlx::{Sqlite, SqlitePool, Transaction};
use unicode_normalization::UnicodeNormalization;

use crate::{
    db,
    repo::{members, users::User},
};

/// Who makes a change, and through what.
#[derive(Debug, Clone)]
pub struct Actor {
    pub user: User,
    pub kind: ActorKind,
    /// The user's name, or the name of the MCP client.
    pub label: String,
}

#[derive(Debug, thiserror::Error)]
pub enum BeginError {
    #[error("the user is disabled")]
    Disabled,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

/// Starts a transaction that writes, and returns the actor with the rights he has in it: he may have
/// been disabled or demoted since the request was let in.
pub async fn begin_write(
    db: &SqlitePool,
    actor: &Actor,
) -> Result<(Transaction<'static, Sqlite>, Actor), BeginError> {
    let mut tx = db::begin_write(db).await?;
    let user = members::find_active(&mut *tx, &actor.user.id).await?;
    let user = user.ok_or(BeginError::Disabled)?;
    let actor = Actor {
        user,
        ..actor.clone()
    };
    Ok((tx, actor))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum ActorKind {
    User,
    Mcp,
}

/// An actor as recorded next to what he changed.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RecordedActor {
    #[sqlx(rename = "actor_type")]
    pub kind: ActorKind,
    #[sqlx(rename = "actor_id")]
    pub user_id: String,
    #[sqlx(rename = "actor_label")]
    pub label: String,
}

impl PartialEq<Actor> for RecordedActor {
    fn eq(&self, actor: &Actor) -> bool {
        self.kind == actor.kind && self.user_id == actor.user.id && self.label == actor.label
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Visibility {
    Private,
    Shared,
}

/// The form in which names are compared: `Ș` equals `ș`, however they are encoded.
pub fn fold(text: &str) -> String {
    text.to_lowercase().nfc().collect()
}

/// The trimmed text, if it has between 1 and `max_chars` characters on one line.
pub fn line(raw: &str, max_chars: usize) -> Option<String> {
    let text = raw.trim();
    let valid =
        !text.is_empty() && text.chars().count() <= max_chars && !text.contains(char::is_control);
    valid.then(|| text.to_owned())
}
