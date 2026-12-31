//! The charts that a drawer shows on its page.

use std::slice::from_ref;

use axum::http::StatusCode;
use mydrawers::drawers::{
    Error, charts, items,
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
    let new = NewValue {
        unit: unit.to_owned(),
        ..km("2026-01-05", 45_200.0)
    };
    save_all(site, drawer, item, label, vec![new]).await;
}

/// In the series `odometer`.
fn km(measured_at: &str, value: f64) -> NewValue {
    NewValue {
        key: "odometer".to_owned(),
        unit: "km".to_owned(),
        measured_at: measured_at.to_owned(),
        value,
        ..NewValue::default()
    }
}

async fn save_all(site: &Site, drawer: &Drawer, item: &str, label: &str, new: Vec<NewValue>) {
    let (db, owner) = (site.family.db(), &site.family.owner);
    let version = items::read(db, owner, item).await.unwrap().version;
    let series = NewSeries {
        key: "odometer".to_owned(),
        label: label.to_owned(),
    };
    let saved = values::save(db, owner, &drawer.id, item, version, vec![series], new).await;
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
async fn a_chart_of_a_series_has_only_the_newest_values() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let view_spec = spec("number", "date", json!([{ "series": "odometer" }]));
    let drawer = new_drawer(family, owner, Shared, view_spec).await;
    let car = add(family, owner, &drawer.id, titled("Car")).await;
    let path = format!("/drawers/{}", drawer.id);
    let minute = |index: u32| {
        km(
            &format!("2026-01-05T{:02}:{:02}", index / 60, index % 60),
            1.0,
        )
    };

    let first = (0..200).map(minute).collect();
    save_all(&site, &drawer, &car.id, "Odometer", first).await;
    let page = site.page(&path, &site.member).await;
    assert_eq!(count(&page, "data-time="), 200);
    assert!(!page.contains("Only the newest"));
    save_all(&site, &drawer, &car.id, "Odometer", vec![minute(200)]).await;
    let page = site.page(&path, &site.member).await;
    assert_eq!(count(&page, "data-time="), 200);
    assert!(page.contains("Only the newest 200 values are shown."));
    assert!(page.contains("from 5 Jan 2026, 00:01 to 5 Jan 2026, 03:20."));
}

#[tokio::test]
async fn bars_go_up_or_down_from_zero() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let charts = json!([
        { "field": "cost", "by": "service_date", "kind": "bar" },
        { "series": "odometer", "kind": "bar" },
        cost_by("due_on"),
    ]);
    let drawer = new_drawer(family, owner, Shared, spec("number", "date", charts)).await;
    for (title, day, cost) in [
        (HOSTILE, "2026-01-01", "100"),
        ("Free", "2026-01-02", "0"),
        ("Refund", "2026-01-03", "-50"),
    ] {
        let new = ItemUpdate {
            due_on: Some(day.to_owned()),
            ..service_on(title, day, cost)
        };
        let item = add(family, owner, &drawer.id, new).await;
        if title == "Free" {
            continue;
        }
        let outside = NewValue {
            high: Some(150.0),
            ..km("2026-01-06", 200.0)
        };
        let new = vec![km("2026-01-05", 100.0), outside];
        save_all(&site, &drawer, &item.id, "Odometer", new).await;
    }

    let page = site
        .page(&format!("/drawers/{}", drawer.id), &site.member)
        .await;
    assert_clean("bars", &page);
    let figures: Vec<_> = page.split("<figure").skip(1).collect();
    assert_eq!(figures.len(), 3);
    for (figure, bars) in [(figures[0], 3), (figures[1], 4)] {
        assert_eq!(count(figure, " data-kind=\"bar\""), 1);
        assert_eq!(count(figure, "aria-label=\"Bar chart from "), 1);
        assert_eq!(count(figure, " data-baseline/>"), 1);
        assert_eq!(count(figure, " data-bar/>"), bars);
        assert_eq!(count(figure, "data-time="), bars);
        assert!(!figure.contains("<polyline") && !figure.contains("Line chart"));
    }
    // The newest first: down, without a height, and up.
    for place in [
        "x1=\"100%\" x2=\"100%\" y1=\"65.15%\" y2=\"95.45%\"",
        "x1=\"50%\" x2=\"50%\" y1=\"65.15%\" y2=\"65.15%\"",
        "x1=\"0%\" x2=\"0%\" y1=\"65.15%\" y2=\"4.55%\"",
    ] {
        assert_eq!(count(figures[0], place), 1, "{place}: {page}");
    }
    // Each item has its color, but red is stronger.
    assert!(figures[1].contains("aria-label=\"Colors of the items\""));
    assert_eq!(count(figures[1], "<g class=\"text-danger\""), 2);
    assert_eq!(count(figures[1], "<g class=\"text-chart-"), 2);
    // The same values with a line.
    assert_eq!(count(figures[2], "<polyline"), 1);
    assert!(figures[2].contains("aria-label=\"Line chart from "));
    for bars_only in ["data-kind", "data-bar", "data-baseline"] {
        assert!(!figures[2].contains(bars_only), "{bars_only}");
    }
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
        ("Not a number", "2026-01-12", "nan"),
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
    // Not only because the page reads the drawer first.
    let refused = charts::for_drawer(family.db(), &family.member, &drawer.id).await;
    assert!(matches!(refused, Err(Error::NotFound(_))));
}
