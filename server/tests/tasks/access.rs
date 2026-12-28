use mydrawers::tasks::{
    Error, Result, lists,
    model::{
        Actor, ListKind, ListUpdate,
        Visibility::{Private, Shared},
    },
    service,
    status::{self, Change},
};

use crate::{
    common::family::Family,
    helpers::{new_list, open, outcome, titled},
};

const OK: &str = "ok";
const NO: &str = "forbidden";
const NONE: &str = "not found";

/// The owner on a shared and a private list, then the member and the admin on a shared list, then
/// both of them on a private list.
const RULES: &[(&str, [&str; 6])] = &[
    ("see the list", [OK, OK, OK, OK, NONE, NONE]),
    ("rename", [OK, OK, NO, NO, NONE, NONE]),
    ("change the kind", [OK, OK, NO, NO, NONE, NONE]),
    ("share", [OK, OK, NO, NO, NONE, NONE]),
    ("unshare", [OK, OK, NO, OK, NONE, NONE]),
    ("archive", [OK, OK, NO, OK, NONE, NONE]),
    ("unarchive", [OK, OK, NO, OK, NONE, NONE]),
    ("see the tasks", [OK, OK, OK, OK, NONE, NONE]),
    ("add", [OK, OK, OK, OK, NONE, NONE]),
    ("update", [OK, OK, OK, OK, NONE, NONE]),
    ("complete", [OK, OK, OK, OK, NONE, NONE]),
    ("reopen", [OK, OK, OK, OK, NONE, NONE]),
    ("trash", [OK, OK, OK, OK, NONE, NONE]),
    ("restore", [OK, OK, OK, OK, NONE, NONE]),
];

/// `stale` sends wrong versions.
pub async fn attempt(
    family: &Family,
    actor: &Actor,
    operation: &str,
    (list, task): (&str, &str),
    stale: bool,
) -> Result<()> {
    let db = family.db();
    let (list_version, task_version) = match stale {
        true => (99, 99),
        false => versions(family, list, task).await,
    };
    let task_id = task.to_owned();
    let set = |change| status::change(db, actor, std::slice::from_ref(&task_id), change);
    let update = |update| lists::update(db, actor, list, list_version, update);
    let archive = |archived| ListUpdate {
        archived: Some(archived),
        ..ListUpdate::default()
    };
    match operation {
        "see the list" => {
            let mut all = lists::list(db, actor, true).await?.into_iter();
            let found = all.any(|one| one.id == list);
            found.then_some(()).ok_or(Error::ListNotFound)
        }
        "rename" => {
            let name = Some("New".to_owned());
            let rename = ListUpdate {
                name,
                ..ListUpdate::default()
            };
            update(rename).await.map(drop)
        }
        "change the kind" => {
            let kind = Some(ListKind::Checklist);
            let change = ListUpdate {
                kind,
                ..ListUpdate::default()
            };
            update(change).await.map(drop)
        }
        "share" => lists::set_visibility(db, actor, list, list_version, Shared)
            .await
            .map(drop),
        "unshare" => lists::set_visibility(db, actor, list, list_version, Private)
            .await
            .map(drop),
        "archive" => update(archive(true)).await.map(drop),
        "unarchive" => update(archive(false)).await.map(drop),
        "see the tasks" => open(family, actor, list).await.map(drop),
        "add" => service::create(db, actor, list, vec![titled("Bread")])
            .await
            .map(drop),
        "update" => service::update(db, actor, task, task_version, titled("Tea"))
            .await
            .map(drop),
        "complete" => set(Change::Complete).await.map(drop),
        "reopen" => set(Change::Reopen).await.map(drop),
        "trash" => set(Change::Trash).await.map(drop),
        "restore" => set(Change::Restore).await.map(drop),
        _ => unreachable!("{operation}"),
    }
}

async fn versions(family: &Family, list: &str, task: &str) -> (i64, i64) {
    let sql = "SELECT task_lists.version, tasks.version FROM task_lists, tasks
        WHERE task_lists.id = ? AND tasks.id = ?";
    let query = sqlx::query_as(sql).bind(list).bind(task);
    query.fetch_one(family.db()).await.unwrap()
}

/// Everything that an operation could change.
pub async fn state(family: &Family) -> String {
    let sql = "SELECT concat(
        (SELECT group_concat(concat_ws('|', id, name, kind, visibility, version, archived_at))
         FROM task_lists),
        (SELECT group_concat(concat_ws('|', id, title, version, completed_at, deleted_at))
         FROM tasks))";
    let query = sqlx::query_scalar(sql);
    query.fetch_one(family.db()).await.unwrap()
}

#[tokio::test]
async fn every_operation_follows_the_access_rules() {
    let family = Family::new().await;
    let (owner, member, admin) = (&family.owner, &family.member, &family.admin);
    let columns = [
        (owner, Shared),
        (owner, Private),
        (member, Shared),
        (admin, Shared),
        (member, Private),
        (admin, Private),
    ];
    for (operation, expected) in RULES {
        for ((actor, visibility), expected) in columns.iter().zip(expected) {
            let list = new_list(&family, *visibility, &["Milk"]).await.id;
            let task = open(&family, owner, &list).await.unwrap().remove(0).id;
            let ids = (list.as_str(), task.as_str());
            let before = match *operation {
                "reopen" => Some("complete"),
                "restore" => Some("trash"),
                "unarchive" => Some("archive"),
                _ => None,
            };
            if let Some(before) = before {
                let prepared = attempt(&family, owner, before, ids, false).await;
                prepared.unwrap();
            }

            let cell = format!("{operation}: {} on a {visibility:?} list", actor.label);
            let old = state(&family).await;
            if *expected == NONE {
                // A wrong version must not reveal that the list or the task exists.
                let stale = attempt(&family, actor, operation, ids, true).await;
                assert_eq!(outcome(stale), NONE, "{cell}");
            }
            let result = attempt(&family, actor, operation, ids, false).await;
            assert_eq!(outcome(result), *expected, "{cell}");
            if *expected != OK {
                assert_eq!(state(&family).await, old, "{cell}");
            }
        }
    }
}

#[tokio::test]
async fn an_archived_list_is_hidden_and_its_tasks_stay_as_they_are() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Shared, &["Milk"]).await.id;
    let task = open(&family, owner, &list).await.unwrap().remove(0).id;
    let ids = (list.as_str(), task.as_str());
    attempt(&family, owner, "archive", ids, false)
        .await
        .unwrap();

    assert!(lists::list(db, owner, false).await.unwrap().is_empty());
    let all = service::list(db, owner, Default::default(), None, 100).await;
    assert!(all.unwrap().tasks.is_empty());
    assert_eq!(open(&family, owner, &list).await.unwrap().len(), 1);
    for operation in ["add", "update", "complete", "reopen", "trash", "restore"] {
        let refused = attempt(&family, owner, operation, ids, false).await;
        let message = refused.unwrap_err().to_string();
        assert!(message.contains("is archived"), "{operation}: {message}");
    }
    attempt(&family, owner, "unarchive", ids, false)
        .await
        .unwrap();
    attempt(&family, owner, "update", ids, false).await.unwrap();
}
