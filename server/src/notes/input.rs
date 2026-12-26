//! Validation and normalization of what actors write.

use unicode_normalization::UnicodeNormalization;

use super::{
    Error, Result,
    search::{MARK_END, MARK_START},
};

pub const MAX_CONTENT_BYTES: usize = 256 * 1024;
const MAX_TAGS: usize = 20;

pub fn title(raw: &str) -> Result<String> {
    line(raw, 200).ok_or(Error::Invalid(
        "The title must have between 1 and 200 characters, on one line.",
    ))
}

pub fn folder_name(raw: &str) -> Result<String> {
    line(raw, 100).ok_or(Error::Invalid(
        "The folder name must have between 1 and 100 characters, on one line.",
    ))
}

pub fn content(raw: &str) -> Result<String> {
    let content = without_marks(raw);
    if content.len() > MAX_CONTENT_BYTES {
        return Err(Error::Invalid("The content can have at most 256 KB."));
    }
    Ok(content)
}

/// Sorted and without duplicates, like the ones read back from the database.
pub fn tags(raw: &[String]) -> Result<Vec<String>> {
    let mut tags = raw.iter().map(|raw| tag(raw)).collect::<Result<Vec<_>>>()?;
    tags.sort();
    tags.dedup();
    if tags.len() > MAX_TAGS {
        return Err(Error::Invalid("A note can have at most 20 tags."));
    }
    Ok(tags)
}

pub fn tag(raw: &str) -> Result<String> {
    // Without the marks first, because one can keep a letter apart from its diacritic.
    let tag = line(&fold(&without_marks(raw)), 50).filter(|tag| !tag.contains(','));
    tag.ok_or(Error::Invalid(
        "A tag must have between 1 and 50 characters, without commas.",
    ))
}

/// The form in which names are compared: `Ș` equals `ș`, however they are encoded.
pub fn fold(text: &str) -> String {
    text.to_lowercase().nfc().collect()
}

fn line(raw: &str, max_chars: usize) -> Option<String> {
    let text = without_marks(raw).trim().to_owned();
    let valid =
        !text.is_empty() && text.chars().count() <= max_chars && !text.contains(char::is_control);
    valid.then_some(text)
}

/// Stored text cannot contain the characters that mark a highlight in search results.
pub fn without_marks(raw: &str) -> String {
    raw.replace([MARK_START, MARK_END], "")
}

/// Refuses to guess when `old_text` does not appear exactly once.
pub fn replace_once(content: &str, old_text: &str, new_text: &str) -> Result<String> {
    let Some(first) = old_text.chars().next() else {
        return Err(Error::Invalid("The text to replace cannot be empty."));
    };
    let start = content.find(old_text).ok_or(Error::TextNotFound)?;
    // Starts one character later, so that overlapping matches count too.
    if content[start + first.len_utf8()..].contains(old_text) {
        return Err(Error::TextNotUnique);
    }
    let end = start + old_text.len();
    Ok([&content[..start], new_text, &content[end..]].concat())
}
