//! What the modules share: who makes a change, who else may see it, and how names are checked.

use sqlx::{Sqlite, SqlitePool, Transaction};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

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

impl RecordedActor {
    /// Whether they are the same user, through any app.
    pub fn is_same_user(&self, actor: &Actor) -> bool {
        self.user_id == actor.user.id
    }
}

impl PartialEq<Actor> for RecordedActor {
    fn eq(&self, actor: &Actor) -> bool {
        self.kind == actor.kind && self.is_same_user(actor) && self.label == actor.label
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

/// The form in which text is searched: like `fold`, but `ș` also equals `s`. Not for names, which can
/// differ only by such marks.
pub fn fold_search(text: &str) -> String {
    let letters = text.to_lowercase();
    letters
        .nfd()
        .filter(|one| !is_combining_mark(*one))
        .collect()
}

/// The name to show to AI apps. An account made without a name has its email address as one. Of every
/// address in a name, only the part before the `@` is shown.
pub fn name_without_email(name: &str) -> String {
    let words = name.split(char::is_whitespace).map(|word| {
        // `<ana@example.com>` is an address too, but `@ana` is not.
        let address = word.trim_start_matches(['<', '(', '[', '"', '\'', ',', ';', '@']);
        match address.split_once('@') {
            Some((local, _)) => local.replace(['<', '(', '[', '"', ',', ';'], " "),
            None => word.to_owned(),
        }
    });
    words.collect::<Vec<_>>().join(" ").trim().to_owned()
}

/// The trimmed text, if it has between 1 and `max_chars` characters on one line.
pub fn line(raw: &str, max_chars: usize) -> Option<String> {
    let text = raw.trim();
    let valid =
        !text.is_empty() && text.chars().count() <= max_chars && !text.contains(char::is_control);
    valid.then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_ignores_case_and_diacritics() {
        for (text, folded) in [
            ("ĂăÂâÎîȘșŞşȚțŢţ", "aaaaiisssstttt"),
            ("Éüñ", "eun"),
            ("s\u{326}i S\u{327}I", "si si"),
            ("Plain text, 100%\n", "plain text, 100%\n"),
            ("\u{326}", ""),
        ] {
            assert_eq!(fold_search(text), folded, "{text:?}");
            // So the key of a row can be made from its old key.
            assert_eq!(fold_search(&fold(text)), folded, "{text:?}");
            assert_eq!(fold_search(folded), folded, "{text:?}");
        }
    }

    #[test]
    fn a_name_never_shows_an_email_address() {
        for (name, shown) in [
            ("ana.pop@example.com", "ana.pop"),
            (" ana@example.com ", "ana"),
            // The address was too long for a name, so its end is missing.
            ("ana@exam", "ana"),
            ("ana@", "ana"),
            ("Ana Pop", "Ana Pop"),
            ("Ana @ home", "Ana @ home"),
            ("@ana", "@ana"),
            ("@ana@example.com", "ana"),
            ("Ana <ana@example.com>", "Ana ana"),
            ("Ana<ana@example.com>", "Ana ana"),
            ("(ana@example.com) Pop", "ana Pop"),
            ("'ana@example.com', \"ion@example.com\"", "ana ion"),
            ("ana@example.com,ion@example.com", "ana"),
            ("Assistant ana@example.com", "Assistant ana"),
            ("Ana (home) <3", "Ana (home) <3"),
        ] {
            assert_eq!(name_without_email(name), shown, "{name:?}");
        }
    }

    #[test]
    fn names_keep_their_diacritics() {
        assert_eq!(fold("S\u{326}I"), "și");
        assert_ne!(fold("și"), fold("si"));
    }
}
