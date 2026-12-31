//! `drawer_items_list`: in one drawer and in all of them, with filters, pages and totals.

use mydrawers::{
    drawers::{
        files::{
            self, NewFile,
            text::{self, TextChange},
        },
        model::{
            Actor, ItemUpdate,
            Visibility::{Private, Shared},
        },
        trash,
    },
    storage::Storage,
};
use serde_json::{Value, json};

use crate::{
    add,
    common::{family::Family, mcp::Client},
    drawer, fields,
    files::Shelf,
    new_drawer, spec, titled,
};

const TOOL: &str = "drawer_items_list";

async fn reader<'a>(family: &'a Family, actor: &Actor) -> Client<'a> {
    Client::new(&family.app, actor, "drawers:read").await
}

/// The titles found, sorted.
async fn titles(client: &Client<'_>, arguments: Value) -> Vec<String> {
    let found = client.ok(TOOL, arguments).await;
    let items = found["items"].as_array().unwrap();
    assert_eq!(found["total_matches"], items.len());
    assert_eq!(found["has_more"], false);
    let titles = items.iter().map(|item| item["title"].as_str().unwrap());
    let mut titles: Vec<_> = titles.map(str::to_owned).collect();
    titles.sort();
    titles
}

async fn refused(client: &Client<'_>, arguments: Value, reason: &str) {
    let message = client.refused(TOOL, arguments.clone()).await;
    assert!(message.contains(reason), "{arguments}: {message}");
}

fn item(title: &str, due_on: Option<&str>, values: &[(&str, &str)]) -> ItemUpdate {
    ItemUpdate {
        title: Some(title.to_owned()),
        due_on: due_on.map(str::to_owned),
        ..fields(values)
    }
}

/// A drawer of invoices, whose id it returns.
async fn invoices(family: &Family) -> String {
    let view_spec = json!({
        "layout": "table",
        "fields": [
            { "key": "seller", "label": "Seller", "kind": "text" },
            { "key": "amount", "label": "Amount", "kind": "number", "unit_from": "currency" },
            { "key": "currency", "label": "Currency", "kind": "text" },
            { "key": "distance", "label": "Distance", "kind": "number", "unit": "km" },
            { "key": "pages", "label": "Pages", "kind": "number" },
            { "key": "paid", "label": "Paid", "kind": "date" },
            { "key": "type", "label": "Type", "kind": "choice", "choices": ["Mașină", "Cărți"] },
        ],
    });
    let id = new_drawer(family, &family.owner, Private, spec(view_spec)).await;
    let id = id.id;
    for new in [
        item(
            "Oil",
            Some("2026-01-10"),
            &[
                ("seller", "Garajul Ștefan"),
                ("amount", "19.99"),
                ("currency", "RON"),
                ("distance", "9"),
                ("paid", "2026-02-01"),
                ("type", "Mașină"),
            ],
        ),
        item(
            "Tires",
            Some("2026-02-10"),
            &[
                ("seller", "Garajul Ion"),
                ("amount", "0.01"),
                ("currency", "RON"),
                ("distance", "10"),
                ("paid", "2026-03-01"),
                ("type", "Mașină"),
            ],
        ),
        item(
            "Novel",
            Some("2026-03-10"),
            &[
                ("amount", "100.5"),
                ("currency", "EUR"),
                ("distance", "100"),
                ("type", "Cărți"),
            ],
        ),
        item("Refund", None, &[("amount", "-0.5"), ("currency", "EUR")]),
        item(
            "Scientific",
            None,
            &[("amount", "1e3"), ("currency", "RON")],
        ),
        item("No currency", None, &[("amount", "7")]),
        item("Empty", None, &[]),
    ] {
        add(family, &family.owner, &id, new).await;
    }
    id
}

#[tokio::test]
async fn without_a_drawer_all_the_visible_ones_are_searched() {
    let family = Family::new().await;
    let (db, owner, member) = (family.db(), &family.owner, &family.member);
    let private = drawer(&family, owner, Private).await.id;
    let shared = drawer(&family, owner, Shared).await.id;
    let trashed = drawer(&family, owner, Shared).await.id;
    let of_member = drawer(&family, member, Private).await.id;
    for (actor, drawer, title, due_on) in [
        (owner, &private, "Ion private", "2026-01-31"),
        (owner, &shared, "Ion shared", "2026-02-01"),
        (owner, &shared, "Emma", "2026-02-28"),
        (owner, &trashed, "Ion in a trashed drawer", "2026-02-01"),
        (member, &of_member, "Ion of the member", "2026-03-01"),
    ] {
        add(&family, actor, drawer, item(title, Some(due_on), &[])).await;
    }
    add(&family, owner, &shared, titled("Undated")).await;
    let gone = add(&family, owner, &shared, titled("Ion trashed")).await.id;
    trash::put_items(db, owner, &shared, &[gone]).await.unwrap();
    trash::put_drawer(db, owner, &trashed).await.unwrap();

    let (ana, ion) = (reader(&family, owner).await, reader(&family, member).await);
    let maria = reader(&family, &family.admin).await;
    let query = json!({ "query": "ION" });
    let found = titles(&ana, query.clone()).await;
    assert_eq!(found, ["Ion private", "Ion shared"]);
    let found = titles(&ion, query.clone()).await;
    assert_eq!(found, ["Ion of the member", "Ion shared"]);
    assert_eq!(titles(&maria, query).await, ["Ion shared"]);
    let all = titles(&ion, json!({})).await;
    assert_eq!(all, ["Emma", "Ion of the member", "Ion shared", "Undated"]);

    // Both days are included.
    let february = json!({ "date_from": "2026-02-01", "date_to": "2026-02-28" });
    assert_eq!(titles(&ana, february).await, ["Emma", "Ion shared"]);
    let until = json!({ "date_field": "due_on", "date_to": "2026-02-01" });
    let found = titles(&ana, until).await;
    assert_eq!(found, ["Ion private", "Ion shared"]);

    let found = ana.ok(TOOL, json!({ "query": "private" })).await;
    let item = &found["items"][0];
    let expected = json!({
        "id": item["id"], "title": "Ion private", "fields": {}, "due_on": "2026-01-31",
        "version": 1, "drawer_id": private, "drawer_name": "Books",
        "web_url": format!("http://localhost:8080/drawers/{private}/items/{}",
                           item["id"].as_str().unwrap()),
    });
    let expected = json!({ "items": [expected], "has_more": false, "total_matches": 1 });
    assert_eq!(found, expected);
}

#[tokio::test]
async fn what_depends_on_the_fields_needs_a_drawer() {
    let family = Family::new().await;
    invoices(&family).await;
    let client = reader(&family, &family.owner).await;
    for arguments in [
        json!({ "field_filters": [{ "key": "amount", "eq": "1" }] }),
        json!({ "date_field": "paid", "date_from": "2026-01-01" }),
        json!({ "sum_field": "distance" }),
        json!({ "group_by": "type" }),
    ] {
        refused(&client, arguments, "need a `drawer_id`").await;
    }
    for arguments in [
        json!({ "date_from": "2026-2-1" }),
        json!({ "date_to": "2026-02-30" }),
        json!({ "date_from": "2026-02-02", "date_to": "2026-02-01" }),
        json!({ "query": "a ".repeat(21) }),
        json!({ "offset": 100_001 }),
    ] {
        client.refused(TOOL, arguments).await;
    }
}

#[tokio::test]
async fn pages_follow_each_other_in_one_drawer_and_in_all() {
    let family = Family::new().await;
    let id = drawer(&family, &family.owner, Private).await.id;
    for title in ["Ion 1", "Ion 2", "Ion 3", "Emma"] {
        add(&family, &family.owner, &id, titled(title)).await;
    }
    family
        .app
        .execute("UPDATE drawer_items SET updated_at = CASE title WHEN 'Ion 1' THEN 2 ELSE 1 END")
        .await;
    let client = reader(&family, &family.owner).await;
    for place in [json!({}), json!({ "drawer_id": id })] {
        for (offset, expected, has_more) in [
            (0, &["Ion 1", "Ion 3"][..], true),
            (1, &["Ion 3", "Ion 2"], false),
            (2, &["Ion 2"], false),
            (3, &[], false),
            (50, &[], false),
        ] {
            let mut arguments = place.clone();
            arguments["query"] = json!("ion");
            arguments["limit"] = json!(2);
            arguments["offset"] = json!(offset);
            let found = client.ok(TOOL, arguments).await;
            let items = found["items"].as_array().unwrap().iter();
            let titles: Vec<_> = items.map(|item| &item["title"]).collect();
            assert_eq!(titles, expected, "{place} {offset}");
            assert_eq!(found["has_more"], has_more, "{place} {offset}");
            assert_eq!(found["total_matches"], 3, "{place} {offset}");
        }
    }
}

#[tokio::test]
async fn items_are_found_by_the_texts_of_their_files_and_without_them() {
    let shelf = Shelf::new().await;
    let (family, drawer) = (&shelf.family, &shelf.drawer);
    let (db, owner) = (family.db(), &family.owner);
    add(family, owner, drawer, titled("Without files")).await;
    let client = reader(family, owner).await;
    let places = [json!({}), json!({ "drawer_id": drawer })];
    let find = async |key: &str, value: Value| {
        let mut found = Vec::new();
        for place in &places {
            let mut arguments = place.clone();
            arguments[key] = value.clone();
            found.push(titles(&client, arguments).await.len());
        }
        found
    };
    let storage = Storage::in_memory();
    for name in ["One.pdf", "Two.pdf"] {
        let file = NewFile::new(name, "content".into());
        assert_eq!(shelf.upload(&storage, file).await, "ok");
    }
    let files = files::list_for_item(db, owner, &shelf.item).await.unwrap();
    // As long as one of the files has no text.
    for (file, left) in files.iter().zip([1, 0]) {
        assert_eq!(find("missing_file_text", json!(true)).await, [1, 1]);
        let change = TextChange {
            text: "Pădurea",
            append: false,
            expected_chars: None,
        };
        let written = text::write(db, owner, drawer, &shelf.item, &file.id, change).await;
        written.unwrap();
        let missing = find("missing_file_text", json!(true)).await;
        assert_eq!(missing, [left, left]);
    }
    assert_eq!(find("query", json!("padurea ion")).await, [1, 1]);
    assert_eq!(find("missing_file_text", json!(false)).await, [2, 2]);

    // A file whose content never arrived does not count.
    family.app.execute("DELETE FROM drawer_file_texts").await;
    assert_eq!(find("missing_file_text", json!(true)).await, [1, 1]);
    family
        .app
        .execute("UPDATE drawer_files SET stored_at = NULL")
        .await;
    assert_eq!(find("missing_file_text", json!(true)).await, [0, 0]);
}

#[tokio::test]
async fn fields_are_compared_by_their_kind() {
    let family = Family::new().await;
    let id = invoices(&family).await;
    let client = reader(&family, &family.owner).await;
    for (filters, expected) in [
        (
            json!([{ "key": "seller", "eq": "garajul stefan" }]),
            &["Oil"][..],
        ),
        // The whole value, not a part of it.
        (json!([{ "key": "seller", "eq": "garajul" }]), &[]),
        (
            json!([{ "key": "type", "eq": "MASINA" }]),
            &["Oil", "Tires"],
        ),
        // As texts, 9 would be after 10 and 100.
        (
            json!([{ "key": "distance", "max": "10" }]),
            &["Oil", "Tires"],
        ),
        (
            json!([{ "key": "distance", "min": "9.5" }]),
            &["Novel", "Tires"],
        ),
        (json!([{ "key": "distance", "eq": "9.0" }]), &["Oil"]),
        // Not the one with `1e3`, which is not in the totals either.
        (
            json!([{ "key": "amount", "min": "19.99" }]),
            &["Novel", "Oil"],
        ),
        (json!([{ "key": "paid", "eq": "2026-02-01" }]), &["Oil"]),
        (
            json!([{ "key": "paid", "min": "2026-02-02", "max": "2026-03-01" }]),
            &["Tires"],
        ),
        (
            json!([{ "key": "type", "eq": "Mașină" }, { "key": "distance", "min": "10" }]),
            &["Tires"],
        ),
    ] {
        let arguments = json!({ "drawer_id": id, "field_filters": filters });
        assert_eq!(titles(&client, arguments).await, expected, "{filters}");
    }
    for (date_field, expected) in [
        (json!(null), &["Tires"][..]),
        (json!("due_on"), &["Tires"]),
        (json!("paid"), &["Oil"]),
    ] {
        let arguments = json!({
            "drawer_id": id, "date_field": date_field, "date_from": "2026-02-01",
            "date_to": "2026-02-28",
        });
        assert_eq!(titles(&client, arguments).await, expected, "{date_field}");
    }

    // As `f64`, these two would be equal.
    let (less, more) = ("123456789012345.000001", "123456789012345.000002");
    for (title, distance) in [("Less", less), ("More", more)] {
        let new = item(title, None, &[("distance", distance)]);
        add(&family, &family.owner, &id, new).await;
    }
    for (filter, expected) in [
        (json!({ "key": "distance", "eq": less }), "Less"),
        (json!({ "key": "distance", "min": more }), "More"),
    ] {
        let arguments = json!({ "drawer_id": id, "field_filters": [filter] });
        assert_eq!(titles(&client, arguments).await, [expected], "{filter}");
    }
}

#[tokio::test]
async fn values_from_before_the_field_had_its_kind_do_not_match() {
    let family = Family::new().await;
    let id = invoices(&family).await;
    let change =
        "UPDATE drawer_items SET fields = json_set(fields, '$.distance', 'far', '$.paid', 'soon')";
    family.app.execute(change).await;
    let client = reader(&family, &family.owner).await;
    for (key, min) in [("distance", "0"), ("paid", "0001-01-01")] {
        let filters = json!([{ "key": key, "min": min }]);
        let arguments = json!({ "drawer_id": id, "field_filters": filters });
        assert!(titles(&client, arguments).await.is_empty(), "{key}");
    }
    let found = client.ok(TOOL, json!({ "drawer_id": id, "sum_field": "distance" }));
    let totals =
        json!({ "field": "distance", "groups": [], "groups_truncated": false, "skipped": 7 });
    assert_eq!(found.await["totals"], totals);
}

#[tokio::test]
async fn invalid_filters_are_refused() {
    let family = Family::new().await;
    let id = invoices(&family).await;
    let client = reader(&family, &family.owner).await;
    let one = json!({ "key": "distance", "min": "1" });
    let filters = |filters: Value| json!({ "drawer_id": id, "field_filters": filters });
    client.ok(TOOL, filters(json!(vec![&one; 10]))).await;
    for (bad, reason) in [
        (json!(vec![&one; 11]), "at most 10"),
        (json!([{ "key": "missing", "eq": "1" }]), "Unknown field"),
        (json!([{ "key": "due_on", "eq": "1" }]), "Unknown field"),
        (json!([{ "key": "seller" }]), "needs `eq`"),
        (json!([{ "key": "seller", "min": "a" }]), "only `eq`"),
        (json!([{ "key": "type", "max": "a" }]), "only `eq`"),
        (json!([{ "key": "seller", "eq": " " }]), "1 to 300"),
        (json!([{ "key": "distance", "eq": "far" }]), "a number"),
        (json!([{ "key": "distance", "eq": "1e3" }]), "a number"),
        (json!([{ "key": "distance", "min": "NaN" }]), "a number"),
        (json!([{ "key": "distance", "max": "inf" }]), "a number"),
        (json!([{ "key": "paid", "eq": "2026-2-1" }]), "a real day"),
        (
            json!([{ "key": "distance", "min": "10", "max": "9" }]),
            "cannot be after",
        ),
        (
            json!([{ "key": "paid", "min": "2026-02-02", "max": "2026-02-01" }]),
            "cannot be after",
        ),
    ] {
        refused(&client, filters(bad), reason).await;
    }
    for (key, value, reason) in [
        ("date_field", "seller", "`date_field` must be"),
        ("date_field", "missing", "`date_field` must be"),
        ("date_from", "tomorrow", "a real day"),
        ("date_to", "2026-02-30", "a real day"),
    ] {
        let arguments = json!({ "drawer_id": id, key: value });
        refused(&client, arguments, reason).await;
    }
    let days = json!({ "drawer_id": id, "date_from": "2026-02-02", "date_to": "2026-02-01" });
    refused(&client, days, "cannot be after").await;
}

#[tokio::test]
async fn totals_are_exact_and_never_mix_units() {
    let family = Family::new().await;
    let id = invoices(&family).await;
    let client = reader(&family, &family.owner).await;
    // Of all the items, also of those on other pages.
    for (limit, offset) in [(100, 0), (1, 0), (1, 50)] {
        let arguments =
            json!({ "drawer_id": id, "sum_field": "amount", "limit": limit, "offset": offset });
        let found = client.ok(TOOL, arguments).await;
        let expected = json!({
            "field": "amount",
            "groups": [
                { "unit": "EUR", "count": 2, "sum": "100", "min": "-0.5", "max": "100.5" },
                { "unit": "RON", "count": 2, "sum": "20", "min": "0.01", "max": "19.99" },
            ],
            "groups_truncated": false,
            // The one with `1e3` and the one without a currency.
            "skipped": 2,
        });
        assert_eq!(found["totals"], expected, "{limit} {offset}");
        assert_eq!(found["total_matches"], 7);
    }

    let arguments = json!({
        "drawer_id": id, "sum_field": "distance", "group_by": "type", "date_from": "2026-01-01",
    });
    let found = client.ok(TOOL, arguments).await;
    let expected = json!({
        "field": "distance",
        "groups": [
            { "unit": "km", "group": "Cărți", "count": 1, "sum": "100", "min": "100", "max": "100" },
            { "unit": "km", "group": "Mașină", "count": 2, "sum": "19", "min": "9", "max": "10" },
        ],
        "groups_truncated": false,
        "skipped": 0,
    });
    assert_eq!(found["totals"], expected);

    // The items without a date have their own group.
    let arguments = json!({
        "drawer_id": id, "sum_field": "amount", "group_by": "due_on",
        "field_filters": [{ "key": "currency", "eq": "eur" }],
    });
    let found = client.ok(TOOL, arguments).await;
    let expected = json!([
        { "unit": "EUR", "count": 1, "sum": "-0.5", "min": "-0.5", "max": "-0.5" },
        { "unit": "EUR", "group": "2026-03-10", "count": 1, "sum": "100.5", "min": "100.5",
          "max": "100.5" },
    ]);
    assert_eq!(found["totals"]["groups"], expected);
    let found = client.ok(TOOL, json!({ "drawer_id": id })).await;
    assert!(found.get("totals").is_none());
}

#[tokio::test]
async fn totals_have_at_most_100_groups() {
    let family = Family::new().await;
    let id = invoices(&family).await;
    let client = reader(&family, &family.owner).await;
    let arguments = json!({
        "drawer_id": id, "sum_field": "amount", "group_by": "seller",
        "field_filters": [{ "key": "currency", "eq": "USD" }],
    });
    for number in 1..=101 {
        let seller = format!("Seller {number:03}");
        let values = [("seller", &*seller), ("amount", "1"), ("currency", "USD")];
        add(&family, &family.owner, &id, item(&seller, None, &values)).await;
        if number < 100 {
            continue;
        }
        let found = client.ok(TOOL, arguments.clone()).await;
        assert_eq!(found["total_matches"], number);
        let totals = &found["totals"];
        let groups = totals["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 100);
        assert_eq!(groups[99]["group"], "Seller 100");
        assert_eq!(totals["groups_truncated"], number > 100);
    }
}

#[tokio::test]
async fn only_numbers_with_units_are_added_up() {
    let family = Family::new().await;
    let id = invoices(&family).await;
    let client = reader(&family, &family.owner).await;
    for (arguments, reason) in [
        (
            json!({ "sum_field": "pages" }),
            "needs `unit` or `unit_from`",
        ),
        (json!({ "sum_field": "seller" }), "of the kind `number`"),
        (json!({ "sum_field": "due_on" }), "Unknown field"),
        (json!({ "sum_field": "missing" }), "Unknown field"),
        (json!({ "group_by": "type" }), "needs `sum_field`"),
        (
            json!({ "sum_field": "amount", "group_by": "missing" }),
            "Unknown field",
        ),
    ] {
        let mut arguments = arguments;
        arguments["drawer_id"] = json!(id);
        refused(&client, arguments, reason).await;
    }
}
