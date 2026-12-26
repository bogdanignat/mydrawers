//! Notes as `note://{id}` resources, next to the page that shows them in a chat. Every token may read
//! them, because every scope includes reading.

use rmcp::{
    ErrorData,
    model::{
        CacheScope, ListResourceTemplatesResult, ListResourcesResult, ReadResourceResponse,
        ReadResourceResult, Resource, ResourceContents, ResourceTemplate,
    },
};
use sqlx::SqlitePool;

use super::{internal_error, note_view};
use crate::notes::{
    Error,
    model::{Actor, NoteFilter},
    service,
};

const SCHEME: &str = "note://";
const MIME_TYPE: &str = "text/markdown";
const LISTED: u32 = 20;

/// Only the last changed notes; the tools find the others.
pub async fn list(db: &SqlitePool, actor: &Actor) -> Result<ListResourcesResult, ErrorData> {
    let page = service::list(db, actor, NoteFilter::default(), None, LISTED).await;
    let notes = page.map_err(protocol_error)?.notes.into_iter();
    let resources = notes.map(|note| {
        Resource::new(format!("{SCHEME}{}", note.id), note.title)
            .with_description(format!("Note of {}", note.owner_name))
            .with_mime_type(MIME_TYPE)
    });
    let list =
        ListResourcesResult::with_all_items(resources.chain([note_view::resource()]).collect());
    Ok(list.with_cache_scope(CacheScope::Private))
}

pub fn templates() -> ListResourceTemplatesResult {
    let note = ResourceTemplate::new(format!("{SCHEME}{{id}}"), "note")
        .with_title("Note")
        .with_description("The Markdown text of a note, by its id")
        .with_mime_type(MIME_TYPE);
    ListResourceTemplatesResult::with_all_items(vec![note])
}

pub async fn read(
    db: &SqlitePool,
    actor: &Actor,
    uri: String,
) -> Result<ReadResourceResponse, ErrorData> {
    let contents = if uri == note_view::URI {
        note_view::page().map_err(internal_error)?
    } else {
        let note = match uri.strip_prefix(SCHEME) {
            Some(id) => service::read(db, actor, id).await,
            None => Err(Error::NotFound),
        };
        let note = note.map_err(protocol_error)?;
        ResourceContents::text(note.content_md, uri).with_mime_type(MIME_TYPE)
    };
    let result = ReadResourceResult::new(vec![contents]);
    Ok(result.with_cache_scope(CacheScope::Private).into())
}

fn protocol_error(error: Error) -> ErrorData {
    match error {
        Error::NotFound => ErrorData::resource_not_found("This note does not exist.", None),
        // Its own message hides the cause, which the log needs.
        Error::Internal(details) => internal_error(details),
        error => internal_error(error),
    }
}
