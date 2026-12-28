use chrono::Weekday;
use mydrawers::tasks::{
    Error, Result, lists,
    model::{
        Actor, Every, List, ListKind, Occurrence, Repeat, State, Task, TaskFilter, TaskUpdate,
        Visibility,
    },
    occurrences, service,
};

use crate::common::family::Family;

pub async fn new_list(family: &Family, visibility: Visibility, items: &[&str]) -> List {
    let items = items.iter().map(|item| item.to_string()).collect();
    let (db, owner) = (family.db(), &family.owner);
    let list = lists::create(db, owner, "Shopping", visibility, ListKind::Todo, items).await;
    list.unwrap()
}

pub fn titled(title: &str) -> TaskUpdate {
    TaskUpdate {
        title: Some(title.to_owned()),
        ..TaskUpdate::default()
    }
}

pub fn dated(title: &str, day: &str, time: Option<&str>) -> TaskUpdate {
    TaskUpdate {
        due_on: Some(day.to_owned()),
        due_time: time.map(str::to_owned),
        ..titled(title)
    }
}

pub fn weekly(weekdays: &[Weekday], until: Option<&str>) -> Option<Repeat> {
    Some(Repeat {
        every: Every::Weekly,
        weekdays: Some(weekdays.iter().copied().collect()),
        until: until.map(str::to_owned),
    })
}

pub fn daily() -> Option<Repeat> {
    Some(Repeat {
        every: Every::Daily,
        weekdays: None,
        until: None,
    })
}

pub fn assigned(new: TaskUpdate, actor: &Actor) -> TaskUpdate {
    TaskUpdate {
        assigned_to: Some(actor.user.id.clone()),
        ..new
    }
}

/// Adds one task and returns its id.
pub async fn add(family: &Family, actor: &Actor, list_id: &str, new: TaskUpdate) -> String {
    let created = service::create(family.db(), actor, list_id, vec![new]).await;
    created.unwrap().remove(0).task.id
}

pub async fn mark(
    family: &Family,
    actor: &Actor,
    task_id: &str,
    day: &str,
    state: State,
) -> Result<()> {
    let one = Occurrence {
        task_id: task_id.to_owned(),
        occurs_on: day.to_owned(),
    };
    let marked = occurrences::mark(family.db(), actor, &[one], state).await;
    marked.map(drop)
}

/// The open tasks of a list, the last changed first.
pub async fn open(family: &Family, actor: &Actor, list_id: &str) -> Result<Vec<Task>> {
    let filter = TaskFilter {
        list_id: Some(list_id.to_owned()),
        ..TaskFilter::default()
    };
    let page = service::list(family.db(), actor, filter, None, 100).await;
    page.map(|page| page.tasks)
}

pub fn outcome<T>(result: Result<T>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(error) => kind(&error),
    }
}

fn kind(error: &Error) -> &'static str {
    match error {
        Error::ListNotFound | Error::TaskNotFound => "not found",
        Error::Forbidden => "forbidden",
        Error::Conflict { .. } => "conflict",
        Error::NoTimezone => "no time zone",
        Error::CannotBeAssigned => "cannot be assigned",
        Error::Repeats => "repeats",
        Error::Invalid(_) => "invalid",
        Error::At { error, .. } => kind(error),
        Error::Internal(error) => panic!("{error:?}"),
    }
}
