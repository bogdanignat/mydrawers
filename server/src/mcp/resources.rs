//! Notes as `note://{id}` resources, next to the page that shows them in a chat. All of them need the
//! right to read notes.

use rmcp::{
    ErrorData,
    model::{
        CacheScope, ListResourceTemplatesResult, ListResourcesResult, ReadResourceResponse,
        ReadResourceResult, Resource, ResourceContents, ResourceTemplate,
    },
};
use sqlx::SqlitePool;

use super::{caller::Caller, internal_error, note_view};
use crate::{
    auth::scopes::Access,
    config::Module,
    notes::{Error, model::NoteFilter, service},
};

const SCHEME: &str = "note://";
const MIME_TYPE: &str = "text/markdown";
const LISTED: u32 = 20;

fn may_read(caller: &Caller) -> bool {
    caller.may(Module::Notes, Access::Read)
}

/// Only the last changed notes; the tools find the others.
pub async fn list(db: &SqlitePool, caller: &Caller) -> Result<ListResourcesResult, ErrorData> {
    if !may_read(caller) {
        let nothing = ListResourcesResult::with_all_items(Vec::new());
        return Ok(nothing.with_cache_scope(CacheScope::Private));
    }
    let page = service::list(db, &caller.actor, NoteFilter::default(), None, LISTED).await;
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

pub fn templates(caller: &Caller) -> ListResourceTemplatesResult {
    let note = ResourceTemplate::new(format!("{SCHEME}{{id}}"), "note")
        .with_title("Note")
        .with_description("The Markdown text of a note, by its id")
        .with_mime_type(MIME_TYPE);
    let templates = match may_read(caller) {
        true => vec![note],
        false => Vec::new(),
    };
    let list = ListResourceTemplatesResult::with_all_items(templates);
    // The list depends on the token.
    list.with_cache_scope(CacheScope::Private)
}

pub async fn read(
    db: &SqlitePool,
    caller: &Caller,
    uri: String,
) -> Result<ReadResourceResponse, ErrorData> {
    if !may_read(caller) {
        let refusal = caller.refusal(Module::Notes);
        return Err(ErrorData::resource_not_found(refusal, None));
    }
    let contents = if uri == note_view::URI {
        note_view::page().map_err(internal_error)?
    } else {
        let note = match uri.strip_prefix(SCHEME) {
            Some(id) => service::read(db, &caller.actor, id).await,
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
