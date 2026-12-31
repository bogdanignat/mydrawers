use std::collections::BTreeMap;

use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;

use crate::{
    drawers::{
        accent::Accent,
        model::{Actor, Drawer, DrawerFile, Item, ViewSpec},
    },
    mcp::tools::summary::{Person, Visibility},
};

#[derive(Serialize, JsonSchema)]
pub struct DrawerSummary {
    id: String,
    name: String,
    /// `private`: only its owner and the members in shared_with see the drawer and can change its
    /// items. `shared`: all members do.
    visibility: Visibility,
    /// The members with whom the owner has shared a private drawer. Empty if there are none, and
    /// always for a `shared` one.
    shared_with: Vec<Person>,
    /// False if the drawer belongs to another member, who shared it.
    owned_by_you: bool,
    owner_name: String,
    #[schemars(with = "schema::ViewSpec")]
    view_spec: ViewSpec,
    item_count: i64,
    /// Grows with every change of the drawer itself. Needed by drawers_update.
    version: i64,
    /// The page of the drawer in the web app.
    web_url: String,
}

impl DrawerSummary {
    pub fn new(public_url: &str, actor: &Actor, drawer: Drawer) -> Self {
        Self {
            owned_by_you: drawer.owner_id == actor.user.id,
            web_url: drawer_url(public_url, &drawer.id),
            id: drawer.id,
            name: drawer.name,
            visibility: drawer.visibility.into(),
            shared_with: drawer.members.0.into_iter().map(Person::from).collect(),
            owner_name: drawer.owner_name,
            view_spec: drawer.view_spec,
            item_count: drawer.item_count,
            version: drawer.version,
        }
    }
}

/// An item without its notes.
#[derive(Serialize, JsonSchema)]
pub struct ItemSummary {
    id: String,
    title: String,
    /// The values of the drawer's fields, by key. A field without a value is left out.
    fields: BTreeMap<String, String>,
    /// As YYYY-MM-DD. Missing if the item has no date.
    #[serde(skip_serializing_if = "Option::is_none")]
    due_on: Option<String>,
    /// How many days before due_on the users are reminded. Missing if there is no reminder.
    #[serde(skip_serializing_if = "Option::is_none")]
    remind_days_before: Option<i64>,
    /// Grows with every change. Needed by drawer_items_update.
    version: i64,
    /// The page of the item in the web app, where the user can add files.
    web_url: String,
}

impl ItemSummary {
    pub fn new(public_url: &str, view_spec: &ViewSpec, item: Item) -> Self {
        let web_url = item_url(public_url, &item);
        let mut fields = item.content.fields.0;
        // An item keeps the values of the fields that were removed from its drawer.
        fields.retain(|key, _| view_spec.fields.iter().any(|field| field.key == *key));
        Self {
            id: item.id,
            title: item.content.title,
            fields,
            due_on: item.content.due_on,
            remind_days_before: item.content.remind_days_before,
            version: item.version,
            web_url,
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct ItemDetails {
    #[serde(flatten)]
    item: ItemSummary,
    drawer_id: String,
    /// Empty if it has none.
    notes: String,
    /// Their content cannot be read from here, only the text of those that have one, with
    /// drawer_files_text_read.
    files: Vec<FileSummary>,
}

#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
struct FileSummary {
    id: String,
    name: String,
    size_bytes: i64,
    is_image: bool,
    /// Whether what is written in it was saved with drawer_files_text_write.
    has_text: bool,
    /// How many characters its text has. Missing if it has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    text_chars: Option<i64>,
    /// For the user: it opens only in a browser where he is signed in to the web app.
    download_url: String,
}

impl FileSummary {
    fn new(public_url: &str, file: DrawerFile) -> Self {
        Self {
            download_url: format!("{public_url}/files/{}", file.id),
            id: file.id,
            name: file.name,
            size_bytes: file.size_bytes,
            is_image: file.image_type.is_some(),
            has_text: file.text_chars.is_some(),
            text_chars: file.text_chars,
        }
    }
}

impl ItemDetails {
    pub fn new(
        public_url: &str,
        view_spec: &ViewSpec,
        mut item: Item,
        files: Vec<DrawerFile>,
    ) -> Self {
        let files = files.into_iter();
        Self {
            files: files
                .map(|file| FileSummary::new(public_url, file))
                .collect(),
            drawer_id: item.drawer_id.clone(),
            notes: std::mem::take(&mut item.content.notes),
            item: ItemSummary::new(public_url, view_spec, item),
        }
    }
}

pub fn drawer_url(public_url: &str, id: &str) -> String {
    format!("{public_url}/drawers/{id}")
}

pub fn item_url(public_url: &str, item: &Item) -> String {
    let drawer = drawer_url(public_url, &item.drawer_id);
    format!("{drawer}/items/{}", item.id)
}

// What the model is told about the `ViewSpec` of the drawers module, which reads and checks it.
#[expect(dead_code, reason = "only the schemas are used")]
pub mod schema {
    use super::{JsonSchema, Serialize, schemars};

    /// How the drawer is shown and which fields its items have.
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
        /// without one last. Without it, the last changed come first.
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
        super::Accent::default().to_string()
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
        #[schemars(default)]
        kind: ChartKind,
        /// Only with `field`: the unit of its numbers, such as `km`.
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
}
