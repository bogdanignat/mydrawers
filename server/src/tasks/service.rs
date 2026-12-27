//! Creating, reading and changing tasks. Every change raises the task's version.

use std::collections::HashMap;

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result, access,
    content::apply,
    input,
    model::{Actor, Content, Created, List, Task, TaskFilter, TaskPage, TaskUpdate},
    repository::{changes, tasks},
    schedule,
};
use crate::{actor::fold, db::begin_write, notes::cursor::Cursor};

const MAX_PAGE: u32 = 100;
const MAX_OPEN: i64 = 500;

/// All or none. A task without a date that is already open in the list is not added again, so
/// repeating a call does not double a shopping list.
pub async fn create(
    db: &SqlitePool,
    actor: &Actor,
    list_id: &str,
    new: Vec<TaskUpdate>,
) -> Result<Vec<Created>> {
    let mut tx = begin_write(db).await?;
    let list = access::find_active_list(&mut *tx, actor, list_id).await?;
    let created = add(&mut tx, actor, &list, new, "tasks").await?;
    tx.commit().await?;
    Ok(created)
}

/// `place` names the batch in errors.
pub(super) async fn add(
    tx: &mut SqliteConnection,
    actor: &Actor,
    list: &List,
    new: Vec<TaskUpdate>,
    place: &'static str,
) -> Result<Vec<Created>> {
    input::check_batch(new.len())?;
    let undated = tasks::open_undated(&mut *tx, &list.id).await?;
    let mut undated: HashMap<_, _> = undated
        .into_iter()
        .map(|(id, title)| (fold(&title), id))
        .collect();
    let mut created = Vec::with_capacity(new.len());
    for (index, new) in new.iter().enumerate() {
        let content = apply(&mut *tx, actor, list, &Content::default(), new).await;
        let content = content.map_err(|error| error.at(place, index))?;
        let key = content
            .schedule
            .due_on
            .is_none()
            .then(|| fold(&content.title));
        let existing = key.as_ref().and_then(|key| undated.get(key).cloned());
        let existed = existing.is_some();
        let id = match existing {
            Some(id) => id,
            None => changes::insert(&mut *tx, actor, &list.id, &content).await?,
        };
        let task = access::find_task(&mut *tx, actor, &id).await?;
        created.push(Created { task, existed });
        if let Some(key) = key {
            undated.insert(key, id);
        }
    }
    check_limit(tx, &list.id).await?;
    Ok(created)
}

/// The last changed first, at most `MAX_PAGE` on a page.
pub async fn list(
    db: &SqlitePool,
    actor: &Actor,
    filter: TaskFilter,
    cursor: Option<&Cursor>,
    limit: u32,
) -> Result<TaskPage> {
    for day in [&filter.due_from, &filter.due_to].into_iter().flatten() {
        schedule::date(day)?;
    }
    let limit = limit.clamp(1, MAX_PAGE);
    // One transaction, so the list cannot become private between the two queries.
    let mut tx = db.begin().await?;
    if let Some(list_id) = &filter.list_id {
        access::find_list(&mut *tx, actor, list_id).await?;
    }
    // One more than asked for, to know if there is another page.
    let mut tasks = tasks::page(&mut *tx, &actor.user.id, &filter, cursor, limit + 1).await?;
    let more = tasks.len() > limit as usize;
    tasks.truncate(limit as usize);
    let next = tasks.last().filter(|_| more).map(|last| Cursor {
        updated_at: last.updated_at,
        id: last.id.clone(),
    });
    Ok(TaskPage { tasks, next })
}

/// Refused if the task is no longer at `expected_version`.
pub async fn update(
    db: &SqlitePool,
    actor: &Actor,
    id: &str,
    expected_version: i64,
    update: TaskUpdate,
) -> Result<Task> {
    let mut tx = begin_write(db).await?;
    let task = access::find_task(&mut *tx, actor, id).await?;
    if task.deleted_at.is_some() {
        return Err(DELETED);
    }
    access::check_version("task", task.version, expected_version)?;
    let list = access::find_list(&mut *tx, actor, &task.list_id).await?;
    let content = apply(&mut tx, actor, &list, &task.content, &update).await?;
    if content == task.content {
        return Ok(task);
    }
    changes::set_content(&mut *tx, id, &content).await?;
    changes::bump_version(&mut *tx, id, actor).await?;
    let task = access::find_task(&mut *tx, actor, id).await?;
    tx.commit().await?;
    Ok(task)
}

pub(super) const DELETED: Error =
    Error::Invalid("This task is deleted. It can be changed only after it is restored.");

/// Call it after the changes that add open tasks.
pub(super) async fn check_limit(tx: &mut SqliteConnection, list_id: &str) -> Result<()> {
    match tasks::count_open(tx, list_id).await? {
        ..=MAX_OPEN => Ok(()),
        _ => Err(Error::Invalid("A list can have at most 500 open tasks.")),
    }
}
