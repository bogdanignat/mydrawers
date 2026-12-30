//! Private drawers that their owner shares only with some members.

use mydrawers::{
    auth::{
        extract::AdminUser,
        member::{Change, change},
    },
    db,
    drawers::{
        Error,
        model::{
            Actor, DrawerUpdate,
            Visibility::{self, Private, Shared},
        },
        service,
    },
    repo::members,
};
use serde_json::json;
use sqlx::{SqlitePool, sqlite::SqliteConnectOptions};

use crate::{
    common::{
        drawers::share_with,
        family::Family,
        mcp::{Client, token},
    },
    drawer, outcome, state,
};

fn to(visibility: Option<Visibility>, member_ids: Option<Vec<String>>) -> DrawerUpdate {
    DrawerUpdate {
        visibility,
        member_ids,
        ..DrawerUpdate::default()
    }
}

/// The names of the chosen members, as the owner sees them, and the version of the drawer.
async fn members_of(family: &Family, id: &str) -> (Vec<String>, i64) {
    let drawer = service::read(family.db(), &family.owner, id).await.unwrap();
    let members = drawer.members.0.into_iter();
    (members.map(|member| member.name).collect(), drawer.version)
}

#[tokio::test]
async fn the_list_is_replaced_and_forgotten_when_everyone_sees_the_drawer() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let [ion, maria] = [&family.member, &family.admin];
    let id = drawer(&family, owner, Private).await.id;
    let sees = async |actor: &Actor| service::read(db, actor, &id).await.is_ok();

    assert_eq!(share_with(&family, &id, &[maria, ion]).await, 2);
    assert_eq!(
        members_of(&family, &id).await,
        (vec!["Ion".to_owned(), "Maria".to_owned()], 2)
    );
    let before = state(&family).await;
    // The same members in another order are not a change.
    assert_eq!(share_with(&family, &id, &[ion, maria]).await, 2);
    assert_eq!(state(&family).await, before);

    assert_eq!(share_with(&family, &id, &[ion]).await, 3);
    assert!(sees(ion).await && !sees(maria).await);
    // Without a list, it stays as it is.
    let renamed = DrawerUpdate {
        name: Some("Novels".to_owned()),
        ..DrawerUpdate::default()
    };
    assert_eq!(
        service::update(db, owner, &id, 3, renamed).await.unwrap(),
        4
    );
    assert_eq!(members_of(&family, &id).await, (vec!["Ion".to_owned()], 4));

    // Everyone, then only the owner.
    let shared = service::update(db, owner, &id, 4, to(Some(Shared), None)).await;
    assert_eq!(shared.unwrap(), 5);
    assert!(sees(ion).await && sees(maria).await);
    assert_eq!(members_of(&family, &id).await, (Vec::new(), 5));
    let private = service::update(db, owner, &id, 5, to(Some(Private), None)).await;
    assert_eq!(private.unwrap(), 6);
    assert!(!sees(ion).await && !sees(maria).await);
}

#[tokio::test]
async fn bad_lists_change_nothing() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let private = drawer(&family, owner, Private).await.id;
    share_with(&family, &private, &[member]).await;
    let shared = drawer(&family, owner, Shared).await.id;
    let [ana, ion, maria] = [owner, member, &family.admin].map(|actor| actor.user.id.clone());
    assert!(members::disable(db, &maria).await.unwrap());

    let before = state(&family).await;
    let many = (0..51).map(|number| number.to_string()).collect();
    let everyone = "already shared with everyone";
    let inactive = "an id that no active member has";
    for (id, version, visibility, ids, reason) in [
        (&private, 2, None, vec![ion.clone(), ion.clone()], "twice"),
        (&private, 2, None, vec![ion.clone(), ana], "The owner"),
        (
            &private,
            2,
            None,
            vec![ion.clone(), "x".to_owned()],
            inactive,
        ),
        (&private, 2, None, vec![ion.clone(), maria], inactive),
        (&private, 2, None, many, "at most 50"),
        (&private, 2, Some(Shared), vec![ion.clone()], everyone),
        (&shared, 1, None, vec![ion.clone()], everyone),
    ] {
        let update = DrawerUpdate {
            name: Some("Novels".to_owned()),
            ..to(visibility, Some(ids))
        };
        match service::update(db, owner, id, version, update).await {
            Err(Error::Invalid(message)) => assert!(message.contains(reason), "{message}"),
            other => panic!("{reason}: {other:?}"),
        }
    }
    let stale = service::update(db, owner, &private, 1, to(None, Some(Vec::new()))).await;
    assert_eq!(outcome(stale), "conflict");
    assert_eq!(state(&family).await, before);
}

#[tokio::test]
async fn an_old_list_does_not_bring_back_a_member_who_was_disabled() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let [ion, maria] = [&family.member, &family.admin];
    let id = drawer(&family, owner, Private).await.id;
    assert_eq!(share_with(&family, &id, &[ion, maria]).await, 2);
    let without_ion = drawer(&family, owner, Private).await.id;
    share_with(&family, &without_ion, &[maria]).await;
    let shared = drawer(&family, owner, Shared).await.id;
    let others = async || {
        let without_ion = service::read(db, owner, &without_ion).await.unwrap();
        let shared = service::read(db, owner, &shared).await.unwrap();
        format!("{without_ion:?} {shared:?}")
    };
    let before = others().await;

    let admin = AdminUser(maria.user.clone());
    let disabled = change(db, &admin, &ion.user.id, Change::Disable).await;
    disabled.unwrap().unwrap();
    assert_eq!(
        members_of(&family, &id).await,
        (vec!["Maria".to_owned()], 3)
    );
    assert_eq!(others().await, before);

    let enabled = change(db, &admin, &ion.user.id, Change::Enable).await;
    enabled.unwrap().unwrap();
    let old_list = [ion, maria].map(|member| member.user.id.clone()).to_vec();
    let stale = service::update(db, owner, &id, 2, to(None, Some(old_list))).await;
    assert_eq!(outcome(stale), "conflict");
    assert!(service::read(db, ion, &id).await.is_err());
}

#[tokio::test]
async fn an_app_finds_the_people_and_shares_the_drawer_with_them() {
    let family = Family::new().await;
    let [ana, ion, maria] = [&family.owner, &family.member, &family.admin].map(|actor| {
        let user = &actor.user;
        json!({ "id": user.id, "name": user.name })
    });
    let id = drawer(&family, &family.owner, Private).await.id;
    let client = Client::new(&family.app, &family.owner, "drawers:write").await;
    let people = client.ok("drawer_people_list", json!({})).await;
    assert_eq!(people, json!({ "people": [ana, ion, maria] }));

    let share = json!({ "drawer_id": id, "expected_version": 1, "member_ids": [ion["id"]] });
    let updated = client.ok("drawers_update", share).await;
    assert_eq!(updated, json!({ "id": id, "version": 2 }));
    let token = token(family.db(), &family.member.user.id, "drawers:read").await;
    let listed = Client::with_token(&family.app, &token);
    let listed = listed.ok("drawers_list", json!({})).await;
    let listed = &listed["drawers"][0];
    assert_eq!(listed["shared_with"], json!([ion]));
    assert_eq!(listed["visibility"], "private");
    assert_eq!(listed["owned_by_you"], false);

    let empty = json!({ "drawer_id": id, "expected_version": 2, "member_ids": [] });
    client.ok("drawers_update", empty).await;
    let read = client.ok("drawers_read", json!({ "drawer_id": id })).await;
    assert_eq!(read["shared_with"], json!([]));
}

#[tokio::test]
async fn members_are_added_to_a_database_that_has_drawers() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.db");
    let options = SqliteConnectOptions::new().filename(&path);
    let old = SqlitePool::connect_with(options.create_if_missing(true)).await;
    let old = old.unwrap();
    sqlx::migrate!().run_to(9, &old).await.unwrap();
    let data = "INSERT INTO users (id, email, name, role, created_at)
            VALUES ('ana', 'ana@example.com', 'Ana', 'admin', 0),
                   ('ion', 'ion@example.com', 'Ion', 'member', 0);
        INSERT INTO drawers (id, owner_id, name, visibility, view_spec, version, last_actor_type,
                             last_actor_id, last_actor_label, created_at, updated_at)
            VALUES ('books', 'ana', 'Books', 'private', '{}', 1, 'user', 'ana', 'Ana', 0, 0)";
    sqlx::raw_sql(data).execute(&old).await.unwrap();
    old.close().await;

    let new = db::open(&path).await.unwrap();
    let count = async |sql: &'static str| {
        let count = sqlx::query_scalar::<_, i64>(sql).fetch_one(&new).await;
        count.unwrap()
    };
    let kept = "SELECT COUNT(*) FROM drawers WHERE name = 'Books' AND visibility = 'private'";
    assert_eq!(count(kept).await, 1);
    let chosen = "SELECT COUNT(*) FROM drawer_members";
    assert_eq!(count(chosen).await, 0);
    let choose = "INSERT INTO drawer_members VALUES ('books', 'ion')";
    sqlx::query(choose).execute(&new).await.unwrap();
    let delete = "DELETE FROM drawers";
    sqlx::query(delete).execute(&new).await.unwrap();
    assert_eq!(count(chosen).await, 0);
}
