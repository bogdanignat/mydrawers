use mydrawers::drawers::{
    Result, items,
    model::{Actor, Visibility::Private},
    trash,
    values::{
        self,
        cursor::ValueCursor,
        model::{NewSeries, NewValue, SavedValues, Value, ValueFilter},
    },
};

use crate::{
    add,
    common::{
        drawers::share_with,
        family::{Family, through_mcp},
    },
    drawer, outcome, state, titled,
};

const UNKNOWN: &str = "0193f5a0-7c1e-7b52-8a4e-3f2d1c0b9a87";

fn km(measured_at: &str, value: f64) -> NewValue {
    NewValue {
        key: "odometer".to_owned(),
        unit: "km".to_owned(),
        measured_at: measured_at.to_owned(),
        value,
        ..NewValue::default()
    }
}

fn labeled(key: &str, label: &str) -> NewSeries {
    NewSeries {
        key: key.to_owned(),
        label: label.to_owned(),
    }
}

fn of_keys(keys: &[&str]) -> ValueFilter {
    ValueFilter {
        keys: keys.iter().map(|key| key.to_string()).collect(),
        ..ValueFilter::default()
    }
}

/// A private drawer of the owner, with one item.
struct Garage {
    family: Family,
    drawer: String,
    car: String,
}

impl Garage {
    async fn new() -> Self {
        let family = Family::new().await;
        let drawer = drawer(&family, &family.owner, Private).await.id;
        let car = add(&family, &family.owner, &drawer, titled("Car")).await.id;
        Self {
            family,
            drawer,
            car,
        }
    }

    async fn item(&self, title: &str) -> String {
        let (family, owner) = (&self.family, &self.family.owner);
        add(family, owner, &self.drawer, titled(title)).await.id
    }

    async fn version(&self, item: &str) -> i64 {
        let read = items::read(self.family.db(), &self.family.owner, item).await;
        read.unwrap().version
    }

    /// As the owner, at the current version of the item.
    async fn save_with(
        &self,
        item: &str,
        series: &[NewSeries],
        new: &[NewValue],
    ) -> Result<SavedValues> {
        let (db, owner) = (self.family.db(), &self.family.owner);
        let version = self.version(item).await;
        let (series, new) = (series.to_vec(), new.to_vec());
        values::save(db, owner, &self.drawer, item, version, series, new).await
    }

    async fn save(&self, item: &str, new: &[NewValue]) -> Result<SavedValues> {
        let series = [labeled("odometer", "Odometer")];
        self.save_with(item, &series, new).await
    }

    async fn query(&self, filter: ValueFilter) -> Result<Vec<Value>> {
        let (db, owner) = (self.family.db(), &self.family.owner);
        let page = values::query(db, owner, &self.drawer, filter).await?;
        Ok(page.values)
    }
}

#[tokio::test]
async fn a_batch_with_one_bad_value_is_not_saved() {
    let garage = Garage::new().await;
    let first = [km("2026-01-05", 100.0)];
    garage.save(&garage.car, &first).await.unwrap();
    let before = state(&garage.family).await;

    let good = km("2026-01-06", 200.0);
    let at = |measured_at| km(measured_at, 1.0);
    let form = "YYYY-MM-DDTHH:MM";
    for (bad, reason) in [
        (
            NewValue {
                unit: "mi".to_owned(),
                ..at("2026-01-07")
            },
            "is `km`",
        ),
        (
            NewValue {
                unit: " ".to_owned(),
                ..at("2026-01-07")
            },
            "The unit must",
        ),
        (
            NewValue {
                key: "fuel".to_owned(),
                ..at("2026-01-07")
            },
            "new_series",
        ),
        (at("2026-02-30"), form),
        (at("2026-1-7"), form),
        (at("2026-01-07T24:00"), form),
        (at("2026-01-07T8:05"), form),
        (at("2026-01-07T08:05:00"), form),
        (at("2026-01-07T08:05Z"), form),
        (at("2026-01-07 08:05"), form),
        (at("2026-01-06"), "the same key and measured_at"),
        (km("2026-01-07", f64::NAN), "finite"),
        (
            NewValue {
                high: Some(f64::INFINITY),
                ..at("2026-01-07")
            },
            "finite",
        ),
        (
            NewValue {
                low: Some(2.0),
                high: Some(1.0),
                ..at("2026-01-07")
            },
            "`low`",
        ),
        (
            NewValue {
                note: Some("x".repeat(201)),
                ..at("2026-01-07")
            },
            "The note",
        ),
        (
            NewValue {
                note: Some("a\nb".to_owned()),
                ..at("2026-01-07")
            },
            "The note",
        ),
    ] {
        let refused = garage.save(&garage.car, &[good.clone(), bad.clone()]).await;
        let message = refused.unwrap_err().to_string();
        let expected = message.starts_with("values[1]: ") && message.contains(reason);
        assert!(expected, "{bad:?}: {message}");
    }

    // The first value of a new series gives its unit.
    let fuel = |day, unit: &str| NewValue {
        key: "fuel".to_owned(),
        unit: unit.to_owned(),
        ..km(day, 6.5)
    };
    let mixed = [fuel("2026-01-06", "l"), fuel("2026-01-07", "gal")];
    let series = [labeled("fuel", "Fuel")];
    let refused = garage.save_with(&garage.car, &series, &mixed);
    assert!(
        refused
            .await
            .unwrap_err()
            .to_string()
            .starts_with("values[1]")
    );
    for series in [
        vec![labeled("Fuel", "Fuel")],
        vec![labeled("fuel", " ")],
        vec![labeled("fuel", "Fuel"), labeled("fuel", "Fuel")],
    ] {
        let refused = garage
            .save_with(&garage.car, &series, std::slice::from_ref(&good))
            .await;
        let message = refused.unwrap_err().to_string();
        assert!(message.starts_with("new_series["), "{message}");
    }
    assert_eq!(state(&garage.family).await, before);
}

#[tokio::test]
async fn between_1_and_200_are_saved_or_deleted_at_once() {
    let garage = Garage::new().await;
    let (db, owner) = (garage.family.db(), &garage.family.owner);
    let all: Vec<_> = (0..201)
        .map(|minute| {
            km(
                &format!("2026-01-05T{:02}:{:02}", minute / 60, minute % 60),
                1.0,
            )
        })
        .collect();
    let before = state(&garage.family).await;
    for new in [&all[..0], &all[..]] {
        let refused = garage.save(&garage.car, new).await.unwrap_err();
        assert_eq!(refused.to_string(), "Send between 1 and 200 at once.");
    }
    assert_eq!(state(&garage.family).await, before);
    let saved = garage.save(&garage.car, &all[..200]).await.unwrap();
    assert_eq!((saved.version, saved.added, saved.replaced), (2, 200, 0));
    assert_eq!(garage.version(&garage.car).await, 2);

    let before = state(&garage.family).await;
    for size in [0, 201] {
        let ids = vec![UNKNOWN.to_owned(); size];
        let refused = values::delete(db, owner, &garage.drawer, &garage.car, 2, &ids).await;
        let refused = refused.unwrap_err().to_string();
        assert_eq!(refused, "Send between 1 and 200 at once.", "{size}");
    }
    assert_eq!(state(&garage.family).await, before);
}

#[tokio::test]
async fn a_new_series_without_values_is_not_created() {
    let garage = Garage::new().await;
    let series = [labeled("odometer", "Odometer"), labeled("fuel", "Fuel")];
    let new = [km("2026-01-05", 1.0)];
    garage.save_with(&garage.car, &series, &new).await.unwrap();
    // Not in the list of series either way, because it has no values.
    let count = "SELECT COUNT(*) FROM drawer_series";
    assert_eq!(garage.family.app.number(count).await, 1);
}

#[tokio::test]
async fn the_same_time_is_replaced_and_keeps_its_id() {
    let garage = Garage::new().await;
    let (db, owner) = (garage.family.db(), &garage.family.owner);
    let noted = NewValue {
        low: Some(1.0),
        note: Some(" less than ".to_owned()),
        ..km("2026-01-05", 100.0)
    };
    garage.save(&garage.car, &[noted]).await.unwrap();
    let old = garage.query(of_keys(&["odometer"])).await.unwrap();
    assert_eq!(old[0].note.as_deref(), Some("less than"));

    let app = through_mcp(owner);
    let new = vec![km("2026-01-05", 101.0), km("2026-01-05T10:30", 102.0)];
    let saved = values::save(db, &app, &garage.drawer, &garage.car, 2, Vec::new(), new).await;
    let saved = saved.unwrap();
    assert_eq!((saved.version, saved.added, saved.replaced), (3, 1, 1));
    let car = items::read(db, owner, &garage.car).await.unwrap();
    assert_eq!(car.version, 3);
    assert_eq!(car.last_actor, app);
    let van = garage.item("Van").await;
    let saved = garage.save(&van, &[km("2026-01-05", 7.0)]).await.unwrap();
    assert_eq!((saved.added, saved.replaced), (1, 0));

    let new = garage.query(of_keys(&["odometer"])).await.unwrap();
    let numbers: Vec<_> = new.iter().map(|value| value.value).collect();
    assert_eq!(numbers, [101.0, 7.0, 102.0]);
    assert_eq!(new[0].id, old[0].id);
    assert_eq!((new[0].low, &new[0].note), (None, &None));

    let before = state(&garage.family).await;
    let (drawer, car) = (&garage.drawer, &garage.car);
    let stale = vec![km("2026-01-09", 1.0)];
    let stale = values::save(db, owner, drawer, car, 2, Vec::new(), stale).await;
    assert_eq!(outcome(stale), "conflict");
    let ids = [new[0].id.clone()];
    let stale = values::delete(db, owner, drawer, car, 2, &ids).await;
    assert_eq!(outcome(stale), "conflict");
    assert_eq!(state(&garage.family).await, before);
    assert_eq!(
        values::delete(db, owner, drawer, car, 3, &ids)
            .await
            .unwrap(),
        4
    );
    assert_eq!(
        garage.query(of_keys(&["odometer"])).await.unwrap(),
        new[1..]
    );
}

#[tokio::test]
async fn a_series_in_the_trash_is_hidden_but_keeps_its_unit() {
    let garage = Garage::new().await;
    let (db, owner) = (garage.family.db(), &garage.family.owner);
    garage
        .save(&garage.car, &[km("2026-01-05", 100.0)])
        .await
        .unwrap();
    let van = garage.item("Van").await;
    trash::put_item(db, owner, &garage.car).await.unwrap();
    assert!(
        values::series(db, owner, &garage.drawer)
            .await
            .unwrap()
            .is_empty()
    );
    let hidden = garage.query(of_keys(&["odometer"])).await;
    assert_eq!(outcome(hidden), "not found");
    let latest = values::latest::of_item(db, owner, &garage.drawer, &garage.car).await;
    assert!(latest.unwrap().values.is_empty());
    let has_any = values::has_any(db, owner, &garage.drawer).await;
    assert!(!has_any.unwrap());

    let series = [labeled("odometer", "Distance")];
    let miles = [NewValue {
        unit: "mi".to_owned(),
        ..km("2026-01-06", 50.0)
    }];
    let refused = garage.save_with(&van, &series, &miles).await;
    assert_eq!(outcome(refused), "invalid");
    garage
        .save_with(&van, &series, &[km("2026-01-04", 50.0)])
        .await
        .unwrap();
    trash::restore_item(db, owner, &garage.drawer, &garage.car)
        .await
        .unwrap();
    let all = values::series(db, owner, &garage.drawer).await.unwrap();
    let [one] = &all[..] else { panic!("{all:?}") };
    assert_eq!((&*one.label, one.value_count), ("Odometer", 2));
    assert_eq!(
        (&*one.first_at, &*one.last_at),
        ("2026-01-04", "2026-01-05")
    );
    assert_eq!(one.last_value, 100.0);
    let one_unknown = garage.query(of_keys(&["odometer", "fuel"])).await;
    assert_eq!(outcome(one_unknown), "not found");

    // Without any value, the key is free.
    for item in [&garage.car, &van] {
        trash::put_item(db, owner, item).await.unwrap();
        trash::purge_item(db, owner, &garage.drawer, item)
            .await
            .unwrap();
    }
    let bike = garage.item("Bike").await;
    garage.save_with(&bike, &series, &miles).await.unwrap();
    let all = values::series(db, owner, &garage.drawer).await.unwrap();
    assert_eq!((&*all[0].label, &*all[0].unit), ("Distance", "mi"));
}

/// What the actor gets from every operation on values.
async fn attempts(
    garage: &Garage,
    actor: &Actor,
    drawer: &str,
    item: &str,
    id: &str,
) -> Vec<String> {
    let db = garage.family.db();
    let new = vec![km("2026-01-06", 1.0)];
    let ids = [id.to_owned()];
    let filter = ValueFilter {
        item_id: Some(item.to_owned()),
        ..ValueFilter::default()
    };
    // At a wrong version, which must not be told.
    let saved = values::save(db, actor, drawer, item, 9, Vec::new(), new).await;
    [
        values::query(db, actor, drawer, filter).await.map(|_| ()),
        saved.map(|_| ()),
        values::delete(db, actor, drawer, item, 9, &ids)
            .await
            .map(|_| ()),
        values::series(db, actor, drawer).await.map(|_| ()),
        values::latest::of_item(db, actor, drawer, item)
            .await
            .map(|_| ()),
        values::latest::of_series(db, actor, drawer, None)
            .await
            .map(|_| ()),
        values::has_any(db, actor, drawer).await.map(|_| ()),
    ]
    .map(|result| result.map_or_else(|error| error.to_string(), |()| "ok".to_owned()))
    .to_vec()
}

#[tokio::test]
async fn values_exist_only_in_their_own_drawer_and_for_those_who_see_it() {
    let garage = Garage::new().await;
    let family = &garage.family;
    let (db, owner) = (family.db(), &family.owner);
    garage
        .save(&garage.car, &[km("2026-01-05", 100.0)])
        .await
        .unwrap();
    let id = garage
        .query(of_keys(&["odometer"]))
        .await
        .unwrap()
        .remove(0)
        .id;
    let other = drawer(family, owner, Private).await.id;
    let van = garage.item("Van").await;
    garage.save(&van, &[km("2026-01-05", 7.0)]).await.unwrap();
    let before = state(family).await;

    for actor in [&family.member, &family.admin] {
        let refused = attempts(&garage, actor, &garage.drawer, &garage.car, &id).await;
        assert_eq!(refused, ["This drawer does not exist."; 7]);
        let unknown = attempts(&garage, actor, UNKNOWN, UNKNOWN, UNKNOWN).await;
        assert_eq!(refused, unknown);
    }
    // The owner sees both drawers, but the car is only in the first one.
    let refused = attempts(&garage, owner, &other, &garage.car, &id).await;
    assert_eq!(refused[..3], ["This item does not exist."; 3]);
    let other_series = values::latest::of_item(db, owner, &other, &garage.car).await;
    assert!(other_series.unwrap().values.is_empty());

    // The value of another item, after one that could be deleted.
    let own = ValueFilter {
        item_id: Some(van.clone()),
        ..ValueFilter::default()
    };
    let own = garage.query(own).await.unwrap().remove(0).id;
    let refused = values::delete(db, owner, &garage.drawer, &van, 2, &[own, id.clone()]).await;
    assert_eq!(
        refused.unwrap_err().to_string(),
        "ids[1]: This value does not exist."
    );
    assert_eq!(state(family).await, before);

    share_with(family, &garage.drawer, &[&family.member]).await;
    let member = &family.member;
    let new = vec![km("2026-01-06", 110.0)];
    let saved = values::save(db, member, &garage.drawer, &garage.car, 2, Vec::new(), new).await;
    assert_eq!(saved.unwrap().version, 3);
    let deleted = values::delete(db, member, &garage.drawer, &garage.car, 3, &[id]).await;
    assert_eq!(deleted.unwrap(), 4);
}

#[tokio::test]
async fn pages_lose_nothing_when_times_are_equal() {
    let garage = Garage::new().await;
    let (db, owner) = (garage.family.db(), &garage.family.owner);
    for number in 0..5 {
        let item = garage.item("Car").await;
        garage
            .save(&item, &[km("2026-01-05", f64::from(number))])
            .await
            .unwrap();
    }
    let mut seen = Vec::new();
    let mut cursor = None;
    loop {
        let filter = ValueFilter {
            limit: Some(2),
            cursor,
            ..of_keys(&["odometer"])
        };
        let page = values::query(db, owner, &garage.drawer, filter)
            .await
            .unwrap();
        seen.extend(page.values.iter().map(|value| value.value));
        // As the client sends it back.
        cursor = page.next.map(|next| next.to_string().parse().unwrap());
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen, [0.0, 1.0, 2.0, 3.0, 4.0]);

    for bad in [
        String::new(),
        "2026-01-05".to_owned(),
        UNKNOWN.to_owned(),
        format!("2026-01-32_{UNKNOWN}"),
        format!("2026-01-05T10:30:00_{UNKNOWN}"),
        format!("2026-01-05_{}", UNKNOWN.to_uppercase()),
        format!("2026-01-05_{UNKNOWN}_"),
    ] {
        assert_eq!(outcome(bad.parse::<ValueCursor>()), "invalid", "{bad}");
    }
}

#[tokio::test]
async fn both_ends_of_a_period_are_included() {
    let garage = Garage::new().await;
    let times = [
        "2026-01-04T23:59",
        "2026-01-05",
        "2026-01-05T00:00",
        "2026-01-05T23:59",
        "2026-01-06",
    ];
    let new = times.map(|time| km(time, 1.0));
    garage.save(&garage.car, &new).await.unwrap();
    let period = |from: Option<&str>, to: Option<&str>| ValueFilter {
        from: from.map(str::to_owned),
        to: to.map(str::to_owned),
        ..of_keys(&["odometer"])
    };
    for (from, to, expected) in [
        (None, Some("2026-01-05"), &times[..4]),
        (Some("2026-01-05"), Some("2026-01-05"), &times[1..4]),
        (Some("2026-01-05T00:00"), None, &times[2..]),
        (None, Some("2026-01-05T00:00"), &times[..3]),
    ] {
        let found = garage.query(period(from, to)).await.unwrap();
        let found: Vec<_> = found.iter().map(|value| &*value.measured_at).collect();
        assert_eq!(found, expected, "{from:?} {to:?}");
    }
    for bad in [
        period(Some("2026-01-05T10:30Z"), None),
        period(None, Some("tomorrow")),
        ValueFilter::default(),
        of_keys(&["odometer"; 21]),
    ] {
        assert_eq!(outcome(garage.query(bad).await), "invalid");
    }
}

#[tokio::test]
async fn the_limits_also_count_what_is_in_the_trash() {
    let garage = Garage::new().await;
    let old = garage.item("Old").await;
    for sql in [
        "WITH RECURSIVE numbers (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM numbers WHERE n < 499)
         INSERT INTO drawer_series (id, drawer_id, key, label, unit)
             SELECT 's' || n, drawers.id, 's' || n, 'x', 'km' FROM numbers, drawers",
        "WITH RECURSIVE numbers (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM numbers WHERE n < 19999)
         INSERT INTO drawer_values (id, drawer_id, series_id, item_id, measured_at, value)
             SELECT 'v' || n, drawer_id, 's' || min(n, 499), id, printf('%05d', n), n
             FROM numbers, drawer_items WHERE title = 'Old'",
    ] {
        garage.family.app.execute(sql).await;
    }
    // More than a page can have.
    let page = ValueFilter {
        limit: Some(5000),
        ..of_keys(&["s499"])
    };
    assert_eq!(garage.query(page).await.unwrap().len(), 1000);
    let (db, owner) = (garage.family.db(), &garage.family.owner);
    trash::put_item(db, owner, &old).await.unwrap();

    garage
        .save(&garage.car, &[km("2026-01-05", 1.0)])
        .await
        .unwrap();
    let before = state(&garage.family).await;
    let one_more = garage.save(&garage.car, &[km("2026-01-06", 1.0)]).await;
    assert!(one_more.unwrap_err().to_string().contains("20000 values"));
    let fuel = NewValue {
        key: "fuel".to_owned(),
        ..km("2026-01-05", 1.0)
    };
    let one_more = garage
        .save_with(&garage.car, &[labeled("fuel", "Fuel")], &[fuel])
        .await;
    assert!(one_more.unwrap_err().to_string().contains("500 series"));
    assert_eq!(state(&garage.family).await, before);
    // Replacing adds nothing.
    garage
        .save(&garage.car, &[km("2026-01-05", 2.0)])
        .await
        .unwrap();
}
