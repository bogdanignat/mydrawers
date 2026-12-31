//! The MCP App that shows the charts of a drawer in the chat, as a client gets it over HTTP.

mod common;

use common::{
    TestApp,
    drawers::{add, fields, new_drawer, titled},
    family::Family,
    mcp::{Client, token},
};
use mydrawers::{
    drawers::{
        items,
        model::{
            Drawer, ItemUpdate,
            Visibility::{self, Private, Shared},
        },
        values::{
            self,
            model::{NewSeries, NewValue},
        },
    },
    notes::model::Visibility::Private as PrivateNote,
};
use rmcp::serde_json::{Value, from_value, json};

const URI: &str = "ui://mydrawers/chart-view/v1";
const NOTE_URI: &str = "ui://mydrawers/note-view/v1";
const KEY: &str = "mydrawers/chart-view";
const TOOL: &str = "drawer_charts_read";

/// Of a drawer for services, with these charts.
async fn garage(family: &Family, visibility: Visibility, charts: Value) -> Drawer {
    let spec = json!({
        "layout": "list",
        "fields": [{ "key": "cost", "label": "Cost <b>", "kind": "number" }],
        "charts": charts,
    });
    new_drawer(family, &family.owner, visibility, from_value(spec).unwrap()).await
}

fn service_on(title: &str, day: &str, cost: &str) -> ItemUpdate {
    ItemUpdate {
        title: Some(title.to_owned()),
        due_on: Some(day.to_owned()),
        ..fields(&[("cost", cost)])
    }
}

fn km(measured_at: &str, value: f64) -> NewValue {
    NewValue {
        key: "odometer".to_owned(),
        unit: "km".to_owned(),
        measured_at: measured_at.to_owned(),
        value,
        ..NewValue::default()
    }
}

/// On a new item, in the series `odometer`.
async fn save(family: &Family, drawer: &Drawer, title: &str, new: Vec<NewValue>) {
    let (db, owner) = (family.db(), &family.owner);
    let item = add(family, owner, &drawer.id, titled(title)).await;
    let version = items::read(db, owner, &item.id).await.unwrap().version;
    let series = NewSeries {
        key: "odometer".to_owned(),
        label: "Odometer".to_owned(),
    };
    let saved = values::save(db, owner, &drawer.id, &item.id, version, vec![series], new).await;
    saved.unwrap();
}

async fn page(client: &Client<'_>) -> String {
    let read = client.request("resources/read", json!({ "uri": URI }));
    let read = read.await;
    let contents = &read["result"]["contents"][0];
    assert_eq!(contents["mimeType"], "text/html;profile=mcp-app", "{read}");
    contents["text"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn page_is_one_file_that_loads_nothing() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "drawers:read").await;
    let page = page(&client).await;
    assert!(page.starts_with("<!doctype html>"));
    for included in [
        "ui/initialize",
        "window.mydrawersChartView = ",
        "window.mydrawersChartInit = ",
        KEY,
        ":focus-visible",
    ] {
        assert!(page.contains(included), "{included}");
    }
    // The only address is the name of a format, which is never loaded.
    let page = page.replace("\"http://www.w3.org/2000/svg\"", "");
    for loading in [
        "://", "src=", "href=", "url(", "@import", "import(", "fetch(", "{%", "<link", "eval(",
    ] {
        assert!(!page.contains(loading), "{loading}");
    }
    // The names in a drawer must have no way to become HTML in the page.
    for unsafe_sink in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "DOMParser",
    ] {
        assert!(!page.contains(unsafe_sink), "{unsafe_sink}");
    }
}

/// Askama would take these in an included file for its own syntax.
#[test]
fn included_files_have_no_template_syntax() {
    let source = |name: &str| {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/mcp-apps");
        std::fs::read_to_string(format!("{folder}/{name}")).unwrap()
    };
    let page = source("chart-view.html");
    let included = page.split("{% include \"").skip(1);
    let names: Vec<&str> = included
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    assert_eq!(names.len(), 5, "{names:?}");
    for name in names {
        let text = source(name);
        for syntax in ["{{", "{%", "{#"] {
            assert!(!text.contains(syntax), "{syntax} in {name}");
        }
    }
}

#[tokio::test]
async fn each_page_needs_the_right_to_read_its_module() {
    let family = Family::new().await;
    let note = family.note("Plan", "text", PrivateNote).await;
    let note = format!("note://{}", note.info.id);
    let all = [note.as_str(), NOTE_URI, URI];
    for (scopes, allowed) in [
        ("drawers:read", &all[2..]),
        ("notes:read", &all[..2]),
        ("notes:read drawers:write", &all[..]),
        ("tasks:write", &[]),
    ] {
        let legacy = Client::new(&family.app, &family.owner, scopes).await;
        let modern = Client::new(&family.app, &family.owner, scopes).await;
        for client in [legacy, modern.modern()] {
            let listed = client.request("resources/list", json!({})).await;
            let listed = listed["result"]["resources"].as_array().unwrap().iter();
            let listed: Vec<_> = listed.map(|one| one["uri"].as_str().unwrap()).collect();
            assert_eq!(listed, allowed, "{scopes}");
            for uri in all {
                let read = client.request("resources/read", json!({ "uri": uri }));
                let read = read.await;
                let is_allowed = allowed.contains(&uri);
                assert_eq!(read["result"].is_object(), is_allowed, "{scopes}: {read}");
                assert_eq!(read["error"].is_object(), !is_allowed, "{scopes}: {read}");
            }
            for unknown in ["ui://mydrawers/chart-view/v2", "file://x"] {
                let read = client.request("resources/read", json!({ "uri": unknown }));
                assert!(read.await["error"].is_object(), "{scopes}: {unknown}");
            }
        }
    }
}

#[tokio::test]
async fn drawers_have_their_page_without_the_notes_module() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "drawers")]).await;
    // The token was made while the notes were enabled.
    let token = token(&app.state.db, &app.user_id, "notes:read drawers:read").await;
    let client = Client::with_token(&app, &token);
    let params = json!({
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": { "name": "test", "version": "1" },
    });
    let info = client.request("initialize", params).await;
    let capabilities = &info["result"]["capabilities"];
    assert!(capabilities["resources"].is_object(), "{info}");
    let extension = &capabilities["extensions"]["io.modelcontextprotocol/ui"];
    assert_eq!(extension["mimeTypes"], json!(["text/html;profile=mcp-app"]));

    let listed = client.request("resources/list", json!({})).await;
    let listed = listed["result"]["resources"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["uri"], URI);
    assert!(page(&client).await.contains(KEY));
    let refused = client.request("resources/read", json!({ "uri": NOTE_URI }));
    assert_eq!(refused.await["error"]["code"], -32002);

    let tools = client.request("tools/list", json!({})).await;
    let mut tools = tools["result"]["tools"].as_array().unwrap().iter();
    let tool = tools.find(|tool| tool["name"] == TOOL).unwrap();
    assert_eq!(tool["_meta"]["ui"]["resourceUri"], URI);
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
}

#[tokio::test]
async fn result_has_a_summary_and_the_figures_only_for_the_page() {
    let family = Family::new().await;
    let charts = json!([
        { "field": "cost", "by": "due_on", "unit": "EUR" },
        { "series": "odometer", "kind": "bar" },
        { "series": "missing" },
    ]);
    let drawer = garage(&family, Shared, charts).await;
    let arguments = json!({ "drawer_id": drawer.id });
    let client = Client::new(&family.app, &family.member, "drawers:read").await;
    let web_url = format!("http://localhost:8080/drawers/{}", drawer.id);
    let mut summary = json!({
        "drawer_id": drawer.id, "drawer_name": "Books", "web_url": web_url, "charts": [],
    });
    let empty = client.call(TOOL, arguments.clone()).await;
    assert_eq!(empty["structuredContent"], summary);
    assert!(empty["_meta"][KEY].is_null(), "{empty}");

    for (title, day, cost) in [
        ("<i>Oil", "2026-01-05", "80.5"),
        ("Brakes", "2026-03-09", "200"),
    ] {
        add(
            &family,
            &family.owner,
            &drawer.id,
            service_on(title, day, cost),
        )
        .await;
    }
    let outside = NewValue {
        high: Some(150.0),
        ..km("2026-01-06T10:30", 200.0)
    };
    save(
        &family,
        &drawer,
        "Car",
        vec![km("2026-01-05", 100.0), outside],
    )
    .await;

    let series_url = format!("{web_url}/values?key=odometer");
    summary["charts"] = json!([
        {
            "label": "Cost <b>", "unit": "EUR", "kind": "line", "count": 2,
            "first_at": "2026-01-05", "last_at": "2026-03-09", "lowest": 80.5, "highest": 200.0,
            "outside": 0, "has_more": false, "web_url": web_url,
        },
        {
            "label": "Odometer", "unit": "km", "kind": "bar", "count": 2,
            "first_at": "2026-01-05", "last_at": "2026-01-06T10:30", "lowest": 100.0, "highest": 200.0,
            "outside": 1, "has_more": false, "web_url": series_url,
        },
    ]);
    assert_eq!(client.ok(TOOL, arguments.clone()).await, summary);

    let result = client.modern().call(TOOL, arguments).await;
    let view = &result["_meta"][KEY];
    assert_eq!(view["drawer_name"], "Books");
    assert_eq!(view["web_url"], web_url);
    let [cost, odometer] = &view["figures"].as_array().unwrap()[..] else {
        panic!("{view}");
    };
    assert_eq!([&cost["label"], &cost["kind"]], ["Cost <b>", "line"]);
    assert_eq!(
        [&cost["first_label"], &cost["last_label"]],
        ["5 Jan 2026", "9 Mar 2026"]
    );
    assert!(cost["series_url"].is_null() && cost["chart"]["baseline"].is_null());
    assert_eq!(cost["chart"]["lines"], json!([[null, [0, 1]]]));
    // The newest first, as text: the page never reads it as HTML.
    let oil = &cost["chart"]["points"][1];
    assert_eq!(oil["about"], "80.5 EUR\n5 Jan 2026\n<i>Oil");
    assert_eq!([&oil["x"], &oil["value"]], [0.0, 80.5]);

    assert_eq!(
        [&odometer["kind"], &odometer["series_url"]],
        ["bar", &*series_url]
    );
    let chart = &odometer["chart"];
    assert!(chart["baseline"].is_number());
    assert_eq!(chart["lines"], json!([]));
    assert_eq!(chart["points"][0]["is_outside"], true);
    assert_eq!(chart["points"][1]["is_outside"], false);
    for part in ["amounts", "dates"] {
        assert!(!chart[part].as_array().unwrap().is_empty(), "{part}");
    }
}

#[tokio::test]
async fn refusal_says_nothing_to_the_page() {
    let family = Family::new().await;
    let drawer = garage(&family, Private, json!([{ "series": "odometer" }])).await;
    save(&family, &drawer, "Car", vec![km("2026-01-05", 1.0)]).await;
    for (actor, id) in [
        (&family.member, drawer.id.as_str()),
        (&family.admin, &drawer.id),
        (&family.owner, "missing"),
    ] {
        let client = Client::new(&family.app, actor, "drawers:read").await;
        let refused = client.call(TOOL, json!({ "drawer_id": id })).await;
        assert_eq!(refused["isError"], true);
        assert!(refused["_meta"][KEY].is_null(), "{refused}");
        let message = refused["content"][0]["text"].as_str().unwrap();
        assert!(message.contains("does not exist"), "{message}");
    }
    let client = Client::new(&family.app, &family.owner, "notes:read").await;
    let refused = client.call(TOOL, json!({ "drawer_id": drawer.id })).await;
    assert_eq!(refused["isError"], true);
    assert!(refused["_meta"][KEY].is_null(), "{refused}");
}

#[tokio::test]
async fn figures_that_are_too_large_are_not_sent() {
    let family = Family::new().await;
    let drawer = garage(&family, Private, json!([{ "series": "odometer" }])).await;
    let client = Client::new(&family.app, &family.owner, "drawers:read").await;
    // Each value tells the first 80 characters of its note and, only with several items, of its item.
    let long = "🚗".repeat(200);
    for sent in [true, false] {
        let new = (0..200).map(|index| NewValue {
            note: Some(long.clone()),
            ..km(
                &format!("2026-01-05T{:02}:{:02}", index / 60, index % 60),
                1.0,
            )
        });
        save(&family, &drawer, &long, new.collect()).await;
        let result = client.call(TOOL, json!({ "drawer_id": drawer.id })).await;
        assert_eq!(result["isError"], false);
        assert_eq!(result["_meta"][KEY].is_object(), sent);
        let chart = &result["structuredContent"]["charts"][0];
        assert_eq!(chart["count"], 200);
        assert_eq!(chart["has_more"], !sent);
    }
}
