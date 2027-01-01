//! Notes as `note://{id}` resources, next to the pages that show notes and charts in a chat. Each needs
//! the right to read its module. The skill, which is found with `skills/list`, needs what the memory needs.

use rmcp::{
    ErrorData,
    model::{
        CacheScope, ListResourceTemplatesResult, ListResourcesResult, ReadResourceResponse,
        ReadResourceResult, Resource, ResourceContents, ResourceTemplate,
    },
};
use sqlx::SqlitePool;

use super::{caller::Caller, chart_view, internal_error, note_view, skill};
use crate::{
    actor::name_without_email,
    auth::scopes::Access,
    config::Module,
    notes::{Error, model::NoteFilter, service},
};

const SCHEME: &str = "note://";
const MIME_TYPE: &str = "text/markdown";
const LISTED: u32 = 20;

/// Of the notes, only the last changed; the tools find the others.
pub async fn list(db: &SqlitePool, caller: &Caller) -> Result<ListResourcesResult, ErrorData> {
    let mut resources = Vec::new();
    if caller.may(Module::Notes, Access::Read) {
        let page = service::list(db, &caller.actor, NoteFilter::default(), None, LISTED).await;
        let notes = page.map_err(protocol_error)?.notes.into_iter();
        resources.extend(notes.map(|note| {
            Resource::new(format!("{SCHEME}{}", note.id), note.title)
                .with_description(format!("Note of {}", name_without_email(&note.owner_name)))
                .with_mime_type(MIME_TYPE)
        }));
        resources.push(note_view::resource());
    }
    if caller.may(Module::Drawers, Access::Read) {
        resources.push(chart_view::resource());
    }
    let list = ListResourcesResult::with_all_items(resources);
    Ok(list.with_cache_scope(CacheScope::Private))
}

pub fn templates(caller: &Caller) -> ListResourceTemplatesResult {
    let note = ResourceTemplate::new(format!("{SCHEME}{{id}}"), "note")
        .with_title("Note")
        .with_description("The Markdown text of a note, by its id")
        .with_mime_type(MIME_TYPE);
    let templates = match caller.may(Module::Notes, Access::Read) {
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
    if uri == skill::URI {
        return Ok(answer(skill::read(caller)?));
    }
    let module = match uri.as_str() {
        chart_view::URI => Module::Drawers,
        _ => Module::Notes,
    };
    if !caller.may(module, Access::Read) {
        let refusal = caller.refusal(module);
        return Err(ErrorData::resource_not_found(refusal, None));
    }
    let contents = match uri.as_str() {
        chart_view::URI => chart_view::page().map_err(internal_error)?,
        note_view::URI => note_view::page().map_err(internal_error)?,
        _ => {
            let note = match uri.strip_prefix(SCHEME) {
                Some(id) => service::read(db, &caller.actor, id).await,
                None => Err(Error::NotFound),
            };
            let note = note.map_err(protocol_error)?;
            ResourceContents::text(note.content_md, uri).with_mime_type(MIME_TYPE)
        }
    };
    Ok(answer(contents))
}

fn answer(contents: ResourceContents) -> ReadResourceResponse {
    let result = ReadResourceResult::new(vec![contents]);
    result.with_cache_scope(CacheScope::Private).into()
}

fn protocol_error(error: Error) -> ErrorData {
    match error {
        Error::NotFound => ErrorData::resource_not_found("This note does not exist.", None),
        // Its own message hides the cause, which the log needs.
        Error::Internal(details) => internal_error(details),
        error => internal_error(error),
    }
}
