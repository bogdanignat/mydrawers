//! Marking single days of repeating tasks, many at once. There is no expected version: of two marks
//! of the same day the last one wins, on purpose. The task's own version stays as it is.

use sqlx::{SqliteConnection, SqlitePool};

use super::{
    Error, Result, access,
    inbox::events,
    input,
    model::{Actor, Occurrence, State, Task},
    repository::occurrences,
    schedule::{date, parse_date},
    service::DELETED,
};
use crate::actor::begin_write;

/// All or none. Returns the task of each occurrence.
pub async fn mark(
    db: &SqlitePool,
    actor: &Actor,
    all: &[Occurrence],
    state: State,
) -> Result<Vec<Task>> {
    input::check_batch(all.len())?;
    let (mut tx, actor) = begin_write(db, actor).await?;
    let mut tasks = Vec::with_capacity(all.len());
    for (index, one) in all.iter().enumerate() {
        let task = mark_one(&mut tx, &actor, one, state).await;
        tasks.push(task.map_err(|error| error.at("occurrences", index))?);
    }
    tx.commit().await?;
    Ok(tasks)
}

async fn mark_one(
    tx: &mut SqliteConnection,
    actor: &Actor,
    one: &Occurrence,
    state: State,
) -> Result<Task> {
    let task = access::find_task(&mut *tx, actor, &one.task_id).await?;
    if task.deleted_at.is_some() {
        return Err(DELETED);
    }
    let schedule = &task.content.schedule;
    if schedule.repeat.is_none() {
        return Err(Error::Invalid(
            "This task does not repeat, so it is marked as a whole.",
        ));
    }
    let occurs_on = date(&one.occurs_on)?;
    if !parse_date(&occurs_on).is_some_and(|day| schedule.comes_on(day)) {
        return Err(Error::Invalid("The task does not come on this day."));
    }
    match state {
        State::Open => occurrences::delete(tx, &task.id, &occurs_on).await?,
        State::Done | State::Skipped => {
            occurrences::save(&mut *tx, &task.id, &occurs_on, state, &actor.user.id).await?;
            events::day_closed(tx, &task.id, &occurs_on).await?;
        }
    }
    Ok(task)
}
