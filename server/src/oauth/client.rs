//! Who asks for access. Nothing that a client says about itself is verified.

use super::{authorize::Refusal, document, fetch::FetchError};
use crate::{
    AppState,
    auth::{
        input::MAX_NAME,
        rate_limit::{self, Reservation},
    },
    db::{self, now},
    repo::oauth_clients::{self, Client, ClientKind},
};

/// For so long a document is not read again.
const FRESH: i64 = 24 * 60 * 60;
/// For so long a document is still used while it cannot be read again.
const USABLE: i64 = 7 * 24 * 60 * 60;
/// Clients that nobody has approved are forgotten after this time.
pub const UNUSED_LIFETIME: i64 = 7 * 24 * 60 * 60;
/// Clients with a document that nobody has approved yet.
const MAX_UNUSED: i64 = 100;

/// Can make a request to the address in `client_id`, so it is only for a signed-in user, whose requests
/// are limited.
pub async fn find(state: &AppState, user_id: &str, client_id: &str) -> Result<Client, Refusal> {
    // A registered client has no document that could get old.
    let read_within = |client: &Client, age| client.fetched_at.is_none_or(|at| now() - at < age);
    let saved = match oauth_clients::find(&state.db, client_id).await? {
        Some(client) if read_within(&client, FRESH) => return Ok(client),
        saved => saved,
    };
    let unknown = Refusal::Because("This app is unknown, or its description is not valid.");
    let Some(url) = document::url(client_id, &state.config.public_url) else {
        return Err(unknown);
    };
    let or_saved = |saved: Option<Client>, reason| {
        saved
            .filter(|client| read_within(client, USABLE))
            .ok_or(Refusal::Because(reason))
    };
    let reservation = rate_limit::reserve_document_read(&state.db, user_id).await?;
    if let Reservation::Limited { .. } = reservation {
        let reason = "There were too many attempts to connect apps. Please try again later.";
        return or_saved(saved, reason);
    }
    match (state.fetch_document)(url).await {
        Ok(body) => {
            let client = document::parse(client_id, &body).ok_or(unknown)?;
            let mut tx = db::begin_write(&state.db).await?;
            oauth_clients::delete_unused(&mut *tx, now() - UNUSED_LIFETIME).await?;
            if saved.is_none() {
                oauth_clients::trim_unused(&mut *tx, ClientKind::Cimd, MAX_UNUSED - 1).await?;
            }
            oauth_clients::save(&mut *tx, &client).await?;
            tx.commit().await?;
            Ok(client)
        }
        Err(FetchError::Unavailable) => or_saved(
            saved,
            "The description of this app cannot be read right now. Please try again later.",
        ),
        Err(FetchError::Refused) => Err(unknown),
    }
}

/// A name that is safe to show: one line, without characters that hide or reorder others.
pub fn clean_name(raw: Option<&str>) -> String {
    let visible: String = raw
        .unwrap_or_default()
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .filter(|character| !is_invisible(*character))
        .collect();
    let words: Vec<_> = visible.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(MAX_NAME).collect();
    match name.trim_end() {
        "" => "Unnamed app".to_owned(),
        name => name.to_owned(),
    }
}

fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{ad}'
            | '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        for (raw, clean) in [
            (None, "Unnamed app"),
            (Some(" \u{200b}\n"), "Unnamed app"),
            (Some("  Claude \t\r\n Code "), "Claude Code"),
            (Some("\u{202e}edualC\u{2066}"), "edualC"),
            (Some("Însemnări 📝"), "Însemnări 📝"),
        ] {
            assert_eq!(clean_name(raw), clean);
        }
        assert_eq!(clean_name(Some(&"ș".repeat(200))), "ș".repeat(100));
    }
}
