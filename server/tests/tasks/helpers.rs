use mydrawers::tasks::{
    Error, Result, lists,
    model::{Actor, List, Task, TaskFilter, TaskUpdate, Visibility},
    service,
};

use crate::common::family::Family;

pub async fn new_list(family: &Family, visibility: Visibility, items: &[&str]) -> List {
    let items = items.iter().map(|item| item.to_string()).collect();
    let list = lists::create(family.db(), &family.owner, "Shopping", visibility, items).await;
    list.unwrap()
}

pub fn titled(title: &str) -> TaskUpdate {
    TaskUpdate {
        title: Some(title.to_owned()),
        ..TaskUpdate::default()
    }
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
        Error::Invalid(_) => "invalid",
        Error::At { error, .. } => kind(error),
        Error::Internal(error) => panic!("{error:?}"),
    }
}
