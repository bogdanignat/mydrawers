//! The values of items on their pages, and the chart of a series.

use axum::http::StatusCode;
use mydrawers::drawers::{
    items,
    model::Visibility::{Private, Shared},
    values::{
        self,
        model::{NewSeries, NewValue},
    },
};

use crate::{
    common::drawers::{add, titled},
    drawers::books,
    lists::content,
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
async fn a_chart_is_drawn_from_any_number_of_values() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "list").await;
    let path = format!("/drawers/{}", drawer.id);
    let (item_path, values_path) = (
        format!("{path}/items/{}", item.id),
        format!("{path}/values"),
    );
    let link = format!("href=\"{values_path}\"");
    assert!(!site.page(&path, &site.member).await.contains(&link));
    assert!(!site.page(&item_path, &site.member).await.contains("<table"));
    let page = site.page(&values_path, &site.member).await;
    assert!(page.contains("There are no values in this drawer."));
    assert!(!page.contains("<table") && !page.contains("role=\"img\""));

    let first = NewValue {
        low: Some(50.0),
        high: Some(250.5),
        note: Some("less than".to_owned()),
        ..km("2026-01-01", 100.0)
    };
    save(&site, &drawer.id, &item.id, "Odometer", vec![first]).await;
    assert!(site.page(&path, &site.member).await.contains(&link));
    let page = site.page(&values_path, &site.member).await;
    assert_clean(&values_path, &page);
    assert!(page.contains("<circle cx=\"300\" cy=\"100\""));
    assert!(!page.contains("<polyline"));

    // The time between them is on the chart too.
    let more = vec![km("2026-01-02", 200.0), km("2026-01-04T00:00", 300.0)];
    save(&site, &drawer.id, &item.id, "Odometer", more).await;
    let page = site.page(&values_path, &site.member).await;
    assert!(page.contains("points=\"594,6 202,100 6,194 \""), "{page}");
    assert!(page.contains("from 1 Jan 2026 to 4 Jan 2026, 00:00. Lowest 100, highest 300"));
    for page in [page, site.page(&item_path, &site.member).await] {
        for text in [
            "Odometer",
            "100 km",
            "50 to 250.5",
            "4 Jan 2026, 00:00",
            "less than",
        ] {
            assert!(content(&page).contains(text), "{text}");
        }
    }
    let page = site.page(&item_path, &site.member).await;
    assert!(page.contains(&format!("href=\"{values_path}?key=odometer\"")));

    let same = ["2026-01-01", "2026-01-02"].map(|day| NewValue {
        key: "tires".to_owned(),
        ..km(day, -1e308)
    });
    save(&site, &drawer.id, &item.id, "Tires", same.to_vec()).await;
    let page = site
        .page(&format!("{values_path}?key=tires"), &site.member)
        .await;
    assert!(page.contains("points=\"594,100 6,100 \""), "{page}");
    assert!(page.contains("<option value=\"tires\" selected>Tires (km)<"));
    let largest = vec![NewValue {
        key: "tires".to_owned(),
        ..km("2026-01-03", 1e308)
    }];
    save(&site, &drawer.id, &item.id, "Tires", largest).await;
    let page = site
        .page(&format!("{values_path}?key=tires"), &site.member)
        .await;
    assert!(page.contains("points=\"594,6 300,194 6,194 \""), "{page}");
}

#[tokio::test]
async fn only_the_newest_values_are_shown() {
    let site = Site::new().await;
    let (drawer, item) = books(&site, Shared, "list").await;
    for hour in 0..9 {
        let minutes = (0..60).map(|minute| km(&format!("2026-01-05T{hour:02}:{minute:02}"), 1.0));
        save(&site, &drawer.id, &item.id, "Odometer", minutes.collect()).await;
    }
    let path = format!("/drawers/{}", drawer.id);
    for path in [
        format!("{path}/values"),
        format!("{path}/items/{}", item.id),
    ] {
        let page = site.page(&path, &site.owner).await;
        assert!(page.contains("Only the newest 500 "), "{path}");
        assert!(
            page.contains("5 Jan 2026, 00:40<") && !page.contains("5 Jan 2026, 00:39<"),
            "{path}"
        );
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
