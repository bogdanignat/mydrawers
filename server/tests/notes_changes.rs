mod common;

use common::family::{Family, new_note, outcome, through_mcp, whole};
use mydrawers::notes::{
    Error, Result,
    model::{Actor, ActorKind, ContentUpdate, Note, NoteUpdate, Visibility::*},
    revisions, service, trash,
};

const LIMIT: usize = 256 * 1024;

async fn replace(family: &Family, note: &Note, old: &str, new: &str) -> Result<Note> {
    let update = NoteUpdate {
        content: Some(ContentUpdate::Replace {
            old_text: old.to_owned(),
            new_text: new.to_owned(),
        }),
        ..NoteUpdate::default()
    };
    let (id, version) = (&note.info.id, note.info.version);
    service::update(family.db(), &family.owner, id, version, update).await
}

#[tokio::test]
async fn of_two_concurrent_updates_exactly_one_wins() {
    let family = Family::new().await;
    let id = family.note("Note", "text", Shared).await.info.id;
    let update = |actor, content| service::update(family.db(), actor, &id, 1, whole(content));
    let (first, second) = tokio::join!(
        update(&family.owner, "from the owner"),
        update(&family.member, "from the member")
    );
    let (winner, loser) = match first {
        Ok(note) => (note, second),
        Err(_) => (second.unwrap(), first),
    };
    assert!(matches!(loser, Err(Error::Conflict { current_version: 2 })));
    let note = service::read(family.db(), &family.owner, &id)
        .await
        .unwrap();
    assert_eq!(note.info.version, 2);
    assert_eq!(note.content_md, winner.content_md);
    assert_eq!(note.info.last_actor, winner.info.last_actor);
}

#[tokio::test]
async fn concurrent_appends_are_all_kept() {
    let family = Family::new().await;
    let id = family.note("List", "", Shared).await.info.id;
    let mut appends = tokio::task::JoinSet::new();
    for number in 0..20 {
        let actor = match number % 2 {
            0 => family.owner.clone(),
            _ => family.member.clone(),
        };
        let (db, id) = (family.db().clone(), id.clone());
        appends.spawn(async move {
            let line = format!("- {number}");
            service::append(&db, &actor, &id, &line).await.unwrap();
        });
    }
    appends.join_all().await;

    let note = service::read(family.db(), &family.owner, &id)
        .await
        .unwrap();
    assert_eq!(note.info.version, 21);
    let mut lines: Vec<_> = note.content_md.lines().collect();
    lines.sort();
    let mut expected: Vec<_> = (0..20).map(|number| format!("- {number}")).collect();
    expected.sort();
    assert_eq!(lines, expected);
}

#[tokio::test]
async fn changes_record_their_actor_and_only_real_ones_count() {
    let family = Family::new().await;
    let db = family.db();
    let note = family.note(" Title\n", "text", Private).await;
    assert_eq!((note.info.title.as_str(), note.info.version), ("Title", 1));
    let id = &note.info.id;

    let same = NoteUpdate {
        title: Some("Title ".to_owned()),
        tags: Some(Vec::new()),
        ..whole("text")
    };
    let note = service::update(db, &family.owner, id, 1, same)
        .await
        .unwrap();
    assert_eq!(note.info.version, 1);
    service::append(db, &family.owner, id, "").await.unwrap();
    service::move_to(db, &family.owner, id, None).await.unwrap();
    let set = service::set_visibility(db, &family.owner, id, Private).await;
    set.unwrap();
    assert_eq!(
        service::read(db, &family.owner, id)
            .await
            .unwrap()
            .info
            .version,
        1
    );

    let model = through_mcp(&family.owner);
    let tagged = NoteUpdate {
        tags: Some(vec![" Școală ".into(), "S\u{326}COALĂ".into(), "a".into()]),
        ..NoteUpdate::default()
    };
    let note = service::update(db, &model, id, 1, tagged).await.unwrap();
    assert_eq!(note.info.version, 2);
    assert_eq!(note.info.tags(), ["a", "școală"]);
    assert_eq!(note.info.last_actor.kind, ActorKind::Mcp);
    assert_eq!(note.info.last_actor.label, "Assistant");
    // Tags are not part of a revision.
    assert!(revisions::list(db, &model, id).await.unwrap().is_empty());

    // A highlight mark between a letter and its diacritic changes nothing.
    let marked = NoteUpdate {
        tags: Some(vec!["s\u{10FFF0}\u{326}coală".into(), "a".into()]),
        ..NoteUpdate::default()
    };
    let note = service::update(db, &model, id, 2, marked).await.unwrap();
    assert_eq!(note.info.version, 2);
}

#[tokio::test]
async fn a_fragment_is_replaced_only_if_it_is_unique() {
    let family = Family::new().await;
    let note = family.note("Note", "ană are aaa mere", Private).await;
    for (old, expected) in [
        ("pere", "text not found"),
        ("are ", "ok"),
        ("a", "text not unique"),
        ("aa", "text not unique"),
        ("", "invalid"),
    ] {
        if expected != "ok" {
            let replaced = replace(&family, &note, old, "x").await;
            assert_eq!(outcome(replaced), expected, "{old:?}");
        }
    }
    let note = replace(&family, &note, "ană are ", "").await.unwrap();
    assert_eq!(
        (note.content_md.as_str(), note.info.version),
        ("aaa mere", 2)
    );
}

#[tokio::test]
async fn content_is_limited_on_every_way_in() {
    let family = Family::new().await;
    let db = family.db();
    let owner = &family.owner;
    // Two bytes for each character.
    let full = "ș".repeat(LIMIT / 2);
    let over = format!("{full}x");
    let created = service::create(db, owner, new_note("Note", &over, Private)).await;
    assert_eq!(outcome(created), "invalid");

    let note = family.note("Note", &full, Private).await;
    let id = &note.info.id;
    let updated = service::update(db, owner, id, 1, whole(&over)).await;
    assert_eq!(outcome(updated), "invalid");
    assert_eq!(
        outcome(service::append(db, owner, id, "x").await),
        "invalid"
    );

    let note = family
        .write(owner, id, &format!("{}!", &full[2..]))
        .await
        .unwrap();
    let grown = replace(&family, &note, "!", "123").await;
    assert_eq!(outcome(grown), "invalid");
    // The new line before the appended text counts too.
    assert_eq!(
        outcome(service::append(db, owner, id, "x").await),
        "invalid"
    );
    let note = service::read(db, owner, id).await.unwrap();
    assert_eq!((note.content_md.len(), note.info.version), (LIMIT - 1, 2));
}

#[tokio::test]
async fn invalid_titles_and_tags_are_refused() {
    let family = Family::new().await;
    let create = async |title: &str, tags: Vec<String>| {
        let mut note = new_note(title, "", Private);
        note.tags = tags;
        outcome(service::create(family.db(), &family.owner, note).await)
    };
    let long = "ș".repeat(201);
    for title in ["", " \n", "\u{10FFF0}", "a\nb", "a\0b", &long] {
        assert_eq!(create(title, vec![]).await, "invalid", "{title:?}");
    }
    assert_eq!(create(&long[2..], vec![]).await, "ok");

    let long = "ș".repeat(51);
    for tag in ["", " ", "a,b", "a\tb", &long] {
        assert_eq!(
            create("Note", vec![tag.to_owned()]).await,
            "invalid",
            "{tag:?}"
        );
    }
    assert_eq!(create("Note", vec![long[2..].to_owned()]).await, "ok");
    let numbers = |count: usize| (0..count).map(|number| number.to_string()).collect();
    assert_eq!(create("Note", numbers(20)).await, "ok");
    assert_eq!(create("Note", numbers(21)).await, "invalid");
}

/// The saved texts, newest first.
async fn saved(family: &Family, id: &str) -> Vec<String> {
    let sql = "SELECT content_md FROM note_revisions WHERE note_id = ? ORDER BY version DESC";
    let query = sqlx::query_scalar(sql).bind(id);
    query.fetch_all(family.db()).await.unwrap()
}

#[tokio::test]
async fn a_burst_of_changes_is_one_revision() {
    let family = Family::new().await;
    let id = family.note("List", "original", Shared).await.info.id;
    let model = through_mcp(&family.owner);
    for number in 0..31 {
        let line = format!("- {number}");
        service::append(family.db(), &model, &id, &line)
            .await
            .unwrap();
    }
    assert_eq!(saved(&family, &id).await, ["original"]);

    // The same user, but not through the model.
    let long = service::read(family.db(), &model, &id)
        .await
        .unwrap()
        .content_md;
    family.write(&family.owner, &id, "short").await.unwrap();
    assert_eq!(saved(&family, &id).await, [long.as_str(), "original"]);

    family
        .app
        .execute("UPDATE note_revisions SET created_at = created_at - 601")
        .await;
    family.write(&family.owner, &id, "shorter").await.unwrap();
    assert_eq!(saved(&family, &id).await, ["short", &long, "original"]);
}

#[tokio::test]
async fn a_change_by_someone_else_is_never_lost_in_a_burst() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = family.note("Note", "one", Shared).await.info.id;
    family.write(owner, &id, "two").await.unwrap();
    family.write(&family.member, &id, "three").await.unwrap();
    // The owner is the last actor again, without having written the text.
    trash::put(db, owner, &id).await.unwrap();
    trash::restore(db, owner, &id).await.unwrap();
    family.write(owner, &id, "four").await.unwrap();
    assert_eq!(saved(&family, &id).await, ["three", "two", "one"]);
}

#[tokio::test]
async fn restoring_a_revision_can_be_undone() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = family.note("Note", "good", Shared).await.info.id;
    family.write(&family.member, &id, "bad").await.unwrap();

    let stale = revisions::restore(db, owner, &id, 1, 1).await;
    assert!(matches!(stale, Err(Error::Conflict { current_version: 2 })));
    let missing = revisions::restore(db, owner, &id, 2, 2).await;
    assert_eq!(outcome(missing), "not found");

    let note = revisions::restore(db, owner, &id, 1, 2).await.unwrap();
    assert_eq!((note.content_md.as_str(), note.info.version), ("good", 3));
    let list = revisions::list(db, owner, &id).await.unwrap();
    let replaced_by = list
        .iter()
        .map(|old| (old.version, old.replaced_by.label.as_str()));
    assert_eq!(replaced_by.collect::<Vec<_>>(), [(2, "Ana"), (1, "Ion")]);
    let note = revisions::restore(db, owner, &id, 2, 3).await.unwrap();
    assert_eq!(note.content_md, "bad");
}

#[tokio::test]
async fn restoring_in_a_burst_saves_the_current_text() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = family.note("Note", "A", Private).await.info.id;
    family.write(owner, &id, "B").await.unwrap();

    let note = revisions::restore(db, owner, &id, 1, 2).await.unwrap();
    assert_eq!(note.content_md, "A");
    assert_eq!(saved(&family, &id).await, ["B", "A"]);
    let note = revisions::restore(db, owner, &id, 2, 3).await.unwrap();
    assert_eq!((note.content_md.as_str(), note.info.version), ("B", 4));
    // Nothing to save when the text stays the same.
    let same = revisions::restore(db, owner, &id, 2, 4).await.unwrap();
    assert_eq!(same.info.version, 4);
    assert_eq!(saved(&family, &id).await, ["A", "B", "A"]);
}

/// Two actors in turns, so every change is a revision.
async fn write_many(family: &Family, id: &str, count: usize) {
    let actors: [&Actor; 2] = [&family.owner, &family.member];
    for (number, actor) in (0..count).zip(actors.iter().cycle()) {
        let content = format!("{} {number}", actor.label);
        family.write(actor, id, &content).await.unwrap();
    }
}

#[tokio::test]
async fn old_revisions_are_deleted_and_recent_ones_only_over_the_cap() {
    let family = Family::new().await;
    let id = family.note("Note", "original", Shared).await.info.id;
    write_many(&family, &id, 40).await;
    assert_eq!(saved(&family, &id).await.len(), 40);

    let older = "UPDATE note_revisions SET created_at = created_at - 8 * 24 * 60 * 60";
    family.app.execute(older).await;
    write_many(&family, &id, 1).await;
    let kept = saved(&family, &id).await;
    assert_eq!((kept.len(), kept[0].as_str()), (30, "Ion 39"));

    write_many(&family, &id, 111).await;
    let kept = saved(&family, &id).await;
    assert_eq!((kept.len(), kept[0].as_str()), (100, "Ion 109"));
}

#[tokio::test]
async fn a_purge_deletes_the_note_with_its_revisions_and_tags() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let mut ids = Vec::new();
    for title in ["Kept", "Purged"] {
        let mut note = new_note(title, "old", Private);
        note.tags = vec!["home".to_owned()];
        let id = service::create(db, owner, note).await.unwrap().info.id;
        family.write(owner, &id, "new").await.unwrap();
        ids.push(id);
    }
    let rows = async || {
        let mut ids: Vec<Vec<String>> = Vec::new();
        for sql in [
            "SELECT id FROM notes ORDER BY id",
            "SELECT note_id FROM note_revisions ORDER BY note_id",
            "SELECT note_id FROM note_tags ORDER BY note_id",
        ] {
            ids.push(sqlx::query_scalar(sql).fetch_all(db).await.unwrap());
        }
        ids
    };
    trash::put(db, owner, &ids[1]).await.unwrap();
    assert_eq!(rows().await, vec![ids.clone(); 3]);
    trash::purge(db, owner, &ids[1]).await.unwrap();
    assert_eq!(rows().await, vec![ids[..1].to_vec(); 3]);
}

#[tokio::test]
async fn emptying_the_trash_purges_only_own_notes() {
    let family = Family::new().await;
    let db = family.db();
    let kept = family.note("Kept", "text", Private).await.info.id;
    let trashed = family.note("Trashed", "text", Shared).await.info.id;
    family
        .write(&family.owner, &trashed, "new text")
        .await
        .unwrap();
    trash::put(db, &family.admin, &trashed).await.unwrap();

    let list = trash::list(db, &family.owner).await.unwrap();
    assert_eq!(list[0].deleted_by.as_ref(), Some(&family.admin.user.id));
    assert_eq!(trash::empty(db, &family.admin).await.unwrap(), 0);
    assert_eq!(trash::empty(db, &family.owner).await.unwrap(), 1);
    assert!(trash::list(db, &family.admin).await.unwrap().is_empty());
    assert_eq!(
        family
            .app
            .number("SELECT COUNT(*) FROM note_revisions")
            .await,
        0
    );
    service::read(db, &family.owner, &kept).await.unwrap();
}
