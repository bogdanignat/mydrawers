use super::cursor::ValueCursor;
use crate::drawers::model::Item;

/// What the values of a drawer measure. Only with values on items outside the trash, of which these are.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Series {
    pub key: String,
    pub label: String,
    pub unit: String,
    pub value_count: i64,
    pub first_at: String,
    pub last_at: String,
    pub last_value: f64,
    /// The limits of the last value.
    pub last_low: Option<f64>,
    pub last_high: Option<f64>,
}

impl Series {
    /// Like `Value::outside`, for the last value.
    pub fn last_outside(&self) -> Option<&'static str> {
        side(self.last_value, self.last_low, self.last_high)
    }
}

/// A series that may have values only in the trash.
#[derive(Debug, sqlx::FromRow)]
pub struct KnownSeries {
    pub id: String,
    pub key: String,
    pub unit: String,
}

/// Its unit comes from its values.
#[derive(Debug, Clone)]
pub struct NewSeries {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, Default)]
pub struct NewValue {
    /// Of its series.
    pub key: String,
    pub unit: String,
    pub measured_at: String,
    pub value: f64,
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Value {
    pub id: String,
    pub item_id: String,
    pub item_title: String,
    /// Of its series, like the label and the unit.
    pub key: String,
    pub label: String,
    pub unit: String,
    pub measured_at: String,
    pub value: f64,
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub note: Option<String>,
}

impl Value {
    /// On which side of its limits, which are themselves normal, or None if it is between them.
    pub fn outside(&self) -> Option<&'static str> {
        side(self.value, self.low, self.high)
    }
}

fn side(value: f64, low: Option<f64>, high: Option<f64>) -> Option<&'static str> {
    if low.is_some_and(|low| value < low) {
        return Some("below");
    }
    high.is_some_and(|high| value > high).then_some("above")
}

/// The newest value that an item has in a series.
#[derive(Debug, sqlx::FromRow)]
pub struct NewestValue {
    #[sqlx(flatten)]
    pub value: Value,
    /// How many the item has in this series.
    pub value_count: i64,
}

/// What the page of an item shows.
#[derive(Debug)]
pub struct ItemValues {
    /// One from each series, by the name of the series.
    pub newest: Vec<NewestValue>,
    /// The newest times at which anything was measured, the newest first.
    pub moments: Vec<String>,
    /// There are also older times.
    pub has_older: bool,
    /// All those measured at these times.
    pub recent: Vec<Value>,
}

/// Needs some keys or an item.
#[derive(Debug, Default)]
pub struct ValueFilter {
    pub keys: Vec<String>,
    pub item_id: Option<String>,
    /// Inclusive, like `to`. With a time, the values of that day that have only the day are left out.
    pub from: Option<String>,
    /// A day without a time is a whole day.
    pub to: Option<String>,
    pub limit: Option<u32>,
    pub cursor: Option<ValueCursor>,
}

#[derive(Debug)]
pub struct ValuePage {
    /// The oldest first.
    pub values: Vec<Value>,
    /// Where the next page starts.
    pub next: Option<ValueCursor>,
}

#[derive(Debug, Default)]
pub struct LatestValues {
    /// The newest first.
    pub values: Vec<Value>,
    pub has_more: bool,
}

#[derive(Debug)]
pub struct ShownSeries {
    /// All those of the drawer.
    pub all: Vec<Series>,
    /// None if the drawer has no series.
    pub shown: Option<Series>,
    /// The only one whose values are in `latest`, if it was asked for.
    pub item: Option<Item>,
    /// Of the one that is shown.
    pub latest: LatestValues,
}

#[derive(Debug)]
pub struct SavedValues {
    /// The new one of the item.
    pub version: i64,
    pub added: usize,
    pub replaced: usize,
}
