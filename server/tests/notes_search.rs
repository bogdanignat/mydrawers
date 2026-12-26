mod common;

use common::family::{Family, outcome};
use mydrawers::notes::{
    model::{Actor, Visibility::*},
    search::{Segment, search},
    trash,
};

/// The titles of the notes found, the best match first.
async fn found(family: &Family, actor: &Actor, query: &str) -> Vec<String> {
    let hits = search(family.db(), actor, query, 100).await.unwrap();
    hits.into_iter().map(|hit| hit.note.title).collect()
}

#[tokio::test]
async fn words_are_found_without_diacritics_and_unfinished() {
    let family = Family::new().await;
    let owner = &family.owner;
    let content = "De cumpărat pentru Sărbători, în oraș la Timișoara: țuică";
    family.note("Cumpărături", content, Private).await;
    family.note("Alta", "nimic", Private).await;
    for query in [
        "sarbatori",
        "SĂRBĂTORI",
        "sa\u{306}rba\u{306}tori",
        "sarb",
        "cumpărat timis",
        "timis\u{327}oara", // The old cedilla instead of the comma.
        "tuica oras",
        "cumparaturi",
    ] {
        assert_eq!(
            found(&family, owner, query).await,
            ["Cumpărături"],
            "{query}"
        );
    }
    // Only the last word can be unfinished, and all of them are needed.
    for query in ["sarb cumparat", "sarbatori nimic", "arbatori"] {
        assert!(found(&family, owner, query).await.is_empty(), "{query}");
    }
}

#[tokio::test]
async fn nothing_typed_is_read_as_query_syntax() {
    let family = Family::new().await;
    let owner = &family.owner;
    family
        .note("Plain", "alpha beta gamma e-mail", Private)
        .await;
    for query in [
        "",
        " ",
        "\0",
        "\"",
        "\"\"",
        "*",
        "-",
        "...",
        "( )",
        "^",
        ":",
        "🎄",
        "Ⓐ",
        "\u{10FFF0}",
    ] {
        assert!(found(&family, owner, query).await.is_empty(), "{query:?}");
    }
    for query in [
        "alpha OR zeta",
        "alpha NOT beta",
        "NEAR(alpha beta)",
        "title:alpha",
        "content_md : alpha",
        "zeta\"",
        "alpha AND",
        "{title} : alpha",
        "alpha + zeta",
        "beta alpha\"gamma",
    ] {
        assert!(found(&family, owner, query).await.is_empty(), "{query:?}");
    }
    for query in [
        "\"alpha",
        "alpha*",
        "^alpha",
        "(alpha)",
        "alpha - beta",
        "e-mail",
        "al\0",
        "alpha\0beta",
        "alpha Ⓐ",
        "Ⓐ alpha",
        "alpha\" beta",
    ] {
        assert_eq!(found(&family, owner, query).await, ["Plain"], "{query:?}");
    }
}

#[tokio::test]
async fn a_query_over_the_limit_is_refused() {
    let family = Family::new().await;
    family.note("Plain", "ș", Private).await;
    // Characters are counted, not bytes.
    let longest = "ș ".repeat(250);
    assert_eq!(found(&family, &family.owner, &longest).await, ["Plain"]);
    let hits = search(family.db(), &family.owner, &(longest + "ș"), 10).await;
    assert_eq!(outcome(hits), "invalid");
}

#[tokio::test]
async fn a_match_in_the_title_comes_first() {
    let family = Family::new().await;
    family.note("One", "garden garden", Private).await;
    family
        .note("Garden", "nothing else about it", Private)
        .await;
    family.note("Two", "a garden", Private).await;
    let titles = found(&family, &family.owner, "garden").await;
    assert_eq!((titles.len(), titles[0].as_str()), (3, "Garden"));
}

#[tokio::test]
async fn private_notes_of_others_and_trashed_notes_are_not_found() {
    let family = Family::new().await;
    family.note("Private", "diagnosis", Private).await;
    let shared = family.note("Shared", "diagnosis", Shared).await.info.id;
    assert_eq!(found(&family, &family.owner, "diagnosis").await.len(), 2);
    for actor in [&family.member, &family.admin] {
        assert_eq!(found(&family, actor, "diagnosis").await, ["Shared"]);
    }
    trash::put(family.db(), &family.owner, &shared)
        .await
        .unwrap();
    assert_eq!(
        found(&family, &family.owner, "diagnosis").await,
        ["Private"]
    );
    assert!(found(&family, &family.admin, "diagnosis").await.is_empty());
}

#[tokio::test]
async fn the_index_follows_updates_purges_and_a_vacuum() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let first = family.note("First", "before", Private).await.info.id;
    family.note("Second", "other", Private).await;
    family.write(owner, &first, "after").await.unwrap();
    assert!(found(&family, owner, "before").await.is_empty());
    assert_eq!(found(&family, owner, "after").await, ["First"]);

    trash::put(db, owner, &first).await.unwrap();
    trash::purge(db, owner, &first).await.unwrap();
    family.app.execute("VACUUM").await;
    assert!(found(&family, owner, "after").await.is_empty());
    assert_eq!(found(&family, owner, "other").await, ["Second"]);
    // Fails if the index and the table do not agree.
    let check = "INSERT INTO notes_fts (notes_fts, rank) VALUES ('integrity-check', 1)";
    family.app.execute(check).await;
}

#[tokio::test]
async fn highlights_cannot_be_forged() {
    let family = Family::new().await;
    let content = "<b>fake\u{10FFF0} mark\u{10FFF1}</b> and a real word";
    let note = family.note("Note", content, Private).await;
    assert_eq!(note.content_md, "<b>fake mark</b> and a real word");

    let hits = search(family.db(), &family.owner, "real", 10)
        .await
        .unwrap();
    let segment = |text: &str, highlighted| Segment {
        text: text.to_owned(),
        highlighted,
    };
    let expected = [
        segment("<b>fake mark</b> and a ", false),
        segment("real", true),
        segment(" word", false),
    ];
    assert_eq!(hits[0].snippet, expected);
}
