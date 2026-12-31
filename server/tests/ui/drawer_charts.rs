//! The charts that a drawer shows on its page.

use std::slice::from_ref;

use axum::http::StatusCode;
use mydrawers::drawers::{
    items,
    model::{
        Drawer, DrawerUpdate, ItemUpdate, ViewSpec,
        Visibility::{Private, Shared},
    },
    service, trash,
    values::{
        self,
        model::{NewSeries, NewValue},
    },
};
use serde_json::{Value, from_value, json};

use crate::{
    common::{
        drawers::{add, fields, new_drawer, titled},
        text,
    },
    markup::{HOSTILE, assert_clean},
    site::Site,
};

const SCRIPTS: [&str; 2] = ["/static/chart-view.js?v=", "/static/chart.js?v="];

/// Of a drawer for services, whose `cost` and `service_date` have these kinds.
fn spec(cost: &str, service_date: &str, charts: Value) -> ViewSpec {
    let spec = json!({
        "layout": "list",
        "fields": [
            { "key": "cost", "label": "Cost", "kind": cost },
            { "key": "service_date", "label": "Service date", "kind": service_date },
        ],
        "charts": charts,
    });
    from_value(spec).unwrap()
}

fn cost_by(by: &str) -> Value {
    json!({ "field": "cost", "by": by, "unit": "EUR" })
}

fn service_on(title: &str, day: &str, cost: &str) -> ItemUpdate {
    ItemUpdate {
        title: Some(title.to_owned()),
        ..fields(&[("cost", cost), ("service_date", day)])
    }
}

/// One value on 5 January 2026, in the series `odometer`, which gets this label.
async fn save(site: &Site, drawer: &Drawer, item: &str, label: &str, unit: &str) {
    let (db, owner) = (site.family.db(), &site.family.owner);
    let version = items::read(db, owner, item).await.unwrap().version;
    let series = NewSeries {
        key: "odometer".to_owned(),
        label: label.to_owned(),
    };
    let new = NewValue {
        key: "odometer".to_owned(),
        unit: unit.to_owned(),
        measured_at: "2026-01-05".to_owned(),
        value: 45_200.0,
        ..NewValue::default()
    };
    let (series, new) = (vec![series], vec![new]);
    let saved = values::save(db, owner, &drawer.id, item, version, series, new).await;
    saved.unwrap();
}

fn count(page: &str, part: &str) -> usize {
    page.matches(part).count()
}

fn assert_no_charts(name: &str, page: &str) {
    assert!(!page.contains("<figure"), "{name}");
    assert!(
        SCRIPTS.iter().all(|script| !page.contains(script)),
        "{name}"
    );
}

#[tokio::test]
async fn a_drawer_shows_its_charts_above_its_items() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let charts = json!([
        cost_by("service_date"),
        { "series": "odometer" },
        { "field": "cost", "by": "due_on", "kind": "bar" },
    ]);
    let drawer = new_drawer(family, owner, Shared, spec("number", "date", charts)).await;
    let path = format!("/drawers/{}", drawer.id);
    assert_no_charts("empty", &site.page(&path, &site.member).await);

    let oil = add(
        family,
        owner,
        &drawer.id,
        service_on("Oil", "2026-01-05", "80.5"),
    );
    let oil = oil.await;
    let brakes = service_on("Brakes", "2026-03-09", "200");
    add(family, owner, &drawer.id, brakes).await;
    // The series does not exist yet, and nothing has `due_on`.
    let page = site.page(&path, &site.member).await;
    assert_eq!(count(&page, "<figure"), 1);

    let filters = ItemUpdate {
        due_on: Some("2026-02-01".to_owned()),
        ..service_on("Filters", "2026-02-01", "30")
    };
    add(family, owner, &drawer.id, filters).await;
    save(&site, &drawer, &oil.id, "Odometer", "km").await;
    let page = site.page(&path, &site.member).await;
    assert_clean("charts", &page);
    let figures: Vec<_> = page.split("<figure").skip(1).collect();
    assert_eq!(figures.len(), 3);
    assert_eq!(count(&page, " data-chart>"), 3);
    for script in SCRIPTS {
        assert_eq!(count(&page, script), 1, "{script}");
    }
    let by_date = figures[0];
    assert!(by_date.contains("Cost, in EUR"));
    assert!(
        by_date.contains("from 5 Jan 2026 to 9 Mar 2026. Lowest 30, highest 200, last 200 EUR.")
    );
    assert!(by_date.contains("<title>80.5 EUR\n5 Jan 2026\nOil</title>"));
    // One line for all the items.
    assert_eq!(count(by_date, "<polyline"), 1);
    assert_eq!(count(by_date, "data-time="), 3);
    let link = format!("href=\"{path}/values?key=odometer\">Odometer</a>, in km");
    assert!(figures[1].contains(&link), "{page}");
    assert!(figures[1].contains("<title>45200 km\n5 Jan 2026</title>"));
    // Without a unit.
    assert!(figures[2].contains("last 30."), "{page}");
    assert!(figures[2].contains("<title>30\n1 Feb 2026</title>"));
    assert!(!page.contains("in the table below"));
    let first_item = page.find(&format!("href=\"{path}/items/")).unwrap();
    assert!(page.rfind("</figure>").unwrap() < first_item);

    for query in ["?q=Oil", "?q=missing", "?page=2"] {
        let page = site.page(&format!("{path}{query}"), &site.member).await;
        assert_no_charts(query, &page);
    }
    let too_long = format!("{path}?q={}", "a".repeat(201));
    let refused = site.get(&too_long, &site.member).await;
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_no_charts("refused", &text(refused).await);
}

#[tokio::test]
async fn a_chart_has_more_items_than_the_page() {
    let site = Site::new().await;
    let (db, owner) = (site.family.db(), &site.family.owner);
    let view_spec = spec("number", "date", json!([cost_by("due_on")]));
    let drawer = new_drawer(&site.family, owner, Shared, view_spec).await;
    let path = format!("/drawers/{}", drawer.id);
    let add_many = async |count: usize| {
        let new = (0..count).map(|index| ItemUpdate {
            title: Some(format!("Service {index}")),
            due_on: Some("2026-01-05".to_owned()),
            ..fields(&[("cost", "10")])
        });
        let created = items::create(db, owner, &drawer.id, new.collect()).await;
        created.unwrap();
    };

    for _ in 0..3 {
        add_many(50).await;
    }
    let page = site.page(&path, &site.owner).await;
    assert_eq!(count(&page, &format!("href=\"{path}/items/")), 100);
    assert_eq!(count(&page, "data-time="), 150);
    add_many(50).await;
    let page = site.page(&path, &site.owner).await;
    assert_eq!(count(&page, "data-time="), 200);
    assert!(!page.contains("Only the newest"));
    add_many(1).await;
    let page = site.page(&path, &site.owner).await;
    assert_eq!(count(&page, "data-time="), 200);
    assert!(page.contains("Only the newest 200 values are shown."));
}

#[tokio::test]
async fn a_chart_has_only_real_numbers_and_dates() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let (db, before) = (family.db(), spec("text", "text", json!([])));
    let drawer = new_drawer(family, owner, Shared, before).await;
    for (title, day, cost) in [
        ("Good", "2026-01-05", "80"),
        ("Free", "2026-01-06", "0"),
        ("Words", "2026-01-07", "about 90"),
        ("Infinite", "2026-01-08", "inf"),
        ("Not a day", "2026-02-30", "91"),
        ("Short day", "2026-1-9", "92"),
        ("Undated", "", "93"),
        ("Without a cost", "2026-01-10", ""),
    ] {
        add(family, owner, &drawer.id, service_on(title, day, cost)).await;
    }
    let gone = service_on("Gone", "2026-01-11", "94");
    let gone = add(family, owner, &drawer.id, gone).await;
    add(family, owner, &drawer.id, titled("Empty")).await;
    // The fields get their kinds after they were filled in.
    let after = DrawerUpdate {
        view_spec: Some(spec("number", "date", json!([cost_by("service_date")]))),
        ..DrawerUpdate::default()
    };
    let updated = service::update(db, owner, &drawer.id, drawer.version, after).await;
    updated.unwrap();
    let moved = trash::put_items(db, owner, &drawer.id, from_ref(&gone.id)).await;
    assert_eq!(moved.unwrap(), 1);

    let path = format!("/drawers/{}", drawer.id);
    let page = site.page(&path, &site.member).await;
    assert_eq!(count(&page, "data-time="), 2, "{page}");
    assert!(page.contains("<title>0 EUR\n6 Jan 2026\nFree</title>"));
    assert!(page.contains("<title>80 EUR\n5 Jan 2026\nGood</title>"));
}

#[tokio::test]
async fn charts_are_only_for_those_who_see_the_drawer_and_show_text_as_text() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let (label, unit) = (
        "\"'><script>x</script><b style=\"x\">",
        "\"><b style=\"x\">",
    );
    let mut view_spec = spec(
        "number",
        "date",
        json!([
            { "field": "cost", "by": "service_date", "unit": unit },
            { "series": "odometer" },
        ]),
    );
    view_spec.fields[0].label = label.to_owned();
    let drawer = new_drawer(family, owner, Private, view_spec).await;
    for day in ["2026-01-05", "2026-01-06"] {
        let item = add(family, owner, &drawer.id, service_on(HOSTILE, day, "1")).await;
        save(&site, &drawer, &item.id, label, unit).await;
    }

    let path = format!("/drawers/{}", drawer.id);
    let page = site.page(&path, &site.owner).await;
    assert_clean("hostile", &page);
    assert_eq!(count(&page, "<figure"), 2);
    let figures = page.split("<figure").skip(1);
    for figure in figures {
        let (figure, _) = figure.split_once("</figure>").unwrap();
        assert!(figure.contains("&#60;script&#62;x"));
        assert!(figure.contains(", in &#34;&#62;&#60;b"));
        assert!(figure.contains("&#60;script&#62;alert"));
    }
    for cookie in [&site.member, &site.admin] {
        let refused = site.get(&path, cookie).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    }
}
