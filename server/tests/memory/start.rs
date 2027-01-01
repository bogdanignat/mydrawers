//! `memory_start`, which an app calls at the start of a conversation.

use mydrawers::memory::{
    model::{
        Actor,
        Visibility::{self, Private, Shared},
    },
    service, start,
};
use rmcp::serde_json::{Value, json};

use crate::{
    common::{
        family::{Family, through_mcp},
        mcp::Client,
    },
    outcome, save_one, text,
};

async fn save(family: &Family, actor: &Actor, topic: &str, text: &str, visibility: Visibility) {
    let saved = save_one(family.db(), actor, Some(topic), text, visibility).await;
    saved.unwrap();
}

async fn start(family: &Family, actor: &Actor) -> Value {
    let client = Client::new(&family.app, actor, "notes:read").await;
    client.ok("memory_start", json!({})).await
}

fn texts(facts: &Value) -> Vec<&str> {
    let memories = facts["memories"].as_array().unwrap().iter();
    let texts = memories.map(|memory| memory["text"].as_str().unwrap());
    texts.collect()
}

#[tokio::test]
async fn members_see_the_same_shared_facts_and_only_their_own_private_ones() {
    let family = Family::new().await;
    let (ana, ion) = (&family.owner, &family.member);
    save(&family, ana, "", "Pizza on Fridays", Shared).await;
    save(&family, ana, "", "Ion snores", Private).await;
    save(&family, ion, "", "Allergic to nuts", Private).await;
    for (actor, private) in [
        (ana, &["Ion snores"][..]),
        (ion, &["Allergic to nuts"]),
        // Not even an admin sees those of others.
        (&family.admin, &[]),
    ] {
        let seen = start(&family, actor).await;
        assert_eq!(seen["me"]["id"], actor.user.id);
        assert_eq!(texts(&seen["shared"]), ["Pizza on Fridays"]);
        assert_eq!(texts(&seen["private"]), private, "{}", actor.label);
    }
}

#[tokio::test]
async fn a_fact_tells_who_changed_it_last() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let fact = save_one(db, owner, None, "Pizza on Fridays", Shared).await;
    let id = fact.unwrap().id;
    let ana = Client::new(&family.app, owner, "notes:read").await;
    let ion = Client::new(&family.app, &family.member, "notes:read").await;
    let check = async |client: &Client<'_>, owned: bool, changed: bool| {
        let started = client.ok("memory_start", json!({})).await;
        let listed = client.ok("memory_list", json!({})).await;
        for facts in [&started["shared"], &listed] {
            let fact = &facts["memories"][0];
            assert_eq!(fact["owned_by_you"], owned, "{fact}");
            assert_eq!(fact["changed_by_you"], changed, "{fact}");
        }
    };
    check(&ana, true, true).await;
    check(&ion, false, false).await;

    let change = json!({ "id": id, "expected_version": 1, "text": "Pizza on Mondays" });
    ion.ok("memory_update", change).await;
    check(&ana, true, false).await;
    check(&ion, false, true).await;

    let other_app = Actor {
        label: "Other app".to_owned(),
        ..through_mcp(owner)
    };
    let changed = service::update(db, &other_app, &id, 2, text("Pizza on Sundays")).await;
    changed.unwrap();
    check(&ana, true, true).await;
    check(&ion, false, false).await;
}

#[tokio::test]
async fn each_list_has_its_own_limit_and_is_not_pushed_out_by_newer_facts() {
    let family = Family::new().await;
    let owner = &family.owner;
    // The oldest are about the members. Only the whole topic counts, and only for shared facts.
    let lists = [
        ("about_members", "MEMBERS", Shared, 30),
        ("private", "Members", Private, 10),
        ("shared", "Members club", Shared, 10),
    ];
    for (list, topic, visibility, limit) in lists {
        for number in 0..=limit {
            let text = format!("{list} {number}");
            save(&family, owner, topic, &text, visibility).await;
        }
    }
    let seen = start(&family, owner).await;
    for (list, _, _, limit) in lists {
        let newest = (1..=limit).rev().map(|number| format!("{list} {number}"));
        assert_eq!(texts(&seen[list]), newest.collect::<Vec<_>>());
        assert_eq!(seen[list]["has_more"], true, "{list}");
    }
    let seen = start(&family, &family.admin).await;
    assert!(!seen.to_string().contains("private 10"), "{seen}");
}

#[tokio::test]
async fn members_are_only_ids_and_names_of_active_users() {
    let family = Family::new().await;
    for change in [
        "UPDATE users SET disabled_at = 1 WHERE role = 'admin'",
        "UPDATE users SET name = email WHERE name = 'Ana'",
        "UPDATE users SET name = 'Ion <' || email || '>' WHERE name = 'Ion'",
    ] {
        family.app.execute(change).await;
    }
    let seen = start(&family, &family.owner).await;
    let ana = json!({ "id": family.owner.user.id, "name": "ana" });
    let ion = json!({ "id": family.member.user.id, "name": "Ion ion" });
    assert_eq!(seen["members"], json!([ana, ion]));
    assert!(!seen.to_string().contains("@example.com"), "{seen}");

    // Disabled after the request was let in.
    let refused = start::read(family.db(), &family.admin, 0).await;
    assert_eq!(outcome(refused), "forbidden");
}

#[tokio::test]
async fn the_tool_is_always_loaded() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "tasks:read").await;
    let listed = client.request("tools/list", json!({})).await;
    let mut tools = listed["result"]["tools"].as_array().unwrap().iter();
    let tool = tools.find(|tool| tool["name"] == "memory_start").unwrap();
    assert_eq!(tool["_meta"], json!({ "anthropic/alwaysLoad": true }));
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
}
