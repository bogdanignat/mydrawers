//! What the model is told about the `ViewSpec` of the drawers module, which reads and checks it.

use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;

use crate::drawers::accent::Accent;

/// How the drawer is shown and which fields its items have. Never write HTML or styles.
#[derive(JsonSchema)]
#[schemars(inline, deny_unknown_fields)]
pub struct ViewSpec {
    /// `shelf`: covers on a shelf, such as books. `gallery`: large pictures. `table`: one
    /// row for each item, with `columns`, to compare the items. `list`: simple rows. A table of
    /// numbers inside one item needs no layout: save them with drawer_values_save.
    layout: Layout,
    /// The color of the drawer: one of the names or, for any color that the user asks for,
    /// `#rrggbb`, such as `#c2410c`. Defaults to `slate`.
    #[schemars(
        default = "default_accent",
        regex(pattern = "^(slate|amber|emerald|sky|rose|violet|#[0-9a-fA-F]{6})$")
    )]
    accent: String,
    /// Short facts that most items have. Every item also has a title, notes and a date, so do not
    /// add fields for them, nor for numbers that change over time.
    #[schemars(default, length(max = 12))]
    fields: Vec<Field>,
    /// Key of the field shown under the title.
    subtitle: Option<String>,
    /// Key of the field shown as a badge, such as a status.
    badge: Option<String>,
    /// Keys of the fields shown by the `table` layout, in their order.
    #[schemars(default, length(max = 6))]
    columns: Vec<String>,
    /// The order of the items, in the web app and in drawer_items_list. Key of a field of the kind
    /// `date`, or `due_on` for the date that every item has: the newest dates come first, the items
    /// without one last. Without it, the last changed come first. Set it when the dates matter more, such
    /// as for documents or receipts, or when the user asks for the newest first.
    #[schemars(skip_serializing_if = "Option::is_none")]
    newest_by: Option<String>,
    /// What the date of an item means in this drawer, such as `Expires`.
    #[schemars(length(min = 1, max = 30))]
    due_label: Option<String>,
    /// Charts of numbers over time, each of another series or field.
    #[schemars(default, length(max = 3))]
    charts: Vec<ChartSpec>,
}

#[derive(JsonSchema)]
#[schemars(inline, rename_all = "lowercase")]
enum Layout {
    Shelf,
    Table,
    List,
    Gallery,
}

fn default_accent() -> String {
    Accent::default().to_string()
}

#[derive(JsonSchema)]
#[schemars(inline, deny_unknown_fields)]
struct Field {
    /// Only a-z, 0-9 and _. Items keep their values under it, so do not change it later.
    #[schemars(length(min = 1, max = 30))]
    key: String,
    /// The name that the user sees.
    #[schemars(length(min = 1, max = 40))]
    label: String,
    kind: Kind,
    /// The allowed values. Required for the kind `choice`, not allowed for the others.
    #[schemars(default, length(max = 10), inner(length(min = 1, max = 40)))]
    choices: Vec<String>,
    /// Only for the kind `number`: the unit of all its values, such as `km` or `EUR`. Not together with
    /// `unit_from`. A field needs one of them for the totals of drawer_items_list, so that units or
    /// currencies are never mixed: set one for every field for amounts.
    #[schemars(length(min = 1, max = 20), skip_serializing_if = "Option::is_none")]
    unit: Option<String>,
    /// Only for the kind `number`: key of the field of the kind `text` or `choice` that has the unit of
    /// each value, such as its currency.
    #[schemars(skip_serializing_if = "Option::is_none")]
    unit_from: Option<String>,
}

#[derive(JsonSchema)]
#[schemars(inline, rename_all = "lowercase")]
enum Kind {
    Text,
    Number,
    Date,
    Choice,
}

/// Either `series`, or `field` with `by`.
#[derive(JsonSchema)]
#[schemars(inline, deny_unknown_fields)]
struct ChartSpec {
    /// Key of a series of values, as in drawer_values_save. Not together with `field`,
    /// `by` or `unit`.
    #[schemars(length(min = 1, max = 30))]
    series: Option<String>,
    /// Key of a field of the kind `number`: one point for each item.
    field: Option<String>,
    /// Required with `field`: the date of each point. Key of a field of the kind `date`, or
    /// `due_on` for the date that every item has.
    by: Option<String>,
    /// The bars of `bar` start from zero. Values outside their limits are red in both.
    #[schemars(default)]
    kind: ChartKind,
    /// Only with `field`: the unit of its numbers, such as `km`. Without it, the `unit` of the field.
    #[schemars(length(min = 1, max = 20))]
    unit: Option<String>,
    /// The first day to show, as YYYY-MM-DD. Without it, there is no first day: the chart still
    /// shows at most its newest 200 values.
    #[schemars(skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    /// The last day to show, as YYYY-MM-DD, with all its values. Not before `from`. Without it, the
    /// chart also shows new values.
    #[schemars(skip_serializing_if = "Option::is_none")]
    to: Option<String>,
}

// `Serialize` is for the default in the schema.
#[derive(Default, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
enum ChartKind {
    #[default]
    Line,
    Bar,
}
