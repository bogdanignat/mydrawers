//! Saving and deleting values. There is no trash for them, so `drawer_values_delete` is final.

use rmcp::{
    Json,
    handler::server::{tool::Extension, wrapper::Parameters},
    schemars::{self, JsonSchema},
    tool, tool_router,
};
use serde::{Deserialize, Serialize};

use crate::{
    drawers::values::{
        self,
        model::{NewSeries, NewValue},
    },
    mcp::{caller::Caller, server::Server, tools::Failure},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
struct SeriesToCreate {
    /// Only a-z, 0-9 and _.
    #[schemars(length(min = 1, max = 30))]
    key: String,
    /// The name that the user sees.
    #[schemars(length(min = 1, max = 40))]
    label: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
struct ValueToSave {
    /// The key of its series.
    key: String,
    /// Must be the unit of the series, such as `km`. Nothing is converted.
    #[schemars(length(min = 1, max = 20))]
    unit: String,
    /// The local time, as YYYY-MM-DD or YYYY-MM-DDTHH:MM, without seconds and without a time zone.
    measured_at: String,
    value: f64,
    /// The value is considered normal from `low` to `high`. Send only the limits that the source
    /// gives.
    low: Option<f64>,
    high: Option<f64>,
    /// What the number alone does not say, such as `less than`. On one line. What is the same for many
    /// values goes once in the notes of the item.
    #[schemars(length(max = 200))]
    note: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveValues {
    drawer_id: String,
    /// The item that the values belong to, such as the car.
    item_id: String,
    /// The version of the item that you have read. The call is refused if it was changed since then.
    expected_version: i64,
    /// Only for keys that are not in drawer_series_list. The unit of a new series is the one of its
    /// values. A key that already exists, or that no value here uses, is ignored.
    #[serde(default)]
    #[schemars(length(max = 200))]
    new_series: Vec<SeriesToCreate>,
    #[schemars(length(min = 1, max = 200))]
    values: Vec<ValueToSave>,
}

#[derive(Serialize, JsonSchema)]
struct Saved {
    /// The new version of the item, for the next call.
    version: i64,
    added: usize,
    /// How many were already there and have the new number now.
    replaced: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DeleteValues {
    drawer_id: String,
    item_id: String,
    /// The version of the item that you have read. The call is refused if it was changed since then.
    expected_version: i64,
    /// Ids from drawer_values_query, all of this item.
    #[schemars(length(min = 1, max = 200))]
    ids: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct Deleted {
    /// The new version of the item, for the next call.
    version: i64,
}

#[tool_router(router = drawer_value_change_tools, vis = "pub(super)")]
impl Server {
    /// Save numbers of an item over time, such as the odometer of a car, all in one call: either all are
    /// saved or none. A value with the same series, item and measured_at is replaced, and the old one is
    /// not kept, so the same import can be sent again. Call drawer_series_list first, and use the series
    /// that fits. A result without a number goes in the notes of the item. The page of the item shows them
    /// in a table, with a row for each series and a column for each of the newest 12 times, so all the
    /// numbers of a document go on its one item, each with its own date.
    #[tool(
        title = "Save values over time",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn drawer_values_save(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<SaveValues>,
    ) -> Result<Json<Saved>, Failure> {
        let series = input.new_series.into_iter().map(|new| NewSeries {
            key: new.key,
            label: new.label,
        });
        let new = input.values.into_iter().map(|new| NewValue {
            key: new.key,
            unit: new.unit,
            measured_at: new.measured_at,
            value: new.value,
            low: new.low,
            high: new.high,
            note: new.note,
        });
        let saved = values::save(
            &self.db,
            &caller.actor,
            &input.drawer_id,
            &input.item_id,
            input.expected_version,
            series.collect(),
            new.collect(),
        );
        let saved = saved.await?;
        Ok(Json(Saved {
            version: saved.version,
            added: saved.added,
            replaced: saved.replaced,
        }))
    }

    /// Delete values of an item for good, all or none: there is no trash for them. Only when the user
    /// asks for it.
    #[tool(
        title = "Delete values forever",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn drawer_values_delete(
        &self,
        Extension(caller): Extension<Caller>,
        Parameters(input): Parameters<DeleteValues>,
    ) -> Result<Json<Deleted>, Failure> {
        let version = values::delete(
            &self.db,
            &caller.actor,
            &input.drawer_id,
            &input.item_id,
            input.expected_version,
            &input.ids,
        );
        let version = version.await?;
        Ok(Json(Deleted { version }))
    }
}
