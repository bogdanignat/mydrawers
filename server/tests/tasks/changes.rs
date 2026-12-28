use mydrawers::tasks::{
    lists,
    model::{
        Field, List, ListKind, ListUpdate, Status, TaskFilter, TaskUpdate,
        Visibility::{Private, Shared},
    },
    service,
    status::{self, Change},
};

use crate::{
    common::family::Family,
    helpers::{new_list, open, outcome, titled},
};

#[tokio::test]
async fn repeating_a_batch_adds_nothing() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Shared, &["Mere", "mere", "Șuncă"]).await;
    assert_eq!(list.open_tasks, 2);

    let batch: Vec<_> = (0..48).map(|n| titled(&format!("Item {n}"))).collect();
    // The same letter in its other encoding.
    let again = [titled(" MERE "), titled("s\u{326}uncă")];
    let batch = [&again[..], &batch].concat();
    let first = service::create(db, owner, &list.id, batch.clone()).await;
    let first = first.unwrap();
    assert_eq!(first.iter().filter(|one| one.existed).count(), 2);
    assert_eq!(first[0].task.content.title, "Mere");
    let second = service::create(db, &family.member, &list.id, batch).await;
    let second = second.unwrap();
    assert!(second.iter().all(|one| one.existed));
    let ids = |created: &[mydrawers::tasks::model::Created]| {
        let ids = created.iter().map(|one| one.task.id.clone());
        ids.collect::<Vec<_>>()
    };
    assert_eq!(ids(&first), ids(&second));
    assert_eq!(open(&family, owner, &list.id).await.unwrap().len(), 50);

    // Not the same: with a date, or after the first one is done.
    let dated = TaskUpdate {
        due_on: Some("2027-01-02".to_owned()),
        ..titled("Mere")
    };
    let created = service::create(db, owner, &list.id, vec![dated]).await;
    assert!(!created.unwrap()[0].existed);
    let done = status::change(db, owner, &ids(&first)[..1], Change::Complete).await;
    done.unwrap();
    let created = service::create(db, owner, &list.id, vec![titled("mere")]).await;
    assert!(!created.unwrap()[0].existed);
}

#[tokio::test]
async fn a_batch_is_written_whole_or_not_at_all() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &["Milk", "Bread"]).await.id;

    let mut batch: Vec<_> = (0..50).map(|n| titled(&format!("Item {n}"))).collect();
    batch[49] = titled("two\nlines");
    let refused = service::create(db, owner, &list, batch.clone()).await;
    let message = refused.unwrap_err().to_string();
    assert!(message.starts_with("tasks[49]: The title"), "{message}");
    batch[49] = titled("Item 49");
    let too_many = [&batch[..], &[titled("Item 50")]].concat();
    for size in [too_many, Vec::new()] {
        let refused = service::create(db, owner, &list, size).await;
        assert_eq!(outcome(refused), "invalid");
    }
    let tasks = open(&family, owner, &list).await.unwrap();
    assert_eq!(tasks.len(), 2);

    let mut ids: Vec<_> = tasks.into_iter().map(|task| task.id).collect();
    ids.push("missing".to_owned());
    for change in [Change::Complete, Change::Trash] {
        let refused = status::change(db, owner, &ids, change).await;
        let message = refused.unwrap_err().to_string();
        assert_eq!(message, "ids[2]: This task does not exist.");
    }
    assert_eq!(open(&family, owner, &list).await.unwrap().len(), 2);
    let items = vec!["Milk".to_owned(), String::new()];
    let refused = lists::create(db, owner, "Other", Private, ListKind::Todo, items).await;
    let message = refused.unwrap_err().to_string();
    assert!(message.starts_with("items[1]: The title"), "{message}");
    assert_eq!(lists::list(db, owner, true).await.unwrap().len(), 1);

    let all = service::create(db, owner, &list, batch).await.unwrap();
    assert_eq!(all.len(), 50);
}

#[tokio::test]
async fn an_old_version_is_refused_and_only_one_concurrent_write_wins() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Shared, &["Milk"]).await.id;
    let task = open(&family, owner, &list).await.unwrap().remove(0).id;

    let (one, other) = tokio::join!(
        service::update(db, owner, &task, 1, titled("Tea")),
        service::update(db, &family.member, &task, 1, titled("Coffee")),
    );
    let mut outcomes = [outcome(one), outcome(other)];
    outcomes.sort();
    assert_eq!(outcomes, ["conflict", "ok"]);

    let rename = |name: &str| ListUpdate {
        name: Some(name.to_owned()),
        ..ListUpdate::default()
    };
    let renamed = lists::update(db, owner, &list, 1, rename("Food")).await;
    assert_eq!(renamed.unwrap().version, 2);
    let old = lists::update(db, owner, &list, 1, rename("Lost")).await;
    assert_eq!(outcome(old), "conflict");
    let old = lists::set_visibility(db, owner, &list, 1, Private).await;
    assert_eq!(outcome(old), "conflict");
    // Changes of its tasks do not count for the list.
    let current = lists::set_visibility(db, owner, &list, 2, Private).await;
    assert_eq!(current.unwrap(), 3);
}

#[tokio::test]
async fn completing_deleting_and_restoring_can_be_repeated() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &["Milk"]).await.id;
    let ids = [open(&family, owner, &list).await.unwrap().remove(0).id];
    let mut version = 1;
    for to in [
        Change::Complete,
        Change::Reopen,
        Change::Trash,
        Change::Restore,
    ] {
        version += 1;
        for _ in 0..2 {
            let changed = status::change(db, owner, &ids, to).await.unwrap();
            assert_eq!(changed[0].version, version, "{to:?}");
        }
        if matches!(to, Change::Trash) {
            let update = service::update(db, owner, &ids[0], version, titled("Tea")).await;
            assert_eq!(outcome(update), "invalid");
            let complete = status::change(db, owner, &ids, Change::Complete).await;
            assert_eq!(outcome(complete), "invalid");
        }
    }
    let task = open(&family, owner, &list).await.unwrap().remove(0);
    assert_eq!((task.completed_at, task.deleted_at), (None, None));
}

#[tokio::test]
async fn lists_and_open_tasks_are_limited() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &["Done", "Deleted"]).await.id;
    let tasks = open(&family, owner, &list).await.unwrap();
    let ids: Vec<_> = tasks.into_iter().map(|task| task.id).collect();
    let (done, deleted) = ids.split_at(1);
    for (ids, to) in [(done, Change::Complete), (deleted, Change::Trash)] {
        status::change(db, owner, ids, to).await.unwrap();
    }
    for batch in 0..10 {
        let batch = (0..50).map(|n| titled(&format!("{batch} {n}"))).collect();
        service::create(db, owner, &list, batch).await.unwrap();
    }
    let one_more = service::create(db, owner, &list, vec![titled("More")]).await;
    assert_eq!(outcome(one_more), "invalid");
    for (ids, to) in [(done, Change::Reopen), (deleted, Change::Restore)] {
        assert_eq!(outcome(status::change(db, owner, ids, to).await), "invalid");
    }

    let archive = |archived| ListUpdate {
        archived: Some(archived),
        ..ListUpdate::default()
    };
    let archived = lists::update(db, owner, &list, 1, archive(true)).await;
    archived.unwrap();
    for _ in 0..100 {
        new_list(&family, Private, &[]).await;
    }
    let one_more = lists::create(db, owner, "More", Private, ListKind::Todo, Vec::new()).await;
    assert_eq!(outcome(one_more), "invalid");
    let back = lists::update(db, owner, &list, 2, archive(false)).await;
    assert_eq!(outcome(back), "invalid");
    // An admin would learn from this how many private lists the owner has.
    let share = "UPDATE task_lists SET visibility = 'shared' WHERE archived_at IS NOT NULL";
    family.app.execute(share).await;
    let back = lists::update(db, &family.admin, &list, 2, archive(false)).await;
    assert_eq!(outcome(back), "ok");
}

#[tokio::test]
async fn filters_and_pages_find_every_task_once() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &["a", "b", "c", "d"]).await.id;
    let titles = async |filter: TaskFilter| {
        let page = service::list(db, owner, filter, None, 100).await.unwrap();
        let titles = page.tasks.into_iter().map(|task| task.content.title);
        titles.collect::<Vec<_>>()
    };
    let mut tasks = open(&family, owner, &list).await.unwrap();
    tasks.sort_by(|one, other| one.content.title.cmp(&other.content.title));
    let ids: Vec<_> = tasks.into_iter().map(|task| task.id).collect();
    let due = TaskUpdate {
        due_on: Some("2027-05-10".to_owned()),
        assigned_to: Some(owner.user.id.clone()),
        ..TaskUpdate::default()
    };
    service::update(db, owner, &ids[0], 1, due).await.unwrap();
    for (id, to) in [(1, Change::Complete), (2, Change::Trash)] {
        status::change(db, owner, &ids[id..=id], to).await.unwrap();
    }
    for (status, expected) in [
        (Status::Open, &["a", "d"][..]),
        (Status::Done, &["b"]),
        (Status::All, &["a", "b", "d"]),
        (Status::Trashed, &["c"]),
    ] {
        let mut found = titles(TaskFilter {
            status,
            ..TaskFilter::default()
        })
        .await;
        found.sort();
        assert_eq!(found, expected, "{status:?}");
    }
    let mine = TaskFilter {
        assigned_to_me: true,
        ..TaskFilter::default()
    };
    assert_eq!(titles(mine).await, ["a"]);
    for (from, to, expected) in [
        ("2027-05-10", "2027-05-10", 1),
        ("2027-05-11", "2027-05-12", 0),
        ("2027-05-01", "2027-05-09", 0),
    ] {
        let between = TaskFilter {
            due_from: Some(from.to_owned()),
            due_to: Some(to.to_owned()),
            ..TaskFilter::default()
        };
        assert_eq!(titles(between).await.len(), expected, "{from}");
    }

    let mut seen = Vec::new();
    let mut cursor = None;
    loop {
        let filter = TaskFilter {
            status: Status::All,
            ..TaskFilter::default()
        };
        let page = service::list(db, owner, filter, cursor.as_ref(), 1).await;
        let page = page.unwrap();
        seen.extend(page.tasks.into_iter().map(|task| task.content.title));
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    seen.sort();
    assert_eq!(seen, ["a", "b", "d"]);
}

#[tokio::test]
async fn a_field_is_changed_cleared_or_left_alone() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = new_list(&family, Private, &["Milk"]).await.id;
    let id = open(&family, owner, &list).await.unwrap().remove(0).id;
    let written = TaskUpdate {
        details: Some("2 litres".to_owned()),
        assigned_to: Some(owner.user.id.clone()),
        ..TaskUpdate::default()
    };
    let task = service::update(db, owner, &id, 1, written.clone()).await;
    let task = task.unwrap();
    assert_eq!(task.content.title, "Milk");
    // The same again changes nothing.
    let same = service::update(db, owner, &id, 2, written.clone()).await;
    assert_eq!(same.unwrap().version, 2);

    let clear = vec![Field::Details, Field::Assignee];
    let both = TaskUpdate {
        clear: clear.clone(),
        ..written
    };
    let refused = service::update(db, owner, &id, 2, both).await;
    assert_eq!(outcome(refused), "invalid");
    let clear = TaskUpdate {
        clear,
        ..TaskUpdate::default()
    };
    let cleared = service::update(db, owner, &id, 2, clear).await.unwrap();
    assert_eq!(cleared.content.details, "");
    assert_eq!(cleared.content.assigned_to, None);
}

async fn found(family: &Family, id: &str) -> List {
    let all = lists::list(family.db(), &family.owner, true).await.unwrap();
    all.into_iter().find(|list| list.id == id).unwrap()
}

#[tokio::test]
async fn the_kind_of_a_list_can_be_changed() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    for kind in [ListKind::Todo, ListKind::Checklist] {
        let list = lists::create(db, owner, "New", Private, kind, Vec::new()).await;
        let list = list.unwrap();
        assert_eq!((list.kind, list.version), (kind, 1));
        assert_eq!(found(&family, &list.id).await.kind, kind);
    }

    let list = new_list(&family, Private, &["Milk"]).await.id;
    let change = |kind| ListUpdate {
        kind: Some(kind),
        ..ListUpdate::default()
    };
    let checklist = lists::update(db, owner, &list, 1, change(ListKind::Checklist)).await;
    let checklist = checklist.unwrap();
    assert_eq!(
        (checklist.kind, checklist.version),
        (ListKind::Checklist, 2)
    );
    assert_eq!(checklist.name, "Shopping");
    // The same again changes nothing.
    let same = lists::update(db, owner, &list, 2, change(ListKind::Checklist)).await;
    assert_eq!(same.unwrap().version, 2);
    let old = lists::update(db, owner, &list, 1, change(ListKind::Todo)).await;
    assert_eq!(outcome(old), "conflict");
    // Sharing writes the whole list.
    lists::set_visibility(db, owner, &list, 2, Shared)
        .await
        .unwrap();
    assert_eq!(found(&family, &list).await.kind, ListKind::Checklist);
}

#[tokio::test]
async fn a_checklist_is_done_when_all_its_items_are_checked() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let list = lists::create(
        db,
        owner,
        "Packing",
        Private,
        ListKind::Checklist,
        Vec::new(),
    );
    let list = list.await.unwrap();
    assert!(!list.is_done(), "empty");
    let list = list.id;
    let items = vec![titled("Socks"), titled("Tent")];
    let items = service::create(db, owner, &list, items).await.unwrap();
    let ids: Vec<_> = items.into_iter().map(|one| one.task.id).collect();
    let (socks, tent) = ids.split_at(1);

    for (ids, to, done) in [
        (socks, Change::Complete, false),
        (tent, Change::Complete, true),
        (tent, Change::Reopen, false),
        (tent, Change::Trash, true),
        (socks, Change::Trash, false),
        (&ids[..], Change::Restore, false),
        (&ids[..], Change::Complete, true),
    ] {
        status::change(db, owner, ids, to).await.unwrap();
        let list = found(&family, &list).await;
        let counts = (list.open_tasks, list.total_tasks);
        assert_eq!(list.is_done(), done, "{to:?}: {counts:?}");
    }
    let more = service::create(db, owner, &list, vec![titled("Map")]).await;
    more.unwrap();
    assert!(!found(&family, &list).await.is_done(), "a new item");
}

#[tokio::test]
async fn a_todo_list_is_never_done() {
    let family = Family::new().await;
    let list = new_list(&family, Private, &["Milk"]).await.id;
    let ids = [open(&family, &family.owner, &list)
        .await
        .unwrap()
        .remove(0)
        .id];
    let completed = status::change(family.db(), &family.owner, &ids, Change::Complete).await;
    completed.unwrap();
    let list = found(&family, &list).await;
    assert_eq!((list.open_tasks, list.total_tasks), (0, 1));
    assert!(!list.is_done());
}
