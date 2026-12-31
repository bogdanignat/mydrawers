//! The MCP App that shows the charts of a drawer in the chat, as a client gets it over HTTP.

mod common;

use common::{
    TestApp,
    drawers::{add, fields, new_drawer, titled},
    family::Family,
    mcp::{Client, initialize, token},
};
use mydrawers::{
    drawers::{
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
const NOT_FOUND: i32 = -32002;

/// Of a drawer for services, with these charts.
async fn garage(family: &Family, visibility: Visibility, charts: Value) -> Drawer {
    let spec = json!({
        "layout": "list",
        "fields": [{ "key": "cost", "label": "Cost <b>", "kind": "number" }],
        "charts": charts,
    });
    new_drawer(family, &family.owner, visibility, from_value(spec).unwrap()).await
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
    let series = NewSeries {
        key: "odometer".to_owned(),
        label: "Odometer".to_owned(),
    };
    let series = vec![series];
    let saved = values::save(db, owner, &drawer.id, &item.id, item.version, series, new).await;
    saved.unwrap();
}

async fn listed(client: &Client<'_>) -> Vec<String> {
    let listed = client.request("resources/list", json!({})).await;
    let listed = listed["result"]["resources"].as_array().unwrap().iter();
    let uris = listed.map(|one| one["uri"].as_str().unwrap().to_owned());
    uris.collect()
}

async fn read(client: &Client<'_>, uri: &str) -> Value {
    let read = client.request("resources/read", json!({ "uri": uri }));
    read.await
}

#[tokio::test]
async fn page_loads_nothing_and_never_makes_html_from_text() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "drawers:read").await;
    let read = read(&client, URI).await;
    let contents = &read["result"]["contents"][0];
    assert_eq!(contents["mimeType"], "text/html;profile=mcp-app", "{read}");
    let page = contents["text"].as_str().unwrap();
    assert!(page.starts_with("<!doctype html>") && page.contains(KEY));
    // The only address is the name of a format, which is never loaded.
    let page = page.replace("\"http://www.w3.org/2000/svg\"", "");
    for forbidden in [
        "://",
        "src=",
        "href=",
        "url(",
        "@import",
        "import(",
        "fetch(",
        "{%",
        "<link",
        "eval(",
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "DOMParser",
    ] {
        assert!(!page.contains(forbidden), "{forbidden}");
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
        let client = Client::new(&family.app, &family.owner, scopes).await;
        assert_eq!(listed(&client).await, allowed, "{scopes}");
        for uri in all {
            let read = read(&client, uri).await;
            let is_allowed = allowed.contains(&uri);
            assert_eq!(read["result"].is_object(), is_allowed, "{scopes}: {read}");
            let is_refused = read["error"]["code"] == NOT_FOUND;
            assert_eq!(is_refused, !is_allowed, "{scopes}: {read}");
        }
    }
}

#[tokio::test]
async fn drawers_have_their_page_without_the_notes_module() {
    let app = TestApp::with(&[("MYDRAWERS_MODULES", "drawers")]).await;
    // The token was made while the notes were enabled.
    let token = token(&app.state.db, &app.user_id, "notes:read drawers:read").await;
    let client = Client::with_token(&app, &token);
    let params = initialize()["params"].clone();
    let info = client.request("initialize", params).await;
    let capabilities = &info["result"]["capabilities"];
    assert!(capabilities["resources"].is_object(), "{info}");
    let extension = &capabilities["extensions"]["io.modelcontextprotocol/ui"];
    assert_eq!(extension["mimeTypes"], json!(["text/html;profile=mcp-app"]));

    assert_eq!(listed(&client).await, [URI]);
    assert!(read(&client, URI).await["result"].is_object());
    assert_eq!(read(&client, NOTE_URI).await["error"]["code"], NOT_FOUND);

    let tools = client.request("tools/list", json!({})).await;
    let mut tools = tools["result"]["tools"].as_array().unwrap().iter();
    let tool = tools.find(|tool| tool["name"] == TOOL).unwrap();
    assert_eq!(tool["_meta"]["ui"]["resourceUri"], URI);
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
    for (day, cost) in [("2026-01-05", "80.5"), ("2026-03-09", "200")] {
        let new = ItemUpdate {
            title: Some("<i>Oil".to_owned()),
            due_on: Some(day.to_owned()),
            ..fields(&[("cost", cost)])
        };
        add(&family, &family.owner, &drawer.id, new).await;
    }
    let outside = NewValue {
        high: Some(150.0),
        ..km("2026-01-06T10:30", 200.0)
    };
    let new = vec![km("2026-01-05", 100.0), outside];
    save(&family, &drawer, "Car", new).await;

    let client = Client::new(&family.app, &family.member, "drawers:read").await;
    let arguments = json!({ "drawer_id": drawer.id });
    let web_url = format!("http://localhost:8080/drawers/{}", drawer.id);
    let series_url = format!("{web_url}/values?key=odometer");
    let summary = json!({
        "drawer_id": drawer.id, "drawer_name": "Books", "web_url": web_url,
        "charts": [
            {
                "label": "Cost <b>", "unit": "EUR", "kind": "line", "count": 2,
                "first_at": "2026-01-05", "last_at": "2026-03-09", "lowest": 80.5, "highest": 200.0,
                "outside": 0, "has_more": false, "web_url": web_url,
            },
            {
                "label": "Odometer", "unit": "km", "kind": "bar", "count": 2,
                "first_at": "2026-01-05", "last_at": "2026-01-06T10:30", "lowest": 100.0,
                "highest": 200.0, "outside": 1, "has_more": false, "web_url": series_url,
            },
        ],
    });
    assert_eq!(client.ok(TOOL, arguments.clone()).await, summary);

    let result = client.modern().call(TOOL, arguments).await;
    let view = &result["_meta"][KEY];
    assert_eq!(
        [&view["drawer_name"], &view["web_url"]],
        ["Books", &*web_url]
    );
    let [cost, odometer] = &view["figures"].as_array().unwrap()[..] else {
        panic!("{view}");
    };
    assert_eq!([&cost["label"], &cost["kind"]], ["Cost <b>", "line"]);
    assert_eq!(cost["chart"]["lines"], json!([[null, [0, 1]]]));
    assert!(cost["chart"]["baseline"].is_null());
    // The newest first, as text: the page never reads it as HTML.
    let oil = &cost["chart"]["points"][1];
    assert_eq!(oil["about"], "80.5 EUR\n5 Jan 2026\n<i>Oil");
    assert_eq!([&oil["x"], &oil["value"]], [0.0, 80.5]);

    let link = [&odometer["kind"], &odometer["series_url"]];
    assert_eq!(link, ["bar", &*series_url]);
    assert_eq!(odometer["chart"]["lines"], json!([]));
    assert!(odometer["chart"]["baseline"].is_number());
    assert_eq!(odometer["chart"]["points"][0]["is_outside"], true);
}

#[tokio::test]
async fn a_chart_without_a_unit_has_the_one_of_its_field() {
    let family = Family::new().await;
    let field = json!({ "key": "cost", "label": "Cost", "kind": "number", "unit": "EUR" });
    let spec = json!({
        "layout": "list",
        "fields": [field, { "key": "day", "label": "Day", "kind": "date" }],
        "charts": [
            { "field": "cost", "by": "due_on" },
            { "field": "cost", "by": "day", "unit": "euro" },
        ],
    });
    let drawer = new_drawer(&family, &family.owner, Private, from_value(spec).unwrap()).await;
    let new = ItemUpdate {
        title: Some("Oil".to_owned()),
        due_on: Some("2026-01-05".to_owned()),
        ..fields(&[("cost", "80"), ("day", "2026-01-05")])
    };
    add(&family, &family.owner, &drawer.id, new).await;
    let client = Client::new(&family.app, &family.owner, "drawers:read").await;
    let summary = client.ok(TOOL, json!({ "drawer_id": drawer.id })).await;
    let units = summary["charts"].as_array().unwrap().iter();
    let units: Vec<_> = units.map(|chart| &chart["unit"]).collect();
    assert_eq!(units, ["EUR", "euro"]);
}

#[tokio::test]
async fn charts_have_only_the_values_between_their_days() {
    let family = Family::new().await;
    let client = Client::new(&family.app, &family.owner, "drawers:read").await;
    let range = json!({ "from": "2025-01-01", "to": "2026-12-31" });
    // The count, the first and the last time of the odometer, then of the cost.
    for (days, expected) in [
        (
            range,
            json!([
                [4, "2025-01-01", "2026-12-31T23:59"],
                [2, "2025-01-01", "2026-12-31"],
            ]),
        ),
        (
            json!({ "from": "2025-01-01" }),
            json!([
                [5, "2025-01-01", "2027-01-01"],
                [3, "2025-01-01", "2027-01-01"]
            ]),
        ),
        (
            json!({ "to": "2026-12-31" }),
            json!([
                [5, "2024-12-31T23:59", "2026-12-31T23:59"],
                [3, "2024-12-31", "2026-12-31"],
            ]),
        ),
        (
            json!({ "from": "2026-12-31", "to": "2026-12-31" }),
            json!([
                [2, "2026-12-31", "2026-12-31T23:59"],
                [1, "2026-12-31", "2026-12-31"],
            ]),
        ),
        (json!({ "from": "2028-01-01" }), json!([])),
    ] {
        let mut charts = [
            json!({ "series": "odometer" }),
            json!({ "field": "cost", "by": "due_on" }),
        ];
        for chart in &mut charts {
            let days = days.as_object().unwrap().clone();
            chart.as_object_mut().unwrap().extend(days);
        }
        let drawer = garage(&family, Private, json!(charts)).await;
        let times = [
            "2024-12-31T23:59",
            "2025-01-01",
            "2025-01-01T08:30",
            "2026-12-31",
            "2026-12-31T23:59",
            "2027-01-01",
        ];
        save(&family, &drawer, "Car", times.map(|at| km(at, 1.0)).into()).await;
        for day in ["2024-12-31", "2025-01-01", "2026-12-31", "2027-01-01"] {
            let new = ItemUpdate {
                title: Some("Tires".to_owned()),
                due_on: Some(day.to_owned()),
                ..fields(&[("cost", "80")])
            };
            add(&family, &family.owner, &drawer.id, new).await;
        }
        let summary = client.ok(TOOL, json!({ "drawer_id": drawer.id })).await;
        let shown = summary["charts"].as_array().unwrap().iter();
        let shown = shown.map(|one| json!([one["count"], one["first_at"], one["last_at"]]));
        assert_eq!(json!(shown.collect::<Vec<_>>()), expected, "{days}");
    }
}

#[tokio::test]
async fn values_after_the_last_day_do_not_count_for_the_limit() {
    let family = Family::new().await;
    let charts = json!([{ "series": "odometer", "to": "2025-12-31" }]);
    let drawer = garage(&family, Private, charts).await;
    let later = (0..200).map(|index| {
        let at = format!("2026-01-05T{:02}:{:02}", index / 60, index % 60);
        km(&at, 2.0)
    });
    save(&family, &drawer, "Van", later.collect()).await;
    let car = vec![km("2025-12-31T08:30", 1.0), km("2026-01-01", 2.0)];
    save(&family, &drawer, "Car", car).await;

    let client = Client::new(&family.app, &family.owner, "drawers:read").await;
    let summary = client.ok(TOOL, json!({ "drawer_id": drawer.id })).await;
    let chart = &summary["charts"][0];
    assert_eq!(chart["count"], 1);
    assert_eq!(chart["has_more"], false);
}

#[tokio::test]
async fn refusal_says_nothing_to_the_page() {
    let family = Family::new().await;
    let drawer = garage(&family, Private, json!([{ "series": "odometer" }])).await;
    save(&family, &drawer, "Car", vec![km("2026-01-05", 1.0)]).await;
    for (actor, scopes, reason) in [
        (&family.member, "drawers:read", "does not exist"),
        (&family.admin, "drawers:read", "does not exist"),
        (&family.owner, "notes:read", ""),
    ] {
        let client = Client::new(&family.app, actor, scopes).await;
        let refused = client.call(TOOL, json!({ "drawer_id": drawer.id })).await;
        assert_eq!(refused["isError"], true, "{refused}");
        assert!(refused["_meta"][KEY].is_null(), "{refused}");
        let message = refused["content"][0]["text"].as_str().unwrap();
        assert!(message.contains(reason), "{message}");
    }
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
