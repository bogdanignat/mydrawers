//! The charts that a drawer shows on its page.

use std::slice::from_ref;

use axum::http::StatusCode;
use mydrawers::drawers::{
    Error, charts, items,
    model::{
        DrawerUpdate, Item, ItemUpdate, ViewSpec,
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
    common::drawers::{add, fields, new_drawer},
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

fn service_on(title: &str, day: &str, cost: &str) -> ItemUpdate {
    ItemUpdate {
        title: Some(title.to_owned()),
        ..fields(&[("cost", cost), ("service_date", day)])
    }
}

/// One value on 5 January 2026, in the series `odometer`, which gets this label.
async fn save(site: &Site, item: &Item, label: &str, unit: &str) {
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
    let (db, owner) = (site.family.db(), &site.family.owner);
    let (drawer, version) = (&item.drawer_id, item.version);
    let saved = values::save(
        db,
        owner,
        drawer,
        &item.id,
        version,
        vec![series],
        vec![new],
    );
    saved.await.unwrap();
}

fn count(page: &str, part: &str) -> usize {
    page.matches(part).count()
}

#[tokio::test]
async fn a_drawer_shows_lines_and_bars_above_its_items() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let charts = json!([
        { "field": "cost", "by": "service_date", "unit": "EUR" },
        { "field": "cost", "by": "due_on", "kind": "bar" },
        { "series": "odometer", "kind": "bar" },
    ]);
    let drawer = new_drawer(family, owner, Shared, spec("number", "date", charts)).await;
    let path = format!("/drawers/{}", drawer.id);
    let assert_no_charts = async |query: &str| {
        let page = site.page(&format!("{path}{query}"), &site.member).await;
        for part in ["<figure", SCRIPTS[0], SCRIPTS[1]] {
            assert!(!page.contains(part), "{query}: {part}");
        }
    };
    assert_no_charts("").await;

    for (day, cost) in [
        ("2026-01-05", "80.5"),
        ("2026-02-01", "-30"),
        ("2026-03-09", "200"),
    ] {
        let new = ItemUpdate {
            due_on: Some(day.to_owned()),
            ..service_on("Oil", day, cost)
        };
        let item = add(family, owner, &drawer.id, new).await;
        save(&site, &item, "Odometer", "km").await;
    }
    let page = site.page(&path, &site.member).await;
    assert_clean("charts", &page);
    for script in SCRIPTS {
        assert_eq!(count(&page, script), 1, "{script}");
    }
    let first_item = page.find(&format!("href=\"{path}/items/")).unwrap();
    assert!(page.rfind("</figure>").unwrap() < first_item);

    let figures: Vec<_> = page.split("<figure").skip(1).collect();
    let [by_service, by_due, odometer] = figures[..] else {
        panic!("{page}");
    };
    for (figure, lines, bars) in [(by_service, 1, 0), (by_due, 0, 3), (odometer, 0, 3)] {
        assert_eq!(count(figure, "data-time="), 3);
        assert_eq!(count(figure, "<polyline"), lines);
        assert_eq!(count(figure, " data-bar/>"), bars);
        for once in [" data-kind=\"bar\"", " data-baseline/>"] {
            assert_eq!(count(figure, once), usize::from(bars > 0), "{once}");
        }
    }
    assert!(by_service.contains("<title>80.5 EUR\n5 Jan 2026\nOil</title>"));
    let link = format!("href=\"{path}/values?key=odometer\">Odometer</a>, in km");
    assert!(odometer.contains(&link), "{page}");

    for query in ["?q=Oil", "?page=2"] {
        assert_no_charts(query).await;
    }
}

#[tokio::test]
async fn a_chart_has_more_items_than_the_page_but_only_the_newest() {
    let site = Site::new().await;
    let (db, owner) = (site.family.db(), &site.family.owner);
    let charts = json!([{ "field": "cost", "by": "service_date" }]);
    let view_spec = spec("number", "date", charts);
    let drawer = new_drawer(&site.family, owner, Shared, view_spec).await;
    let path = format!("/drawers/{}", drawer.id);

    let mut total = 0;
    for (day, added) in (1..).zip([1, 49, 50, 50, 50, 1]) {
        let new = (0..added).map(|_| service_on("Oil", &format!("2026-01-0{day}"), "10"));
        let created = items::create(db, owner, &drawer.id, new.collect()).await;
        total += created.unwrap().len();
        let page = site.page(&path, &site.owner).await;
        let items = count(&page, &format!("href=\"{path}/items/"));
        assert_eq!(items, total.min(100));
        assert_eq!(count(&page, "data-time="), total.min(200));
        let has_more = total > 200;
        let notice = page.contains("Only the newest 200 values are shown.");
        assert_eq!(notice, has_more, "{total}");
        // The only item of the first day is the one left out.
        let first_day = 1 + usize::from(has_more);
        let days = format!("from {first_day} Jan 2026 to {day} Jan 2026.");
        assert!(page.contains(&days), "{total}: {days}");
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
        ("Not a number", "2026-01-09", "nan"),
        ("Without a cost", "2026-01-10", ""),
        ("Not a day", "2026-02-30", "91"),
        ("Undated", "", "92"),
    ] {
        add(family, owner, &drawer.id, service_on(title, day, cost)).await;
    }
    let gone = service_on("Gone", "2026-01-11", "93");
    let gone = add(family, owner, &drawer.id, gone).await;
    let moved = trash::put_items(db, owner, &drawer.id, from_ref(&gone.id)).await;
    assert_eq!(moved.unwrap(), 1);
    // The fields get their kinds after they were filled in.
    let charts = json!([{ "field": "cost", "by": "service_date", "unit": "EUR" }]);
    let after = DrawerUpdate {
        view_spec: Some(spec("number", "date", charts)),
        ..DrawerUpdate::default()
    };
    let updated = service::update(db, owner, &drawer.id, drawer.version, after).await;
    updated.unwrap();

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
    let label = "\"'><script>x</script><b style=\"x\">";
    let unit = "\"><b style=\"x\">";
    let charts = json!([
        { "field": "cost", "by": "service_date", "unit": unit },
        { "series": "odometer" },
    ]);
    let mut view_spec = spec("number", "date", charts);
    view_spec.fields[0].label = label.to_owned();
    let drawer = new_drawer(family, owner, Private, view_spec).await;
    for day in ["2026-01-05", "2026-01-06"] {
        let item = add(family, owner, &drawer.id, service_on(HOSTILE, day, "1")).await;
        save(&site, &item, label, unit).await;
    }

    let path = format!("/drawers/{}", drawer.id);
    let page = site.page(&path, &site.owner).await;
    assert_clean("hostile", &page);
    let figures: Vec<_> = page.split("<figure").skip(1).collect();
    assert_eq!(figures.len(), 2);
    for figure in figures {
        let (figure, _) = figure.split_once("</figure>").unwrap();
        assert_eq!(count(figure, "<polyline"), 1);
        // The label, the unit and the title of the item.
        for escaped in [
            "&#60;script&#62;x",
            ", in &#34;&#62;&#60;b",
            "&#60;script&#62;alert",
        ] {
            assert!(figure.contains(escaped), "{escaped}");
        }
    }
    for cookie in [&site.member, &site.admin] {
        let refused = site.get(&path, cookie).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    }
    // Not only because the page reads the drawer first.
    let refused = charts::for_drawer(family.db(), &family.member, &drawer.id).await;
    assert!(matches!(refused, Err(Error::NotFound(_))));
}
