use mydrawers::tasks::model::Visibility::{Private, Shared};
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
async fn every_tool_is_fully_described() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "tasks:write").await;
    let response = client.request("tools/list", json!({})).await;
    let tools = response["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 17);
    for tool in tools {
        let hints = &tool["annotations"];
        let name = tool["name"].as_str().unwrap();
        assert!(!tool["description"].as_str().unwrap().is_empty(), "{name}");
        assert_eq!(hints["readOnlyHint"], READ_TOOLS.contains(&name), "{name}");
        let destructive = DESTRUCTIVE.contains(&name);
        assert_eq!(hints["destructiveHint"], destructive, "{name}");
    }
}

#[tokio::test]
async fn private_lists_of_others_do_not_exist() {
    let family = Family::new().await;
    let list = new_list(&family, Private, &["Secret"]).await.id;
    let task = open(&family, &family.owner, &list).await.unwrap()[0]
        .id
        .clone();
    for actor in [&family.member, &family.admin] {
        let client = Client::new(&family.app, actor, "tasks:write").await;
        let lists = client.ok("lists_list", json!({ "include_archived": true }));
        assert_eq!(lists.await, json!({ "lists": [] }));
        for status in ["all", "trashed"] {
            let tasks = client.ok("tasks_list", json!({ "status": status })).await;
            assert_eq!(tasks, json!({ "tasks": [] }));
        }
        let mut calls = changes(&list, &task);
        calls.push(("tasks_list", json!({ "list_id": list })));
        for (tool, arguments) in calls {
            let message = client.refused(tool, arguments).await;
            assert!(message.contains("does not exist"), "{tool}: {message}");
        }
    }
}

#[tokio::test]
async fn a_shopping_list_goes_through_all_tools() {
    let family = Family::new().await;
    let ana = Client::new(&family.app, &family.owner, "tasks:write").await;
    let ion = Client::new(&family.app, &family.member, "tasks:write").await;

    let new = json!({ "name": "Shopping", "items": ["Milk", "Bread"] });
    let list = ana.ok("lists_create", new).await;
    let id = &list["id"];
    assert_eq!(list["visibility"], "private");
    assert_eq!(list["open_tasks"], 2);
    let share = json!({ "id": id, "expected_version": 1, "visibility": "shared" });
    let shared = ana.ok("lists_share", share).await;
    assert_eq!(shared["version"], 2);

    let seen = ion.ok("lists_list", json!({})).await;
    assert_eq!(seen["lists"][0]["owner"], "Ana");
    assert_eq!(seen["lists"][0]["owned_by_you"], false);
    let more = json!({ "list_id": id, "tasks": [{ "title": "milk" }, { "title": "Eggs" }] });
    let added = ion.ok("tasks_create", more).await;
    assert_eq!(added["tasks"][0]["already_existed"], true);
    assert_eq!(added["tasks"][0]["title"], "Milk");
    assert_eq!(added["tasks"][1]["already_existed"], false);

    let eggs = &added["tasks"][1];
    let ids = json!({ "ids": [eggs["id"]] });
    let done = ana.ok("tasks_complete", ids.clone()).await;
    assert_eq!(done["tasks"][0]["completed_by"], "Ana");
    let undone = json!({ "ids": [eggs["id"]], "done": false });
    let undone = ion.ok("tasks_complete", undone).await;
    assert!(undone["tasks"][0].get("completed_at").is_none());
    let trashed = ion.ok("tasks_trash", ids.clone()).await;
    assert!(trashed["tasks"][0]["trashed_at"].is_string());
    let trash = ana.ok("tasks_list", json!({ "status": "trashed" })).await;
    assert_eq!(trash["tasks"][0]["id"], eggs["id"]);
    assert_eq!(trash["tasks"][0]["last_changed_by"], "Ion");
    let restored = ana.ok("tasks_restore", ids).await;
    assert_eq!(restored["tasks"][0]["version"], 5);
    let open = ion.ok("tasks_list", json!({ "list_id": id })).await;
    assert_eq!(open["tasks"].as_array().unwrap().len(), 3);
    assert_eq!(open["tasks"][0]["list"], "Shopping");
    assert_eq!(open["tasks"][0]["list_shared"], true);

    let archive = json!({ "id": id, "expected_version": 2, "archived": true });
    let refused = ion.refused("lists_update", archive.clone()).await;
    assert!(refused.contains("Only the owner"), "{refused}");
    assert_eq!(ana.ok("lists_update", archive).await["archived"], true);
    let left = ion.ok("lists_list", json!({})).await;
    assert_eq!(left, json!({ "lists": [] }));
}

#[tokio::test]
async fn an_appointment_asks_for_the_time_zone_first() {
    let family = Family::new().await;
    let list = new_list(&family, Shared, &[]).await.id;
    let client = Client::new(&family.app, &family.owner, "tasks:write").await;
    let profile = client.ok("profile_read", json!({})).await;
    let id = &family.owner.user.id;
    assert_eq!(profile, json!({ "id": id, "name": "Ana" }));
    let new = json!({ "list_id": list, "tasks": [{
        "title": "Dentist", "due_on": "2027-01-15", "due_time": "09:00", "duration_minutes": 30,
        "assigned_to": family.member.user.id,
    }] });
    let refused = client.refused("tasks_create", new.clone()).await;
    assert!(refused.starts_with("tasks[0]: "), "{refused}");
    assert!(refused.contains("profile_update"), "{refused}");
    assert!(refused.contains("Nothing in this call was saved"));

    let zone = json!({ "timezone": "Europe/Bucharest" });
    let profile = client.ok("profile_update", zone).await;
    assert_eq!(
        profile,
        json!({ "id": id, "name": "Ana", "timezone": "Europe/Bucharest" })
    );
    let task = client.ok("tasks_create", new).await["tasks"][0].clone();
    assert_eq!(task["starts_at"], "2027-01-15T09:00:00+02:00");
    assert_eq!(task["timezone"], "Europe/Bucharest");
    assert_eq!(task["assigned_to"]["name"], "Ion");
    let ion = Client::new(&family.app, &family.member, "tasks:read").await;
    let mine = ion
        .ok("tasks_list", json!({ "assigned_to_me": true }))
        .await;
    assert_eq!(mine["tasks"][0]["id"], task["id"]);

    let clear = json!({ "id": task["id"], "expected_version": 1, "clear": ["time", "assignee"] });
    let cleared = client.ok("tasks_update", clear.clone()).await;
    assert_eq!(cleared["due_on"], "2027-01-15");
    for gone in ["due_time", "timezone", "starts_at", "assigned_to"] {
        assert!(cleared.get(gone).is_none(), "{gone}");
    }
    let conflict = client.refused("tasks_update", clear).await;
    assert!(conflict.contains("current version is 2"), "{conflict}");
    let nothing = json!({ "id": task["id"], "expected_version": 2 });
    let nothing = client.refused("tasks_update", nothing).await;
    assert!(nothing.contains("nothing to change"), "{nothing}");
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
async fn a_weekly_schedule_is_saved_once_and_read_for_a_week() {
    let family = Family::new().await;
    let list = new_list(&family, Private, &[]).await.id;
    let client = Client::new(&family.app, &family.owner, "tasks:write").await;
    let week = json!({ "from": "2027-01-04", "to": "2027-01-10" });
    let refused = client.refused("agenda_read", week.clone()).await;
    assert!(refused.contains("profile_update"), "{refused}");
    let zone = json!({ "timezone": "Europe/Bucharest" });
    client.ok("profile_update", zone).await;

    // 2027-01-04 is a Monday.
    let schedule = json!({ "list_id": list, "tasks": [
        { "title": "Gym", "due_on": "2027-01-04", "due_time": "18:00", "duration_minutes": 90,
          "repeat": { "every": "weekly", "weekdays": ["wed", "mon"] },
          "reminder": { "minutes_before": 60 } },
        { "title": "Take out the trash", "due_on": "2027-01-05", "repeat": { "every": "weekly" },
          "reminder": { "time": "19:30" } },
        { "title": "Reading", "due_on": "2027-01-04", "due_time": "08:00",
          "repeat": { "every": "daily", "until": "2027-01-05" } },
    ] });
    let first = client.ok("tasks_create", schedule.clone()).await;
    let gym = &first["tasks"][0];
    let rule = json!({ "every": "weekly", "weekdays": ["mon", "wed"] });
    assert_eq!(gym["repeat"], rule);
    let trash = &first["tasks"][1];
    assert_eq!(trash["repeat"]["weekdays"], json!(["tue"]));
    let reminders = json!([gym["reminder"], trash["reminder"]]);
    assert_eq!(
        reminders,
        json!([{ "minutes_before": 60 }, { "time": "19:30" }])
    );
    // The same plan in other words, or with other reminders, is still the same.
    let mut again = schedule;
    again["tasks"][0]["reminder"] = json!({ "minutes_before": 15 });
    again["tasks"][1]["repeat"]["weekdays"] = json!(["tue"]);
    let second = client.ok("tasks_create", again).await;
    for (one, other) in first["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .zip(second["tasks"].as_array().unwrap())
    {
        assert_eq!(other["already_existed"], true);
        assert_eq!(one["id"], other["id"]);
    }

    let skip = json!({ "occurrences": [{ "task_id": gym["id"], "occurs_on": "2027-01-06" }],
                       "state": "skipped" });
    let skipped = client.ok("occurrences_update", skip).await;
    assert_eq!(skipped["occurrences"][0]["title"], "Gym");
    let reader = Client::new(&family.app, &family.owner, "tasks:read").await;
    let agenda = reader.ok("agenda_read", week).await;
    let entries = agenda["entries"].as_array().unwrap();
    let seen: Vec<_> = entries
        .iter()
        .map(|entry| json!([entry["weekday"], entry["title"], entry["state"]]))
        .collect();
    let expected = json!([
        ["mon", "Reading", "open"],
        ["mon", "Gym", "open"],
        ["tue", "Take out the trash", "open"],
        ["tue", "Reading", "open"],
        ["wed", "Gym", "skipped"],
    ]);
    assert_eq!(json!(seen), expected);
    assert_eq!(entries[1]["starts_at"], "2027-01-04T18:00:00+02:00");
    assert_eq!(entries[1]["ends_at"], "2027-01-04T19:30:00+02:00");
    assert_eq!(entries[4]["occurs_on"], "2027-01-06");
    assert_eq!(agenda["timezone"], "Europe/Bucharest");
    assert_eq!(agenda["truncated"], false);

    let whole = client.refused("tasks_complete", json!({ "ids": [gym["id"]] }));
    let whole = whole.await;
    assert!(whole.contains("occurrences_update"), "{whole}");
    // The agenda is enough to change a task.
    assert_eq!(entries[1]["reminder_at"], "2027-01-04T17:00:00+02:00");
    assert_eq!(entries[2]["reminder_at"], "2027-01-05T19:30:00+02:00");
    assert!(entries[0].get("reminder_at").is_none(), "{}", entries[0]);
    let version = &entries[1]["version"];
    let clear = json!({ "id": gym["id"], "expected_version": version,
                        "clear": ["repeat", "reminder"] });
    let once = client.ok("tasks_update", clear).await;
    assert!(once.get("repeat").is_none(), "{once}");
    assert!(once.get("reminder").is_none(), "{once}");
}
