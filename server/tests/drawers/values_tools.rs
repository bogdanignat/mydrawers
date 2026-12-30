use mydrawers::drawers::model::Visibility::Shared;
use serde_json::json;

use crate::{
    add,
    common::{family::Family, mcp::Client},
    drawer, titled,
};

#[tokio::test]
async fn the_numbers_of_a_car_go_through_the_tools() {
    let family = Family::new().await;
    let id = drawer(&family, &family.owner, Shared).await.id;
    let car = add(&family, &family.owner, &id, titled("Car")).await.id;
    // Whoever sees a drawer may use all of them.
    let client = Client::new(&family.app, &family.member, "drawers:write").await;

    let new = json!({
        "drawer_id": id, "item_id": car, "expected_version": 1,
        "new_series": [
            { "key": "odometer", "label": "Odometer" }, { "key": "tires", "label": "Tires" },
        ],
        "values": [
            { "key": "odometer", "unit": "km", "measured_at": "2026-01-05", "value": 45200 },
            {
                "key": "tires", "unit": "bar", "measured_at": "2026-01-05T10:30", "value": 2.1,
                "low": 2.2, "high": 2.6, "note": "cold",
            },
        ],
    });
    let saved = client.ok("drawer_values_save", new).await;
    assert_eq!(saved, json!({ "version": 2, "added": 2, "replaced": 0 }));
    let drawer = json!({ "drawer_id": id });
    let series = client.ok("drawer_series_list", drawer.clone()).await;
    let expected = json!({
        "key": "tires", "label": "Tires", "unit": "bar", "value_count": 1,
        "first_at": "2026-01-05T10:30", "last_at": "2026-01-05T10:30", "last_value": 2.1,
    });
    assert_eq!(series["series"][1], expected);

    let first = json!({ "drawer_id": id, "keys": ["odometer", "tires"], "limit": 1 });
    let page = client.ok("drawer_values_query", first.clone()).await;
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
    let page = client.ok("drawer_values_query", next).await;
    let tires = &page["series"][0]["values"][0];
    assert_eq!([&tires["low"], &tires["high"]], [2.2, 2.6]);
    assert_eq!(tires["note"], "cold");
    assert!(page.get("next_cursor").is_none());

    let both = json!({
        "drawer_id": id, "item_id": car, "expected_version": 2, "ids": [odometer["id"], tires["id"]],
    });
    let deleted = client.ok("drawer_values_delete", both).await;
    assert_eq!(deleted, json!({ "version": 3 }));
    let series = client.ok("drawer_series_list", drawer).await;
    assert_eq!(series, json!({ "series": [] }));
}
