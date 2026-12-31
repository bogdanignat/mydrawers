use mydrawers::drawers::{
    accent::Accent,
    chart_spec::ChartKind,
    items,
    model::{DrawerUpdate, ViewSpec, Visibility::Private},
    service,
    view_spec::Layout,
};
use serde_json::{Value, from_value, json};

use crate::{add, books, common::family::Family, drawer, fields, outcome, spec, state, titled};

/// `books` with one part replaced.
fn with(name: &str, value: Value) -> Value {
    let mut json = books();
    json[name] = value;
    json
}

/// `books` with one more field.
fn with_field(field: Value) -> Value {
    let mut json = books();
    json["fields"].as_array_mut().unwrap().push(field);
    json
}

fn many(count: usize) -> Value {
    let field = |number| json!({ "key": format!("f{number}"), "label": "x", "kind": "text" });
    json!({ "layout": "table", "fields": (0..count).map(field).collect::<Vec<_>>() })
}

fn choices(choices: Value) -> Value {
    with_field(json!({ "key": "x", "label": "x", "kind": "choice", "choices": choices }))
}

/// `books` with a field that has these units.
fn units(kind: &str, unit: Value, unit_from: Value) -> Value {
    with_field(json!({
        "key": "price", "label": "Price", "kind": kind, "choices": [], "unit": unit,
        "unit_from": unit_from,
    }))
}

fn charts(charts: Value) -> Value {
    with("charts", charts)
}

#[test]
fn unknown_names_are_not_read() {
    for bad in [
        json!({}),
        with("layout", json!("grid")),
        with("layout", json!("Shelf")),
        with("html", json!("<b>")),
        with_field(json!({ "key": "x", "label": "x", "kind": "url" })),
        with_field(json!({ "key": "x", "label": "x", "kind": "text", "style": "x" })),
        with_field(json!({ "key": "x", "label": "x" })),
        charts(json!([{ "series": "x", "kind": "pie" }])),
        charts(json!([{ "series": "x", "color": "red" }])),
    ] {
        assert!(from_value::<ViewSpec>(bad.clone()).is_err(), "{bad}");
    }
    let smallest = spec(json!({ "layout": "gallery" }));
    assert_eq!(smallest.layout, Layout::Gallery);
    assert_eq!(smallest.accent, Accent::Slate);
}

#[test]
fn a_spec_saved_before_the_charts_has_none() {
    let old = ViewSpec::try_from(books().to_string()).unwrap();
    assert!(old.charts.is_empty());
    assert_eq!(json!(old)["charts"], json!([]));
}

#[test]
fn an_accent_is_a_name_or_any_color() {
    for name in ["slate", "amber", "emerald", "sky", "rose", "violet"] {
        assert_eq!(json!(spec(with("accent", json!(name))).accent), name);
    }
    let custom = spec(with("accent", json!("#C2410C"))).accent;
    assert_eq!(json!(custom), "#c2410c");
    // No `#`, too short, too long, and a sign, which `from_str_radix` reads.
    for bad in ["red", "#fff", "#ff0000\"", "#+f0000"] {
        let read = from_value::<ViewSpec>(with("accent", json!(bad)));
        assert!(read.is_err(), "{bad}");
    }
}

#[tokio::test]
async fn invalid_specs_are_refused() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let id = drawer(&family, owner, Private).await.id;
    let before = state(&family).await;
    let key = |key: &str| with_field(json!({ "key": key, "label": "x", "kind": "text" }));
    let label = |label: &str| with_field(json!({ "key": "x", "label": label, "kind": "text" }));
    let mut seven = many(7);
    seven["columns"] = json!(["f0", "f1", "f2", "f3", "f4", "f5", "f6"]);
    for bad in [
        many(13),
        key("author"),
        key(""),
        key("Author"),
        key("a-b"),
        key("ș"),
        key(&"a".repeat(31)),
        label(" "),
        label("two\nlines"),
        label(&"ș".repeat(41)),
        with("subtitle", json!("missing")),
        with("badge", json!("missing")),
        with("columns", json!(["author", "missing"])),
        with("columns", json!(["author", "author"])),
        seven,
        with("newest_by", json!("missing")),
        with("newest_by", json!("author")),
        with("due_label", json!("")),
        with("due_label", json!("x".repeat(31))),
        choices(json!([])),
        choices(json!(["a", " "])),
        choices(json!(["a", "a "])),
        choices(json!(["x".repeat(41)])),
        choices(json!(
            (0..11).map(|one| one.to_string()).collect::<Vec<_>>()
        )),
        with_field(json!({ "key": "x", "label": "x", "kind": "text", "choices": ["a"] })),
        units("text", json!("EUR"), Value::Null),
        units("date", json!("EUR"), Value::Null),
        units("text", Value::Null, json!("author")),
        units("number", json!("EUR"), json!("author")),
        units("number", json!(" "), Value::Null),
        units("number", json!("a\tb"), Value::Null),
        units("number", json!("x".repeat(21)), Value::Null),
        units("number", Value::Null, json!("missing")),
        units("number", Value::Null, json!("price")),
        units("number", Value::Null, json!("pages")),
        units("number", Value::Null, json!("bought")),
        units("number", Value::Null, json!("due_on")),
        charts(json!([{ "series": "a" }, { "series": "b" }, { "series": "c" }, { "series": "d" }])),
        charts(json!([{}])),
        charts(json!([{ "series": "a", "field": "pages", "by": "due_on" }])),
        charts(json!([{ "series": "" }])),
        charts(json!([{ "series": "Km" }])),
        charts(json!([{ "series": "a".repeat(31) }])),
        charts(json!([{ "series": "a", "by": "due_on" }])),
        charts(json!([{ "series": "a", "unit": "km" }])),
        charts(json!([{ "field": "missing", "by": "due_on" }])),
        charts(json!([{ "field": "author", "by": "due_on" }])),
        charts(json!([{ "field": "pages" }])),
        charts(json!([{ "field": "pages", "by": "missing" }])),
        charts(json!([{ "field": "pages", "by": "author" }])),
        charts(json!([{ "field": "pages", "by": "due_on", "unit": " " }])),
        charts(json!([{ "field": "pages", "by": "due_on", "unit": "x".repeat(21) }])),
        charts(json!([{ "field": "pages", "by": "due_on", "unit": "a\tb" }])),
        charts(json!([{ "series": "a" }, { "series": "a", "kind": "bar" }])),
        charts(json!([
            { "field": "pages", "by": "bought" },
            { "field": "pages", "by": "bought", "kind": "bar", "unit": "p" },
        ])),
        charts(json!([{ "series": "a", "from": "2025-02-30" }])),
        charts(json!([{ "series": "a", "to": "2025-1-1" }])),
        charts(json!([{ "series": "a", "from": "2025-01-01", "to": "today" }])),
        charts(json!([{ "series": "a", "from": "", "to": "2025-01-01" }])),
        charts(json!([{ "series": "a", "to": "2025-01-01T08:30" }])),
        charts(json!([{ "series": "a", "from": "2025-01-02", "to": "2025-01-01" }])),
        charts(json!([{ "field": "pages", "by": "due_on", "from": "2025-02-30" }])),
        charts(json!([
            { "series": "a", "to": "2025-12-31" },
            { "series": "a", "from": "2026-01-01" },
        ])),
    ] {
        let created = service::create(db, owner, "Books", Private, spec(bad.clone())).await;
        assert_eq!(outcome(created), "invalid", "{bad}");
        let update = DrawerUpdate {
            view_spec: Some(spec(bad.clone())),
            ..DrawerUpdate::default()
        };
        let updated = service::update(db, owner, &id, 1, update).await;
        assert_eq!(outcome(updated), "invalid", "{bad}");
    }
    assert_eq!(state(&family).await, before);

    let mut largest = many(12);
    largest["columns"] = json!(["f0", "f1", "f2", "f3", "f4", "f5"]);
    for good in [largest, key(&"a".repeat(30)), choices(json!(["a", "b"]))] {
        let created = service::create(db, owner, "Books", Private, spec(good.clone())).await;
        assert_eq!(created.unwrap().view_spec, spec(good));
    }
}

#[tokio::test]
async fn a_number_field_can_have_a_unit_or_a_field_with_units() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    for (unit, unit_from, key, saved) in [
        (json!(" EUR "), Value::Null, "unit", "EUR"),
        (Value::Null, json!("author"), "unit_from", "author"),
        (Value::Null, json!("status"), "unit_from", "status"),
    ] {
        let new = spec(units("number", unit, unit_from));
        let created = service::create(db, owner, "Books", Private, new).await;
        let read = service::read(db, owner, &created.unwrap().id).await;
        let fields = json!(read.unwrap().view_spec.fields);
        // The other fields are written as before.
        let mut expected = books()["fields"].clone();
        for field in expected.as_array_mut().unwrap() {
            field["choices"] = field.get("choices").cloned().unwrap_or(json!([]));
        }
        let mut price =
            json!({ "key": "price", "label": "Price", "kind": "number", "choices": [] });
        price[key] = json!(saved);
        expected.as_array_mut().unwrap().push(price);
        assert_eq!(fields, expected);
    }
}

#[tokio::test]
async fn charts_show_series_and_number_fields() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let new = spec(charts(json!([
        { "series": "km" },
        { "field": "pages", "by": "due_on", "kind": "bar" },
        { "field": "pages", "by": "bought", "unit": " pages " },
    ])));
    assert_eq!(new.charts[0].kind, ChartKind::Line);
    let created = service::create(db, owner, "Books", Private, new).await;
    let id = created.unwrap().id;
    let read = service::read(db, owner, &id).await.unwrap();
    let expected = json!([
        { "series": "km", "field": null, "by": null, "kind": "line", "unit": null },
        { "series": null, "field": "pages", "by": "due_on", "kind": "bar", "unit": null },
        { "series": null, "field": "pages", "by": "bought", "kind": "line", "unit": "pages" },
    ]);
    assert_eq!(json!(read.view_spec.charts), expected);

    let bars = spec(charts(json!([{ "series": "km", "kind": "bar" }])));
    let created = service::create(db, owner, "Books", Private, bars.clone()).await;
    assert_eq!(created.unwrap().view_spec, bars);
}

#[tokio::test]
async fn a_chart_can_have_a_first_and_a_last_day() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    for days in [
        json!({ "from": "2025-01-01" }),
        json!({ "to": "2026-12-31" }),
        json!({ "from": "2025-01-01", "to": "2026-12-31" }),
        json!({ "from": "2028-02-29", "to": "2028-02-29" }),
    ] {
        let mut chart =
            json!({ "series": "km", "field": null, "by": null, "kind": "line", "unit": null });
        let days = days.as_object().unwrap().clone();
        chart.as_object_mut().unwrap().extend(days);
        let new = spec(charts(json!([chart])));
        let created = service::create(db, owner, "Books", Private, new).await;
        let read = service::read(db, owner, &created.unwrap().id).await;
        // Also without the day that is missing.
        assert_eq!(json!(read.unwrap().view_spec.charts), json!([chart]));
    }
}

#[tokio::test]
async fn values_must_fit_their_fields() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let drawer = drawer(&family, owner, Private).await;
    let id = add(&family, owner, &drawer.id, titled("Ion")).await.id;
    let before = state(&family).await;
    let long = "ș".repeat(301);
    for (key, value, message) in [
        ("isbn", "1", "author, pages, bought, status"),
        ("isbn", "", "author, pages, bought, status"),
        ("author", &*long, "300 characters"),
        ("author", "two\nlines", "one line"),
        ("pages", "many", "a number"),
        ("pages", "NaN", "a number"),
        ("pages", "inf", "a number"),
        ("pages", "1e999", "a number"),
        ("bought", "2026-02-29", "a real day"),
        ("bought", "2026-1-5", "a real day"),
        ("status", "read", "To read, Read"),
    ] {
        let updated = items::update(db, owner, &id, 1, fields(&[(key, value)])).await;
        let error = updated.unwrap_err().to_string();
        assert!(error.contains(message), "{key}={value}: {error}");
        let mut new = fields(&[(key, value)]);
        new.title = Some("New".to_owned());
        let created = items::create(db, owner, &drawer.id, vec![titled("First"), new]).await;
        let error = created.unwrap_err().to_string();
        assert!(error.starts_with("items[1]: "), "{error}");
    }
    assert_eq!(state(&family).await, before);

    let good = [
        ("author", " Rebreanu "),
        ("pages", "-12.5"),
        ("bought", "2028-02-29"),
        ("status", "Read"),
    ];
    let updated = items::update(db, owner, &id, 1, fields(&good)).await;
    let values = updated.unwrap().content.fields.0;
    assert_eq!(values["author"], "Rebreanu");
    assert_eq!(values.len(), 4);
}

#[tokio::test]
async fn values_of_a_removed_field_stay_until_they_are_cleared() {
    let family = Family::new().await;
    let (db, owner) = (family.db(), &family.owner);
    let drawer = drawer(&family, owner, Private).await;
    let id = add(&family, owner, &drawer.id, titled("Ion")).await.id;
    let values = fields(&[("author", "Rebreanu"), ("pages", "400")]);
    items::update(db, owner, &id, 1, values).await.unwrap();
    let only_pages = json!({
        "layout": "list",
        "fields": [{ "key": "pages", "label": "Pages", "kind": "number" }],
    });
    let update = DrawerUpdate {
        view_spec: Some(spec(only_pages)),
        ..DrawerUpdate::default()
    };
    service::update(db, owner, &drawer.id, 1, update)
        .await
        .unwrap();

    let changed = items::update(db, owner, &id, 2, fields(&[("pages", "")])).await;
    let values = changed.unwrap().content.fields.0;
    assert_eq!(
        values.into_iter().collect::<Vec<_>>(),
        [("author".into(), "Rebreanu".into())]
    );
    let refused = items::update(db, owner, &id, 3, fields(&[("author", "Other")])).await;
    assert_eq!(outcome(refused), "invalid");
    let cleared = items::update(db, owner, &id, 3, fields(&[("author", "")])).await;
    assert!(cleared.unwrap().content.fields.0.is_empty());
}
