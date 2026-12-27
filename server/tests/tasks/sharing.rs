use mydrawers::{
    repo::members,
    tasks::{
        lists,
        model::{
            TaskUpdate,
            Visibility::{Private, Shared},
        },
        service,
        status::{self, Change},
    },
};

use crate::{
    common::family::Family,
    helpers::{new_list, open, outcome, titled},
};

fn assigned(title: &str, user_id: &str) -> TaskUpdate {
    TaskUpdate {
        assigned_to: Some(user_id.to_owned()),
        ..titled(title)
    }
}

#[tokio::test]
async fn two_users_work_on_the_same_shared_list() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let list = new_list(&family, Shared, &["Milk"]).await.id;
    let new = vec![assigned("Bread", &owner.user.id)];
    service::create(db, member, &list, new).await.unwrap();

    let tasks = open(&family, owner, &list).await.unwrap();
    let bread = tasks.iter().find(|task| task.content.title == "Bread");
    let bread = bread.unwrap();
    assert_eq!(bread.last_actor_name, "Ion");
    assert_eq!(bread.assignee_name.as_deref(), Some("Ana"));

    // Being assigned to someone does not stop the others.
    let ids = [bread.id.clone()];
    let done = status::change(db, member, &ids, Change::Complete).await;
    let done = done.unwrap().remove(0);
    assert_eq!(done.completed_by_name.as_deref(), Some("Ion"));
    assert_eq!(open(&family, owner, &list).await.unwrap().len(), 1);
}

#[tokio::test]
async fn making_a_list_private_takes_it_and_its_tasks_from_the_others() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let list = new_list(&family, Shared, &[]).await;
    let new = vec![
        assigned("Open", &member.user.id),
        assigned("Done", &member.user.id),
        assigned("Deleted", &family.admin.user.id),
        assigned("Mine", &owner.user.id),
    ];
    let created = service::create(db, owner, &list.id, new).await.unwrap();
    let ids: Vec<_> = created.into_iter().map(|one| one.task.id).collect();
    for (id, change) in [(1, Change::Complete), (2, Change::Trash)] {
        let changed = status::change(db, owner, &ids[id..=id], change).await;
        changed.unwrap();
    }

    // Also when an admin does it, who then no longer sees the list.
    let version = lists::set_visibility(db, &family.admin, &list.id, 1, Private).await;
    assert_eq!(version.unwrap(), 2);
    for actor in [member, &family.admin] {
        assert!(lists::list(db, actor, true).await.unwrap().is_empty());
        let all = service::list(db, actor, Default::default(), None, 100).await;
        assert!(all.unwrap().tasks.is_empty());
        let change = status::change(db, actor, &ids[..1], Change::Complete).await;
        assert_eq!(outcome(change), "not found");
    }
    let sql = "SELECT title, assigned_to, version FROM tasks ORDER BY id";
    let left: Vec<(String, Option<String>, i64)> = sqlx::query_as(sql).fetch_all(db).await.unwrap();
    let mine = Some(owner.user.id.clone());
    assert_eq!(
        left,
        [
            ("Open".to_owned(), None, 2),
            ("Done".to_owned(), None, 3),
            ("Deleted".to_owned(), None, 3),
            ("Mine".to_owned(), mine, 1),
        ]
    );
}

#[tokio::test]
async fn only_active_members_who_see_the_list_can_be_assigned() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let shared = new_list(&family, Shared, &["Milk"]).await.id;
    let private = new_list(&family, Private, &["Milk"]).await.id;
    members::disable(db, &family.admin.user.id).await.unwrap();

    for (list, user_id, expected) in [
        (&shared, &family.member.user.id, "ok"),
        (&shared, &family.admin.user.id, "cannot be assigned"),
        (&shared, &"nobody".to_owned(), "cannot be assigned"),
        (&private, &owner.user.id, "ok"),
        (&private, &family.member.user.id, "cannot be assigned"),
    ] {
        let task = open(&family, owner, list).await.unwrap().remove(0);
        let update = assigned("Milk", user_id);
        let new = vec![update.clone()];
        let updated = service::update(db, owner, &task.id, task.version, update).await;
        assert_eq!(outcome(updated), expected);
        let created = service::create(db, owner, list, new).await;
        assert_eq!(outcome(created), expected);
    }
}
