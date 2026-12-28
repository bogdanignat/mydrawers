use mydrawers::tasks::model::Visibility::Private;
use rmcp::serde_json::{Value, json};

use crate::{
    common::{family::Family, mcp::Client},
    helpers::{new_list, open},
};

const READ_TOOLS: [&str; 6] = [
    "agenda_read",
    "inbox_read",
    "lists_list",
    "members_list",
    "profile_read",
    "tasks_list",
];
const DESTRUCTIVE: [&str; 4] = ["lists_share", "lists_update", "tasks_trash", "tasks_update"];

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

/// A valid call of every tool that changes a list or a task.
fn changes(list: &str, task: &str) -> Vec<(&'static str, Value)> {
    vec![
        (
            "lists_update",
            json!({ "id": list, "expected_version": 1, "name": "x" }),
        ),
        (
            "lists_share",
            json!({ "id": list, "expected_version": 1, "visibility": "shared" }),
        ),
        (
            "tasks_create",
            json!({ "list_id": list, "tasks": [{ "title": "x" }] }),
        ),
        (
            "tasks_update",
            json!({ "id": task, "expected_version": 1, "title": "x" }),
        ),
        ("tasks_complete", json!({ "ids": [task] })),
        ("tasks_trash", json!({ "ids": [task] })),
        ("tasks_restore", json!({ "ids": [task] })),
        (
            "occurrences_update",
            json!({ "occurrences": [{ "task_id": task, "occurs_on": "2027-01-04" }],
                    "state": "done" }),
        ),
    ]
}

#[tokio::test]
async fn each_token_reaches_only_what_it_allows() {
    let family = Family::new().await;
    let list = new_list(&family, Private, &["Milk"]).await.id;
    let task = open(&family, &family.owner, &list).await.unwrap()[0]
        .id
        .clone();
    let mut calls = changes(&list, &task);
    calls.push(("lists_create", json!({ "name": "x" })));
    calls.push(("profile_update", json!({ "timezone": "Europe/Bucharest" })));
    calls.push(("inbox_acknowledge", json!({ "ids": ["x"] })));

    let reader = Client::new(&family.app, &family.owner, "tasks:read").await;
    assert_eq!(sorted(reader.tool_names().await), READ_TOOLS);
    for (tool, arguments) in &calls {
        let message = reader.refused(tool, arguments.clone()).await;
        assert!(message.contains("can only read tasks"), "{message}");
    }
    let stranger = Client::new(&family.app, &family.owner, "notes:write").await;
    let names = stranger.tool_names().await;
    calls.extend(READ_TOOLS.map(|tool| (tool, json!({}))));
    for (tool, arguments) in calls {
        assert!(!names.contains(&tool.to_owned()), "{tool}");
        let message = stranger.refused(tool, arguments).await;
        assert!(message.contains("no access to tasks"), "{message}");
    }
    let unchanged = open(&family, &family.owner, &list).await.unwrap();
    assert_eq!((unchanged.len(), unchanged[0].version), (1, 1));
}

#[tokio::test]
async fn clients_know_which_tools_can_destroy_something() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "tasks:write").await;
    let response = client.request("tools/list", json!({})).await;
    for tool in response["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        let hint = &tool["annotations"]["destructiveHint"];
        assert_eq!(hint, DESTRUCTIVE.contains(&name), "{name}");
    }
}

#[tokio::test]
async fn a_shopping_list_goes_through_the_tools() {
    let family = Family::new().await;
    let ana = Client::new(&family.app, &family.owner, "tasks:write").await;
    let ion = Client::new(&family.app, &family.member, "tasks:write").await;

    let new = json!({ "name": "Shopping", "items": ["Milk"] });
    let list = ana.ok("lists_create", new).await;
    let id = &list["id"];
    assert_eq!(list["visibility"], "private");
    let share = json!({ "id": id, "expected_version": 1, "visibility": "shared" });
    ana.ok("lists_share", share).await;
    let more = json!({ "list_id": id, "tasks": [{ "title": "milk" }, { "title": "Eggs" }] });
    let added = ion.ok("tasks_create", more).await;
    assert_eq!(added["tasks"][0]["already_existed"], true);

    let eggs = &added["tasks"][1]["id"];
    let ids = json!({ "ids": [eggs] });
    let done = ana.ok("tasks_complete", ids.clone()).await;
    assert_eq!(done["tasks"][0]["completed_by"], "Ana");
    let undone = json!({ "ids": [eggs], "done": false });
    let undone = ion.ok("tasks_complete", undone).await;
    assert!(undone["tasks"][0].get("completed_at").is_none());
    ion.ok("tasks_trash", ids.clone()).await;
    let trash = ana.ok("tasks_list", json!({ "status": "trashed" })).await;
    assert_eq!(trash["tasks"][0]["id"], *eggs);
    let restored = ana.ok("tasks_restore", ids).await;
    assert_eq!(restored["tasks"][0]["version"], 5);

    let old = json!({ "id": eggs, "expected_version": 1, "title": "Tea" });
    let conflict = ion.refused("tasks_update", old).await;
    assert!(conflict.contains("current version is 5"), "{conflict}");
    let nothing = json!({ "id": eggs, "expected_version": 5 });
    let nothing = ion.refused("tasks_update", nothing).await;
    assert!(nothing.contains("nothing to change"), "{nothing}");
    let archive = json!({ "id": id, "expected_version": 2, "archived": true });
    let refused = ion.refused("lists_update", archive.clone()).await;
    assert!(refused.contains("Only the owner"), "{refused}");
    assert_eq!(ana.ok("lists_update", archive).await["archived"], true);
}

#[tokio::test]
async fn a_checklist_goes_through_the_tools() {
    let family = Family::new().await;
    let ana = Client::new(&family.app, &family.owner, "tasks:write").await;
    let todo = ana.ok("lists_create", json!({ "name": "Plans" })).await;
    assert_eq!(
        (&todo["kind"], &todo["done"]),
        (&json!("todo"), &json!(false))
    );

    let new = json!({ "name": "Packing", "kind": "checklist", "items": ["Tent"] });
    let list = ana.ok("lists_create", new).await;
    assert_eq!(list["kind"], "checklist");
    assert_eq!(list["done"], false);
    let id = &list["id"];
    let tasks = ana.ok("tasks_list", json!({ "list_id": id })).await;
    let ids = json!({ "ids": [tasks["tasks"][0]["id"]] });
    ana.ok("tasks_complete", ids).await;
    let lists = ana.ok("lists_list", json!({})).await;
    let done = lists["lists"].as_array().unwrap().iter();
    let done: Vec<_> = done
        .map(|list| json!([list["name"], list["done"]]))
        .collect();
    assert_eq!(json!(done), json!([["Plans", false], ["Packing", true]]));

    for (kind, version, done) in [("todo", 2, false), ("checklist", 3, true)] {
        let change = json!({ "id": id, "expected_version": version - 1, "kind": kind });
        let changed = ana.ok("lists_update", change).await;
        assert_eq!(changed["kind"], kind);
        assert_eq!(changed["done"], done, "{kind}");
        assert_eq!(changed["version"], version);
    }

    let nothing = json!({ "id": id, "expected_version": 3 });
    let nothing = ana.refused("lists_update", nothing).await;
    assert!(nothing.contains("nothing to change"), "{nothing}");
    for (tool, arguments) in [
        ("lists_create", json!({ "name": "x", "kind": "other" })),
        (
            "lists_update",
            json!({ "id": id, "expected_version": 3, "kind": "other" }),
        ),
    ] {
        let message = ana.refused(tool, arguments).await;
        assert!(message.contains("unknown variant"), "{message}");
    }
    let lists = ana.ok("lists_list", json!({})).await;
    assert_eq!(lists["lists"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn members_are_only_ids_and_names_of_active_users() {
    let family = Family::new().await;
    let disable = "UPDATE users SET disabled_at = 1 WHERE role = 'admin'";
    family.app.execute(disable).await;
    let client = Client::new(&family.app, &family.member, "tasks:read").await;
    let members = client.ok("members_list", json!({})).await;
    assert_eq!(
        members,
        json!({ "members": [
            { "id": family.owner.user.id, "name": "Ana" },
            { "id": family.member.user.id, "name": "Ion" },
        ] })
    );
}

#[tokio::test]
async fn a_weekly_schedule_is_read_in_the_agenda() {
    let family = Family::new().await;
    let list = new_list(&family, Private, &[]).await.id;
    let client = Client::new(&family.app, &family.owner, "tasks:write").await;
    let zone = json!({ "timezone": "Europe/Bucharest" });
    client.ok("profile_update", zone).await;

    // 2027-01-04 is a Monday.
    let schedule = json!({ "list_id": list, "tasks": [
        { "title": "Gym", "due_on": "2027-01-04", "due_time": "18:00",
          "repeat": { "every": "weekly", "weekdays": ["wed", "mon"] },
          "reminder": { "minutes_before": 60 } },
        { "title": "Bins", "due_on": "2027-01-05", "repeat": { "every": "weekly" },
          "reminder": { "time": "19:30" } },
    ] });
    let created = client.ok("tasks_create", schedule).await;
    let gym = &created["tasks"][0]["id"];
    let skip = json!({ "occurrences": [{ "task_id": gym, "occurs_on": "2027-01-06" }],
                       "state": "skipped" });
    client.ok("occurrences_update", skip).await;

    let week = json!({ "from": "2027-01-04", "to": "2027-01-10" });
    let agenda = client.ok("agenda_read", week).await;
    let entries = agenda["entries"].as_array().unwrap().iter();
    let seen: Vec<_> = entries
        .map(|entry| {
            json!([
                entry["weekday"],
                entry["title"],
                entry["state"],
                entry["reminder_at"]
            ])
        })
        .collect();
    let expected = json!([
        ["mon", "Gym", "open", "2027-01-04T17:00:00+02:00"],
        ["tue", "Bins", "open", "2027-01-05T19:30:00+02:00"],
        ["wed", "Gym", "skipped", "2027-01-06T17:00:00+02:00"],
    ]);
    assert_eq!(json!(seen), expected);

    // The agenda is enough to change a task.
    let version = &agenda["entries"][0]["version"];
    let clear = json!({ "id": gym, "expected_version": version, "clear": ["repeat", "reminder"] });
    let once = client.ok("tasks_update", clear).await;
    assert!(once.get("repeat").is_none(), "{once}");
    assert!(once.get("reminder").is_none(), "{once}");
}
