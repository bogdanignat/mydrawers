//! The values of items on their pages, and the chart of a series.

use std::slice::from_ref;

use axum::http::StatusCode;
use mydrawers::drawers::{
    items,
    model::Visibility::{Private, Shared},
    trash,
    values::{
        self,
        model::{NewSeries, NewValue},
    },
};

use crate::{
    common::drawers::{add, titled},
    drawers::{UNKNOWN, books},
    markup::{HOSTILE, assert_clean},
    site::Site,
};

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

/// As the owner. The series that are missing get this label.
async fn save(site: &Site, drawer: &str, item: &str, label: &str, new: Vec<NewValue>) {
    let (db, owner) = (site.family.db(), &site.family.owner);
    let version = items::read(db, owner, item).await.unwrap().version;
    let mut keys: Vec<_> = new.iter().map(|value| value.key.clone()).collect();
    keys.dedup();
    let series = keys.into_iter().map(|key| NewSeries {
        key,
        label: label.to_owned(),
    });
    let saved = values::save(db, owner, drawer, item, version, series.collect(), new).await;
    saved.unwrap();
}

#[tokio::test]
async fn the_chart_has_the_right_scale_for_any_values() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "list").await;
    let values_path = format!("/drawers/{}/values", drawer.id);

    let first = km("2026-01-01", 100.0);
    save(&site, &drawer.id, &item.id, "Odometer", vec![first]).await;
    let page = site.page(&values_path, &site.member).await;
    assert!(page.contains("<circle cx=\"50%\" cy=\"50%\""));
    assert!(page.contains("text-anchor=\"middle\">1 Jan 2026</text>"));
    let scripts = ["/static/chart-view.js?v=", "/static/chart.js?v="];
    let scripts = scripts.map(|name| page.find(name));
    assert!(scripts[0].is_some() && scripts[0] < scripts[1]);
    assert!(!page.contains("<polyline"));

    // The time between them is on the chart too.
    let more = vec![km("2026-01-02", 200.0), km("2026-01-04T00:00", 300.0)];
    save(&site, &drawer.id, &item.id, "Odometer", more).await;
    let page = site.page(&values_path, &site.member).await;
    assert!(
        page.contains("points=\"100,4.55 33.33,50 0,95.45 \""),
        "{page}"
    );
    assert!(page.contains("from 1 Jan 2026 to 4 Jan 2026, 00:00. Lowest 100, highest 300"));
    for label in [
        ">100<",
        ">300<",
        ">1 Jan 2026<",
        ">2 Jan 2026<",
        ">4 Jan 2026<",
    ] {
        assert!(page.contains(&format!("{label}/text>")), "{label}");
    }

    let same = ["2026-01-01", "2026-01-02"].map(|day| NewValue {
        key: "tires".to_owned(),
        ..km(day, -1e308)
    });
    save(&site, &drawer.id, &item.id, "Tires", same.to_vec()).await;
    let page = site
        .page(&format!("{values_path}?key=tires"), &site.member)
        .await;
    assert!(page.contains("points=\"100,50 0,50 \""), "{page}");
    let largest = vec![NewValue {
        key: "tires".to_owned(),
        ..km("2026-01-03", 1e308)
    }];
    save(&site, &drawer.id, &item.id, "Tires", largest).await;
    let page = site
        .page(&format!("{values_path}?key=tires"), &site.member)
        .await;
    assert!(
        page.contains("points=\"100,4.55 50,95.45 0,95.45 \""),
        "{page}"
    );
    assert!(page.contains("data-value=\"1e308\"") && page.contains(">-5e307</text>"));
}

#[tokio::test]
async fn the_chart_tells_about_each_value() {
    let site = Site::new().await;
    let (drawer, car) = books(&site, Shared, "list").await;
    let van = add(&site.family, &site.family.owner, &drawer.id, titled("Van")).await;
    let path = format!("/drawers/{}/values", drawer.id);
    let tires = |value, note: String| NewValue {
        key: "tires".to_owned(),
        unit: "bar".to_owned(),
        low: Some(2.0),
        note: Some(note),
        ..km("2026-01-05T07:30", value)
    };
    let long = format!("Before the trip {}", "é".repeat(180));
    save(&site, &drawer.id, &car.id, "Tires", vec![tires(1.5, long)]).await;
    let page = site.page(&path, &site.member).await;
    let shown = format!("Before the trip {}…", "é".repeat(64));
    let about = format!("1.5 bar below\n5 Jan 2026, 07:30\nNormal: from 2\n{shown}");
    assert!(page.contains(&format!("<title>{about}</title>")), "{page}");
    // The normal values are above the chart.
    assert!(page.contains("data-low=\"2\"") && page.contains(">Normal: from 2<"));
    assert!(!page.contains("Shaded"));

    // At the same time, but the name of the item is needed now, and one line joins them.
    save(
        &site,
        &drawer.id,
        &van.id,
        "Tires",
        vec![tires(2.0, "Cold".to_owned())],
    )
    .await;
    let page = site.page(&path, &site.member).await;
    assert!(page.contains("Normal: from 2\nVan\nCold</title>"), "{page}");
    assert!(page.contains(">Shaded: normal values, from 2<"));
    assert_eq!(page.matches("<polyline").count(), 1);
    assert_eq!(page.matches("data-time=").count(), 2);
}

#[tokio::test]
async fn only_the_newest_values_are_shown() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "list").await;
    for hour in 0..9 {
        let minutes = (0..60).map(|minute| km(&format!("2026-01-05T{hour:02}:{minute:02}"), 1.0));
        save(&site, &drawer.id, &item.id, "Odometer", minutes.collect()).await;
    }
    let path = format!("/drawers/{}/values", drawer.id);
    let page = site.page(&path, &site.owner).await;
    assert!(page.contains("Only the newest 500 "));
    assert!(page.contains("5 Jan 2026, 00:40<") && !page.contains("5 Jan 2026, 00:39<"));
}

/// The text of each cell in the first table of the page.
fn table(page: &str) -> Vec<Vec<String>> {
    let (_, table) = page.split_once("<table").unwrap();
    let (table, _) = table.split_once("</table>").unwrap();
    let text = |cell: &str| {
        let texts = cell.split('<').filter_map(|tag| tag.split_once('>'));
        let text: String = texts.map(|(_, text)| text).collect();
        text.trim().to_owned()
    };
    let rows = table.split("<tr").skip(1).map(|row| {
        let cells = row.split("<t").filter(|tag| tag.starts_with(['h', 'd']));
        cells.map(text).collect()
    });
    rows.collect()
}

#[tokio::test]
async fn an_item_shows_its_values_over_time() {
    let site = Site::new().await;
    let (drawer, car) = books(&site, Shared, "list").await;
    let van = add(&site.family, &site.family.owner, &drawer.id, titled("Van")).await;
    let fuel = NewValue {
        key: "fuel".to_owned(),
        unit: "l".to_owned(),
        high: Some(8.0),
        ..km("2026-01-08T07:30", 9.0)
    };
    let tires = |day, value, note: Option<&str>| NewValue {
        key: "tires".to_owned(),
        unit: "bar".to_owned(),
        low: Some(2.0),
        high: Some(3.0),
        note: note.map(str::to_owned),
        ..km(day, value)
    };
    let odometer = [
        km("2026-01-05", 100.0),
        km("2026-01-06", 200.0),
        km("2026-01-08T07:30", 400.0),
    ];
    let tires = vec![
        tires("2026-01-06", 1.5, Some("Before the trip")),
        tires("2026-01-07", 2.5, None),
    ];
    save(&site, &drawer.id, &car.id, "Tires", tires).await;
    save(&site, &drawer.id, &car.id, "Odometer", odometer.to_vec()).await;
    save(&site, &drawer.id, &car.id, "Fuel", vec![fuel]).await;
    let other = vec![km("2026-01-07", 777.0), km("2026-01-09", 888.0)];
    save(&site, &drawer.id, &van.id, "Odometer", other).await;

    let path = format!("/drawers/{}/items/{}", drawer.id, car.id);
    let page = site.page(&path, &site.member).await;
    let days = [
        "8 Jan 2026, 07:30",
        "7 Jan 2026",
        "6 Jan 2026",
        "5 Jan 2026",
    ];
    assert_eq!(
        table(&page),
        [
            [
                "Name",
                "Normal (newest)",
                days[0],
                days[1],
                days[2],
                days[3]
            ],
            ["Fuel l", "up to 8", "9 above", "", "", ""],
            ["Odometer km", "", "400", "", "200", "100"],
            ["Tires bar", "2 to 3", "", "2.5", "1.5 below *", ""],
        ]
    );
    assert!(page.contains("A value with * has a note.") && !page.contains("Before the trip"));
    assert!(!page.contains("Only the newest"));
    let values = format!("href=\"/drawers/{}/values?key=", drawer.id);
    let filtered = format!("{values}odometer&#38;item={}\"", car.id);
    assert!(page.contains(&filtered) && page.contains(&format!("{values}fuel\"")));
}

#[tokio::test]
async fn values_from_one_time_are_a_simple_table() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "list").await;
    let tires = NewValue {
        key: "tires".to_owned(),
        unit: "bar".to_owned(),
        low: Some(2.0),
        note: Some("Cold".to_owned()),
        ..km("2026-01-05", 1.5)
    };
    save(&site, &drawer.id, &item.id, "Tires", vec![tires]).await;
    let odometer = vec![km("2026-01-05", 100.0)];
    save(&site, &drawer.id, &item.id, "Odometer", odometer).await;

    let path = format!("/drawers/{}/items/{}", drawer.id, item.id);
    let page = site.page(&path, &site.member).await;
    assert_eq!(
        table(&page),
        [
            ["Name", "Value", "Normal", "Measured", "Note"],
            ["Odometer", "100 km", "", "5 Jan 2026", ""],
            ["Tires", "1.5 bar", "from 2 below", "5 Jan 2026", "Cold"],
        ]
    );
}

#[tokio::test]
async fn the_values_of_one_item_are_shown_alone() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let (drawer, car) = books(&site, Private, "list").await;
    let van = add(family, owner, &drawer.id, titled(HOSTILE)).await;
    let gone = add(family, owner, &drawer.id, titled("Gone")).await;
    let (_, elsewhere) = books(&site, Private, "list").await;
    let fuel = NewValue {
        key: "fuel".to_owned(),
        ..km("2026-01-05", 9.0)
    };
    save(&site, &drawer.id, &car.id, "Fuel", vec![fuel]).await;
    for (item, first) in [(&car, 100.0), (&van, 500.0), (&gone, 900.0)] {
        let new = vec![km("2026-01-05", first), km("2026-01-06", first + 1.0)];
        save(&site, &drawer.id, &item.id, "Odometer", new).await;
    }
    let moved = trash::put_items(family.db(), owner, &drawer.id, from_ref(&gone.id)).await;
    assert_eq!(moved.unwrap(), 1);

    let path = format!("/drawers/{}/values", drawer.id);
    let odometer = format!("{path}?key=odometer");
    let page = site.page(&odometer, &site.owner).await;
    assert_eq!(page.matches("<polyline").count(), 2);
    assert!(!page.contains("Show all items"));
    assert_clean("all items", &page);
    let about = "<title>500 km\n5 Jan 2026\n&#34;&#39;&#62;&#60;script&#62;";
    assert!(page.contains(about), "{page}");

    let page = site
        .page(&format!("{odometer}&item={}", van.id), &site.owner)
        .await;
    assert_clean("filtered", &page);
    assert!(page.contains("Odometer: &#34;&#39;&#62;&#60;script&#62;"));
    assert_eq!(page.matches("<polyline").count(), 1);
    assert!(page.contains(">501 km<") && !page.contains(">101 km<"));
    assert!(page.contains(&format!("href=\"{odometer}\">Show all items<")));
    let kept = format!("name=\"item\" value=\"{}\"", van.id);
    assert!(page.contains(&kept) && page.contains("<option value=\"fuel\""));

    let without = format!("{path}?key=fuel&item={}", van.id);
    let page = site.page(&without, &site.owner).await;
    assert!(page.contains("This item has no values in this series."));
    assert!(!page.contains("<figure") && !page.contains("<table"));

    for (item, cookie) in [
        (UNKNOWN, &site.owner),
        ("", &site.owner),
        (&elsewhere.id, &site.owner),
        (&gone.id, &site.owner),
        (&car.id, &site.member),
    ] {
        let refused = site.get(&format!("{odometer}&item={item}"), cookie).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{item}");
    }
}

#[tokio::test]
async fn a_few_items_have_colors_and_a_legend() {
    let site = Site::new().await;
    let (drawer, car) = books(&site, Shared, "list").await;
    let path = format!("/drawers/{}/values", drawer.id);
    let history = |last, high| {
        let last = NewValue {
            high,
            ..km("2026-01-06", last)
        };
        vec![km("2026-01-05", 1.0), last]
    };
    save(
        &site,
        &drawer.id,
        &car.id,
        "Odometer",
        history(2.0, Some(1.5)),
    )
    .await;
    let page = site.page(&path, &site.member).await;
    assert!(!page.contains("text-chart-") && !page.contains("Colors of the items"));

    for count in 2..=7 {
        let van = format!("Van {count}");
        let new = titled(if count == 2 { HOSTILE } else { &van });
        let item = add(&site.family, &site.family.owner, &drawer.id, new).await;
        save(&site, &drawer.id, &item.id, "Odometer", history(3.0, None)).await;
        let page = site.page(&path, &site.member).await;
        assert_clean("colors", &page);
        // Red is stronger than the color of the item.
        assert_eq!(page.matches("<g class=\"text-danger\"").count(), 1);
        assert_eq!(page.matches("<polyline").count(), count);
        if count == 7 {
            assert!(!page.contains("text-chart-") && !page.contains("Colors of the items"));
            continue;
        }
        assert_eq!(
            page.matches("<g class=\"text-chart-").count(),
            count * 2 - 1
        );
        let (_, legend) = page
            .split_once("aria-label=\"Colors of the items\"")
            .unwrap();
        let (legend, _) = legend.split_once("</ul>").unwrap();
        assert_eq!(legend.matches("bg-current text-chart-").count(), count);
        let points = page.split("data-time=").skip(1);
        let points: Vec<_> = points.map(|one| one.split("</title>").next()).collect();
        for color in 1..=count {
            // The title next to a color is that of the points on the line with the same color.
            let dot = format!("text-chart-{color}\"></span>");
            let (_, title) = legend.split_once(&dot).unwrap();
            let title = title.split(['<', '>']).nth(2).unwrap();
            let line = format!("<polyline class=\"text-chart-{color}\"");
            assert_eq!(page.matches(&line).count(), 1, "{count}: {color}");
            let (_, line) = page.split_once(&line).unwrap();
            let (_, line) = line.split_once("data-line=\"").unwrap();
            let (line, _) = line.split_once('"').unwrap();
            let indexes: Vec<usize> = line
                .split_whitespace()
                .map(|i| i.parse().unwrap())
                .collect();
            assert_eq!(indexes.len(), 2, "{count}: {color}");
            for index in indexes {
                let about = points[index].unwrap();
                assert!(about.ends_with(&format!("\n{title}")), "{title}: {about}");
            }
        }
        assert!(legend.contains(&format!(">{}<", car.content.title)));
        assert!(legend.contains(">&#34;&#39;&#62;&#60;script&#62;alert(1)"));
    }
}

#[tokio::test]
async fn values_outside_their_limits_are_marked() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "list").await;
    let path = format!("/drawers/{}", drawer.id);
    let pages = [
        format!("{path}/values"),
        format!("{path}/items/{}", item.id),
    ];
    // Each is newer than the one before, and both pages also show the older ones.
    for (day, value, side, outside) in [
        ("2026-01-05", 10.0, None, 0),
        ("2026-01-06", 20.0, None, 0),
        ("2026-01-07", 9.0, Some("below"), 1),
        ("2026-01-08", 21.0, Some("above"), 2),
    ] {
        let new = NewValue {
            low: Some(10.0),
            high: Some(20.0),
            ..km(day, value)
        };
        save(&site, &drawer.id, &item.id, "Odometer", vec![new]).await;
        for path in &pages {
            let page = site.page(path, &site.member).await;
            assert!(page.contains("10 to 20"), "{path}");
            for text in ["below", "above"] {
                let marked = page.contains(&format!(">{text}</span>"));
                let older = text == "below" && outside == 2;
                assert_eq!(marked, side == Some(text) || older, "{path}: {value}");
            }
        }
        let page = site.page(&pages[0], &site.member).await;
        assert_eq!(page.matches("<g class=\"text-danger\"").count(), outside);
        let told = page.contains(&format!("Outside their limits: {outside}."));
        assert_eq!(told, outside > 0);
    }
}

#[tokio::test]
async fn series_with_the_last_value_outside_its_limits_are_marked() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "list").await;
    let limits = (Some(10.0), Some(20.0));
    let cases = [
        ("below", [15.0, 9.0], limits, true),
        ("above", [15.0, 21.0], limits, true),
        ("inside", [9.0, 15.0], limits, false),
        ("lowest", [21.0, 10.0], limits, false),
        ("highest", [9.0, 20.0], limits, false),
        // The older value has limits, but only those of the last one count.
        ("unlimited", [9.0, 9.0], (None, None), false),
    ];
    for (key, [older, last], (low, high), _) in cases {
        let older = NewValue {
            key: key.to_owned(),
            low: Some(10.0),
            high: Some(20.0),
            ..km("2026-01-05", older)
        };
        let last = NewValue {
            key: key.to_owned(),
            low,
            high,
            ..km("2026-01-06", last)
        };
        save(&site, &drawer.id, &item.id, key, vec![older, last]).await;
    }

    let path = format!("/drawers/{}/values", drawer.id);
    let page = site.page(&path, &site.member).await;
    assert_clean("series", &page);
    assert!(page.contains(" data-autosubmit>") && page.contains(">Show</button>"));
    for (key, _, _, is_outside) in cases {
        let mark = if is_outside { " · outside limits" } else { "" };
        let option = format!(">{key} (km){mark}</option>");
        assert!(page.contains(&option), "{key}: {page}");
    }

    // The last value of a series can be from another item.
    let filtered = format!("{path}?item={}", item.id);
    let page = site.page(&filtered, &site.member).await;
    for (key, ..) in cases {
        let option = format!(">{key} (km)</option>");
        assert!(page.contains(&option), "{key}: {page}");
    }
}

#[tokio::test]
async fn values_are_only_for_those_who_see_the_drawer() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Private, "list").await;
    let new = vec![km("2026-01-05", 1.0)];
    save(&site, &drawer.id, &item.id, "Odometer", new).await;
    let path = format!("/drawers/{}/values", drawer.id);
    for (path, cookie) in [
        (path.clone(), &site.member),
        (format!("{path}?key=odometer"), &site.admin),
        (format!("{path}?key=fuel"), &site.owner),
    ] {
        let refused = site.get(&path, cookie).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let anonymous = site.get(&path, "").await;
    assert_eq!(anonymous.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn hostile_names_of_series_are_shown_as_text() {
    let site = Site::new().await;
    let (family, owner) = (&site.family, &site.family.owner);
    let (drawer, _) = books(&site, Shared, "list").await;
    let item = add(family, owner, &drawer.id, titled(HOSTILE)).await;
    let new = |day| NewValue {
        unit: "\"><b style=\"x\">".to_owned(),
        note: Some(HOSTILE.to_owned()),
        ..km(day, 1.0)
    };
    let label = "\"'><script>x</script><b style=\"x\">";
    let new = vec![new("2026-01-05"), new("2026-01-06")];
    save(&site, &drawer.id, &item.id, label, new).await;
    let path = format!("/drawers/{}", drawer.id);
    for path in [
        format!("{path}/values"),
        format!("{path}/items/{}", item.id),
    ] {
        let page = site.page(&path, &site.owner).await;
        assert!(page.contains("&#60;script&#62;x"), "{path}");
        assert_clean(&path, &page);
    }
}
