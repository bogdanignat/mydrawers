//! Full-text search in the titles and contents that the actor can see.

use sqlx::SqlitePool;

use super::{
    Error, Result,
    model::{Actor, NoteInfo},
    repository::lists,
    service::MAX_PAGE,
};

/// Private use characters, removed from everything that is stored: only SQLite can add them.
pub(super) const MARK_START: char = '\u{10FFF0}';
pub(super) const MARK_END: char = '\u{10FFF1}';

const MAX_QUERY_CHARS: usize = 500;

#[derive(Debug)]
pub struct SearchHit {
    pub note: NoteInfo,
    /// A part of the content, around the words that were found in it.
    pub snippet: Vec<Segment>,
}

/// Plain text: whoever shows it as HTML has to escape it.
#[derive(Debug, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub highlighted: bool,
}

/// Notes with all the words of `query`, of which the last may be unfinished. The best match first.
pub async fn search(
    db: &SqlitePool,
    actor: &Actor,
    query: &str,
    limit: u32,
) -> Result<Vec<SearchHit>> {
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(Error::Invalid(
            "The search can have at most 500 characters.",
        ));
    }
    let Some(query) = fts_query(query) else {
        return Ok(Vec::new());
    };
    let limit = limit.clamp(1, MAX_PAGE);
    let matches = lists::matching(db, &actor.user.id, &query, limit).await?;
    let hits = matches.into_iter().map(|found| SearchHit {
        note: found.info,
        snippet: segments(&found.snippet),
    });
    Ok(hits.collect())
}

/// Every word becomes a quoted string, so nothing typed is read as FTS5 syntax.
fn fts_query(input: &str) -> Option<String> {
    let words = input
        // SQLite would end the expression at a NUL.
        .split(|character: char| character.is_whitespace() || character.is_control())
        .filter(|word| word.contains(char::is_alphanumeric))
        .map(|word| format!("\"{}\"", word.replace('"', "\"\"")));
    let words: Vec<_> = words.collect();
    (!words.is_empty()).then(|| words.join(" ") + "*")
}

fn segments(snippet: &str) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut highlighted = false;
    for part in snippet.split_inclusive([MARK_START, MARK_END]) {
        let text = part.trim_end_matches([MARK_START, MARK_END]);
        if !text.is_empty() {
            segments.push(Segment {
                text: text.to_owned(),
                highlighted,
            });
        }
        highlighted = part.ends_with(MARK_START);
    }
    segments
}
