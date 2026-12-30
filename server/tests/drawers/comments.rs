use mydrawers::{
    drawers::{
        comments, items,
        model::{
            Actor, Comment, CommentPage,
            Visibility::{Private, Shared},
        },
        trash,
    },
    notes::cursor::Cursor,
};

use crate::{
    add,
    common::{
        drawers::share_with,
        family::{Family, through_mcp},
    },
    drawer, outcome, state, titled,
};

/// A shared drawer of the owner, with one item.
async fn place(family: &Family) -> (String, String) {
    let drawer = drawer(family, &family.owner, Shared).await.id;
    let item = add(family, &family.owner, &drawer, titled("Ion")).await.id;
    (drawer, item)
}

async fn say(family: &Family, actor: &Actor, (drawer, item): (&str, &str), text: &str) -> Comment {
    let added = comments::add(family.db(), actor, drawer, item, text).await;
    added.unwrap()
}

async fn page(
    family: &Family,
    actor: &Actor,
    (drawer, item): (&str, &str),
    cursor: Option<&Cursor>,
    limit: Option<u32>,
) -> CommentPage {
    let listed = comments::list(family.db(), actor, drawer, item, cursor, limit).await;
    listed.unwrap()
}

#[tokio::test]
async fn only_the_author_and_the_owner_of_the_drawer_delete_a_comment() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let (member, admin) = (&family.member, &family.admin);
    // Both apps have the same name.
    let (app, app_of_admin) = (&through_mcp(member), &through_mcp(admin));
    let other_app = &Actor {
        label: "Helper".to_owned(),
        ..app.clone()
    };
    let (drawer, item) = place(&family).await;
    let ids = (&*drawer, &*item);
    for (author, actor, expected) in [
        (member, member, "ok"),
        (app, member, "ok"),
        (member, app, "ok"),
        (app, other_app, "ok"),
        (member, owner, "ok"),
        (admin, admin, "ok"),
        (owner, member, "forbidden"),
        (member, admin, "forbidden"),
        (app, app_of_admin, "forbidden"),
    ] {
        let cell = format!("{actor:?} on a comment of {author:?}");
        let id = say(&family, author, ids, "Read it").await.id;
        let listed = page(&family, actor, ids, None, Some(1)).await;
        assert_eq!(listed.comments[0].id, id);
        assert_eq!(listed.comments[0].can_delete, expected == "ok", "{cell}");
        let before = state(&family).await;
        let deleted = comments::delete(db, actor, &drawer, &item, &id).await;
        assert_eq!(outcome(deleted), expected, "{cell}");
        assert_eq!(state(&family).await != before, expected == "ok", "{cell}");
    }

    share_with(&family, &drawer, &[member]).await;
    let id = say(&family, member, ids, "Bye").await.id;
    share_with(&family, &drawer, &[]).await;
    let before = state(&family).await;
    for former in [member, app] {
        let refused = comments::delete(db, former, &drawer, &item, &id).await;
        assert_eq!(outcome(refused), "not found");
    }
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn a_comment_exists_only_on_its_active_item() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let (drawer_id, item) = place(&family).await;
    let private = drawer(&family, owner, Private).await.id;
    let other_item = add(&family, owner, &private, titled("Emma")).await.id;
    let neighbour = add(&family, owner, &drawer_id, titled("Emma")).await.id;
    let id = say(&family, owner, (&drawer_id, &item), "Read it").await.id;
    let before = state(&family).await;
    for (drawer, item) in [
        (&drawer_id, &neighbour),
        (&drawer_id, &other_item),
        (&private, &item),
        (&private, &other_item),
    ] {
        let refused = comments::delete(db, owner, drawer, item, &id).await;
        assert_eq!(outcome(refused), "not found");
    }
    for (drawer, item) in [(&drawer_id, &other_item), (&private, &item)] {
        let refused = comments::add(db, owner, drawer, item, "x").await;
        assert_eq!(outcome(refused), "not found");
        let refused = comments::list(db, owner, drawer, item, None, None).await;
        assert_eq!(outcome(refused), "not found");
    }
    assert_eq!(state(&family).await, before);

    trash::put_item(db, owner, &item).await.unwrap();
    let refused = comments::delete(db, owner, &drawer_id, &item, &id).await;
    assert_eq!(outcome(refused), "not found");
    let restored = trash::restore_item(db, owner, &drawer_id, &item).await;
    restored.unwrap();
    let back = page(&family, owner, (&drawer_id, &item), None, None).await;
    assert_eq!((&back.comments[0].id, back.total), (&id, 1));
}

#[tokio::test]
async fn a_comment_does_not_change_its_item() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let (drawer, item) = place(&family).await;
    // Not the second in which the comment is added.
    let long_ago = "UPDATE drawer_items SET updated_at = 1";
    family.app.execute(long_ago).await;
    let before = items::read(db, owner, &item).await.unwrap();
    let comment = say(&family, &family.member, (&drawer, &item), "Read it").await;
    let after = items::read(db, owner, &item).await.unwrap();
    assert_eq!(format!("{after:?}"), format!("{before:?}"));
    let deleted = comments::delete(db, owner, &drawer, &item, &comment.id).await;
    deleted.unwrap();
    let after = items::read(db, owner, &item).await.unwrap();
    assert_eq!(format!("{after:?}"), format!("{before:?}"));
}

#[tokio::test]
async fn comments_have_limits() {
    let family = Family::new().await;
    let (db, member) = (family.db(), &family.member);
    let (drawer, item) = place(&family).await;
    let ids = (&*drawer, &*item);
    let before = state(&family).await;
    for bad in ["", " \r\n ", &"ș".repeat(4001)] {
        let refused = comments::add(db, member, &drawer, &item, bad).await;
        assert_eq!(outcome(refused), "invalid");
    }
    assert_eq!(state(&family).await, before);
    let longest = format!(" {}ț\n", "ș\r\n".repeat(1999) + "ș");
    let added = say(&family, member, ids, &longest).await;
    assert_eq!(added.text, "ș\n".repeat(1999) + "șț");
    assert_eq!(added.text.chars().count(), 4000);

    // With the one above, 200.
    let more = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 199)
        INSERT INTO drawer_comments
            (id, item_id, actor_type, actor_id, actor_label, text, created_at)
        SELECT 'comment-' || i, item_id, actor_type, actor_id, actor_label, 'x', 1
        FROM drawer_comments, n";
    family.app.execute(more).await;
    let before = state(&family).await;
    let refused = comments::add(db, member, &drawer, &item, "x").await;
    assert_eq!(outcome(refused), "invalid");
    assert_eq!(state(&family).await, before);
    for (limit, count) in [(None, 20), (Some(0), 1), (Some(1000), 50)] {
        let page = page(&family, member, ids, None, limit).await;
        assert_eq!((page.comments.len(), page.total), (count, 200));
        assert!(page.next.is_some());
    }
    let deleted = comments::delete(db, member, &drawer, &item, &added.id).await;
    deleted.unwrap();
    say(&family, member, ids, "x").await;
}

#[tokio::test]
async fn comments_of_the_same_second_are_listed_once() {
    let family = Family::new().await;
    let (drawer, item) = place(&family).await;
    let ids = (&*drawer, &*item);
    let mut expected = Vec::new();
    for _ in 0..5 {
        expected.push(say(&family, &family.member, ids, "x").await.id);
    }
    expected.reverse();
    let same_second = "UPDATE drawer_comments SET created_at = 1";
    family.app.execute(same_second).await;

    let (mut found, mut cursor) = (Vec::new(), None);
    for size in [2, 2, 1] {
        let page = page(&family, &family.member, ids, cursor.as_ref(), Some(2)).await;
        assert_eq!(page.comments.len(), size);
        found.extend(page.comments.into_iter().map(|comment| comment.id));
        cursor = page.next;
    }
    assert_eq!((found, cursor), (expected, None));
}
