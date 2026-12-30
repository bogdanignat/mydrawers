use mydrawers::drawers::model::Visibility::{Private, Shared};
use serde_json::{Value, json};

use crate::{
    add,
    common::{family::Family, mcp::Client},
    drawer, state, titled,
};

/// A call of each tool for values, on this drawer and this item at version 1.
fn calls(drawer: &str, item: &str) -> [(&'static str, Value); 4] {
    let new = json!([
        { "key": "odometer", "unit": "km", "measured_at": "2026-01-05", "value": 45200 },
        {
            "key": "tires", "unit": "bar", "measured_at": "2026-01-05T10:30", "value": 2.1,
            "low": 2.2, "high": 2.6, "note": "cold",
        },
    ]);
    let series = json!([
        { "key": "odometer", "label": "Odometer" }, { "key": "tires", "label": "Tires" },
    ]);
    let save = json!({
        "drawer_id": drawer, "item_id": item, "expected_version": 1, "new_series": series,
        "values": new,
    });
    let delete =
        json!({ "drawer_id": drawer, "item_id": item, "expected_version": 2, "ids": ["x"] });
    [
        ("drawer_values_save", save),
        ("drawer_series_list", json!({ "drawer_id": drawer })),
        (
            "drawer_values_query",
            json!({ "drawer_id": drawer, "item_id": item }),
        ),
        ("drawer_values_delete", delete),
    ]
}

#[tokio::test]
async fn the_numbers_of_a_car_go_through_the_tools() {
    let family = Family::new().await;
    let id = drawer(&family, &family.owner, Shared).await.id;
    let car = add(&family, &family.owner, &id, titled("Car")).await.id;
    // Whoever sees a drawer may use all of them.
    let client = Client::new(&family.app, &family.member, "drawers:write").await;
    let [
        (save, new),
        (list, drawer),
        (query, of_car),
        (delete, mut some),
    ] = calls(&id, &car);

    let saved = client.ok(save, new.clone()).await;
    assert_eq!(saved, json!({ "version": 2, "added": 2, "replaced": 0 }));
    let series = client.ok(list, drawer.clone()).await;
    let expected = json!({
        "key": "tires", "label": "Tires", "unit": "bar", "value_count": 1,
        "first_at": "2026-01-05T10:30", "last_at": "2026-01-05T10:30", "last_value": 2.1,
    });
    assert_eq!(series["series"][1], expected);

    let first = json!({ "drawer_id": id, "keys": ["odometer", "tires"], "limit": 1 });
    let page = client.ok(query, first.clone()).await;
    let odometer = &page["series"][0]["values"][0];
    let expected = json!([{
        "key": "odometer", "label": "Odometer", "unit": "km",
        "values": [{
            "id": odometer["id"], "item_id": car, "measured_at": "2026-01-05", "value": 45200.0,
        }],
    }]);
    assert_eq!(page["series"], expected);
    let mut next = first;
    next["cursor"] = page["next_cursor"].clone();
    let page = client.ok(query, next.clone()).await;
    let tires = &page["series"][0]["values"][0];
    assert_eq!([&tires["low"], &tires["high"]], [2.2, 2.6]);
    assert_eq!(tires["note"], "cold");
    assert!(page.get("next_cursor").is_none());

    // The version is no longer the one that was read.
    let refused = client.refused(save, new).await;
    assert!(refused.contains("current version is 2"), "{refused}");
    assert!(refused.contains("drawer_values_query"), "{refused}");
    let refused = client.refused(delete, some.clone()).await;
    assert!(
        refused.starts_with("ids[0]: This value does not exist."),
        "{refused}"
    );
    assert!(refused.contains("drawer_values_query"), "{refused}");
    next["cursor"] = json!("x");
    let refused = client.refused(query, next).await;
    assert_eq!(refused, "The cursor is not valid.");
    let unknown = json!({ "drawer_id": id, "keys": ["fuel"] });
    let refused = client.refused(query, unknown).await;
    assert!(refused.contains("Use drawer_series_list"), "{refused}");

    some["ids"] = json!([odometer["id"], tires["id"]]);
    assert_eq!(client.ok(delete, some).await, json!({ "version": 3 }));
    assert_eq!(client.ok(list, drawer).await, json!({ "series": [] }));
    assert_eq!(client.ok(query, of_car).await, json!({ "series": [] }));
}

#[tokio::test]
async fn values_in_private_drawers_of_others_do_not_exist() {
    let family = Family::new().await;
    let id = drawer(&family, &family.owner, Private).await.id;
    let car = add(&family, &family.owner, &id, titled("Car")).await.id;
    let before = state(&family).await;
    for actor in [&family.member, &family.admin] {
        let client = Client::new(&family.app, actor, "drawers:write").await;
        for (tool, arguments) in calls(&id, &car) {
            let refused = client.refused(tool, arguments).await;
            assert!(
                refused.starts_with("This drawer does not exist."),
                "{tool}: {refused}"
            );
        }
    }
    assert_eq!(state(&family).await, before);
}
