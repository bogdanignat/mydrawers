use std::collections::BTreeMap;

use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;

pub(super) use super::schema;
use crate::{
    actor::name_without_email,
    drawers::{
        model::{Actor, Drawer, DrawerFile, Item, ViewSpec},
        query::{GroupTotal, Totals},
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
            owner_name: name_without_email(&drawer.owner_name),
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
    /// The folder it is in, as in drawer_folders_list. Missing at the top level of the drawer.
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_id: Option<String>,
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
    /// False if someone else made the last change, even to what you own. True does not mean all of it is yours.
    changed_by_you: bool,
    /// The page of the item in the web app, where the user can add files.
    web_url: String,
}

impl ItemSummary {
    pub fn new(public_url: &str, actor: &Actor, view_spec: &ViewSpec, item: Item) -> Self {
        let web_url = item_url(public_url, &item);
        let mut fields = item.content.fields.0;
        // An item keeps the values of the fields that were removed from its drawer.
        fields.retain(|key, _| view_spec.fields.iter().any(|field| field.key == *key));
        Self {
            id: item.id,
            title: item.content.title,
            folder_id: item.folder_id,
            fields,
            due_on: item.content.due_on,
            remind_days_before: item.content.remind_days_before,
            version: item.version,
            changed_by_you: item.last_actor.is_same_user(actor),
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
        actor: &Actor,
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
            item: ItemSummary::new(public_url, actor, view_spec, item),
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

/// Of all the items that match, not only of those listed.
#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
pub struct TotalsSummary {
    /// The key from sum_field.
    field: String,
    /// One for each unit and, with group_by, for each value of that. Never add up different units.
    groups: Vec<GroupSummary>,
    /// How many matching items have a value that is not in the totals, because it has no unit or is not a
    /// plain number with at most 6 decimals. Those without a value are not counted here.
    skipped: i64,
}

/// The numbers are exact, written as text.
#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
struct GroupSummary {
    unit: String,
    /// The value of group_by. Missing without group_by, and for the items that have no value there.
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    /// How many items were added up.
    count: i64,
    sum: String,
    min: String,
    max: String,
}

impl From<Totals> for TotalsSummary {
    fn from(totals: Totals) -> Self {
        Self {
            field: totals.field,
            groups: totals.groups.into_iter().map(Into::into).collect(),
            skipped: totals.skipped,
        }
    }
}

impl From<GroupTotal> for GroupSummary {
    fn from(total: GroupTotal) -> Self {
        Self {
            unit: total.unit,
            group: total.group,
            count: total.count,
            sum: total.sum.to_string(),
            min: total.min.to_string(),
            max: total.max.to_string(),
        }
    }
}
