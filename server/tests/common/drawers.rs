//! Drawers of the family and what is in them.

use mydrawers::{
    drawers::{
        items,
        model::{Actor, Drawer, DrawerUpdate, Item, ItemUpdate, ViewSpec, Visibility},
        service,
    },
    storage::{Content, Storage},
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

/// Makes a drawer of the owner private and shares it only with these members. Returns its new version.
pub async fn share_with(family: &Family, drawer_id: &str, members: &[&Actor]) -> i64 {
    let (db, owner) = (family.db(), &family.owner);
    let ids = members.iter().map(|member| member.user.id.clone());
    let update = DrawerUpdate {
        visibility: Some(Visibility::Private),
        member_ids: Some(ids.collect()),
        ..DrawerUpdate::default()
    };
    let old = service::read(db, owner, drawer_id).await.unwrap();
    let updated = service::update(db, owner, drawer_id, old.version, update).await;
    updated.unwrap()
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
    let Content::Memory(files) = &storage.content else {
        panic!("not in memory");
    };
    files.lock().unwrap().len()
}
