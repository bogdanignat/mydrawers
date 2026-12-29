//! Drawers of the family and what is in them.

use mydrawers::{
    drawers::{
        items,
        model::{Actor, Drawer, Item, ItemUpdate, ViewSpec, Visibility},
        service,
    },
    storage::Storage,
};

use super::family::Family;

/// Enough for its type to be recognized.
pub const PNG: &[u8] = b"\x89PNG\r\n\x1A\n and the rest";

pub async fn new_drawer(
    family: &Family,
    owner: &Actor,
    visibility: Visibility,
    view_spec: ViewSpec,
) -> Drawer {
    let created = service::create(family.db(), owner, "Books", visibility, view_spec).await;
    created.unwrap()
}

pub fn titled(title: &str) -> ItemUpdate {
    ItemUpdate {
        title: Some(title.to_owned()),
        ..ItemUpdate::default()
    }
}

pub fn fields(values: &[(&str, &str)]) -> ItemUpdate {
    let values = values.iter();
    ItemUpdate {
        fields: values
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        ..ItemUpdate::default()
    }
}

pub async fn add(family: &Family, actor: &Actor, drawer_id: &str, new: ItemUpdate) -> Item {
    let created = items::create(family.db(), actor, drawer_id, vec![new]).await;
    created.unwrap().remove(0)
}

/// How many files a storage in memory has.
pub fn stored(storage: &Storage) -> usize {
    let Storage::Memory(files) = storage else {
        panic!("not in memory");
    };
    files.lock().unwrap().len()
}
