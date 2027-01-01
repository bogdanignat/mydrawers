//! `memory_start`, which an app calls at the start of a conversation.

use mydrawers::memory::{
    model::{
        Actor,
        Visibility::{self, Private, Shared},
    },
    start,
};
use rmcp::serde_json::{Value, json};

use crate::{
    common::{family::Family, mcp::Client},
    outcome, save_one, text,
};

async fn save(family: &Family, actor: &Actor, text: &str, visibility: Visibility) -> String {
    let saved = save_one(family.db(), actor, None, text, visibility).await;
    saved.unwrap().id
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
    let pizza = save(&family, ana, "Pizza on Fridays", Shared).await;
    let changed =
        mydrawers::memory::service::update(family.db(), ion, &pizza, 1, text("Pizza on Saturdays"));
    assert_eq!(changed.await.unwrap(), 2);
    save(&family, ana, "Ion snores", Private).await;
    save(&family, ion, "Allergic to nuts", Private).await;

    for (actor, private) in [
        (ana, &["Ion snores"][..]),
        (ion, &["Allergic to nuts"]),
        // Not even an admin sees those of others.
        (&family.admin, &[]),
    ] {
        let seen = start(&family, actor).await;
        let shared = json!({
            "id": pizza, "version": 2, "topic": "", "text": "Pizza on Saturdays",
            "owned_by_you": actor.user.id == ana.user.id,
        });
        let shared = json!({ "memories": [shared], "has_more": false });
        assert_eq!(seen["shared"], shared, "{}", actor.label);
        assert_eq!(texts(&seen["private"]), private, "{}", actor.label);
        assert_eq!(seen["private"]["has_more"], false);
        let me = json!({ "id": actor.user.id, "name": actor.user.name });
        assert_eq!(seen["me"], me);
    }
}

#[tokio::test]
async fn each_list_has_its_own_limit() {
    for counts in [
        [("private", 10), ("shared", 11)],
        [("private", 11), ("shared", 10)],
    ] {
        let family = Family::new().await;
        let owner = &family.owner;
        for (list, count) in counts {
            let visibility = if list == "private" { Private } else { Shared };
            for number in 0..count {
                save(&family, owner, &format!("{list} {number}"), visibility).await;
            }
        }
        let seen = start(&family, owner).await;
        for (list, count) in counts {
            let newest = (0..count).rev().take(10);
            let newest: Vec<_> = newest.map(|number| format!("{list} {number}")).collect();
            assert_eq!(texts(&seen[list]), newest);
            assert_eq!(seen[list]["has_more"], count > 10, "{list} {count}");
        }
    }
}

#[tokio::test]
async fn newer_facts_never_push_out_who_the_members_are() {
    let family = Family::new().await;
    let (db, ana, ion) = (family.db(), &family.owner, &family.member);
    let about = async |topic, text| {
        let saved = save_one(db, ana, Some(topic), text, Shared).await;
        saved.unwrap();
    };
    about("Members", "Ana is a teacher").await;
    about("MEMBERS", "Ion is a doctor").await;
    for number in 0..10 {
        save(&family, ana, &format!("Plan {number}"), Shared).await;
    }
    // Only the whole topic counts.
    save(&family, ana, "Members meet on Sundays", Shared).await;
    about("Members club", "Opens at 10").await;
    about("members", "Ana was born on May 4").await;

    for actor in [ana, ion] {
        let seen = start(&family, actor).await;
        let members = [
            "Ana was born on May 4",
            "Ion is a doctor",
            "Ana is a teacher",
        ];
        assert_eq!(texts(&seen["about_members"]), members);
        assert_eq!(seen["about_members"]["has_more"], false);
        let plans = (2..10).rev().map(|number| format!("Plan {number}"));
        let others = ["Opens at 10", "Members meet on Sundays"].map(str::to_owned);
        let others: Vec<_> = others.into_iter().chain(plans).collect();
        assert_eq!(texts(&seen["shared"]), others);
        assert_eq!(seen["shared"]["has_more"], true);
    }
}

#[tokio::test]
async fn the_facts_about_members_have_a_limit_of_their_own() {
    let family = Family::new().await;
    let owner = &family.owner;
    for number in 0..31 {
        let text = format!("Ana {number}");
        let saved = save_one(family.db(), owner, Some("Members"), &text, Shared).await;
        saved.unwrap();
    }
    let seen = start(&family, owner).await;
    let newest: Vec<_> = (1..31)
        .rev()
        .map(|number| format!("Ana {number}"))
        .collect();
    assert_eq!(texts(&seen["about_members"]), newest);
    assert_eq!(seen["about_members"]["has_more"], true);
    assert_eq!(seen["shared"], json!({ "memories": [], "has_more": false }));
}

#[tokio::test]
async fn a_private_fact_about_a_member_stays_private() {
    let family = Family::new().await;
    let ion = &family.member;
    let text = "Ion looks for another job";
    let saved = save_one(family.db(), ion, Some("Members"), text, Private).await;
    saved.unwrap();
    for (actor, private) in [
        (ion, &[text][..]),
        (&family.owner, &[]),
        (&family.admin, &[]),
    ] {
        let seen = start(&family, actor).await;
        assert_eq!(texts(&seen["private"]), private, "{}", actor.label);
        for list in ["about_members", "shared"] {
            assert!(texts(&seen[list]).is_empty(), "{}: {list}", actor.label);
        }
    }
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
    assert_eq!(seen["me"], ana);
    assert_eq!(seen["members"], json!([ana, ion]));
    assert!(!seen.to_string().contains("@example.com"), "{seen}");

    // Disabled after the request was let in.
    let refused = start::read(family.db(), &family.admin, 0).await;
    assert_eq!(outcome(refused), "forbidden");
}

#[tokio::test]
async fn today_is_in_the_time_zone_of_the_user() {
    let family = Family::new().await;
    let seen = start(&family, &family.owner).await;
    assert_eq!(seen["timezone"], "UTC");
    assert_eq!(seen["today"].as_str().unwrap().len(), "2027-01-01".len());

    // 2027-01-01T23:30:00Z
    let late = 1_798_846_200;
    for (timezone, today) in [
        ("UPDATE users SET timezone = NULL", "2027-01-01"),
        (
            "UPDATE users SET timezone = 'Europe/Bucharest'",
            "2027-01-02",
        ),
        ("UPDATE users SET timezone = 'Not/AZone'", "2027-01-01"),
    ] {
        family.app.execute(timezone).await;
        let read = start::read(family.db(), &family.owner, late).await.unwrap();
        assert_eq!(read.now.date_naive().to_string(), today, "{timezone}");
    }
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
