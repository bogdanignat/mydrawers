//! Folders as the pages of notes and of drawers show them.

use serde::Deserialize;

use crate::{drawers, notes};

/// What the tree needs of a folder, from any module.
pub struct FolderEntry<'a> {
    id: &'a str,
    parent_id: Option<&'a str>,
    name: &'a str,
}

impl<'a> From<&'a notes::model::Folder> for FolderEntry<'a> {
    fn from(folder: &'a notes::model::Folder) -> Self {
        Self {
            id: &folder.id,
            parent_id: folder.parent_id.as_deref(),
            name: &folder.name,
        }
    }
}

impl<'a> From<&'a drawers::model::Folder> for FolderEntry<'a> {
    fn from(folder: &'a drawers::model::Folder) -> Self {
        Self {
            id: &folder.id,
            parent_id: folder.parent_id.as_deref(),
            name: &folder.name,
        }
    }
}

/// A folder with its place in the tree.
pub struct FolderRow {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    /// The name after those of its parents.
    pub path: String,
    pub depth: usize,
    /// How many folders are directly in it.
    pub subfolders: usize,
}

impl FolderRow {
    /// The part of `path` before the name, empty at the top level.
    pub fn parents(&self) -> &str {
        self.path.strip_suffix(&self.name).unwrap_or_default()
    }
}

/// Every folder right after its parent, otherwise in the order of `folders`.
pub fn rows<'a, F>(folders: &'a [F]) -> Vec<FolderRow>
where
    FolderEntry<'a>: From<&'a F>,
{
    let folders: Vec<_> = folders.iter().map(FolderEntry::from).collect();
    let mut rows = Vec::with_capacity(folders.len());
    append(&mut rows, &folders, None, "", 0);
    rows
}

/// Where the folder `id` can be moved: not into itself or its subfolders, which are right after it.
pub fn outside<'a>(rows: &'a [FolderRow], id: &str) -> Vec<&'a FolderRow> {
    let mut depth = None;
    let is_outside = |row: &&FolderRow| {
        if depth.is_none_or(|depth| row.depth <= depth) {
            depth = (row.id == id).then_some(row.depth);
        }
        depth.is_none()
    };
    rows.iter().filter(is_outside).collect()
}

/// The value of a folder `<select>`, where the empty option means no folder.
pub fn chosen(folder_id: &str) -> Option<&str> {
    Some(folder_id).filter(|id| !id.is_empty())
}

#[derive(Default, Deserialize)]
pub struct CreateForm {
    pub name: String,
    pub parent: String,
}

#[derive(Deserialize)]
pub struct RenameForm {
    pub name: String,
}

#[derive(Deserialize)]
pub struct MoveForm {
    pub parent: String,
}

fn append(
    rows: &mut Vec<FolderRow>,
    folders: &[FolderEntry],
    parent_id: Option<&str>,
    prefix: &str,
    depth: usize,
) {
    for folder in folders {
        if folder.parent_id != parent_id {
            continue;
        }
        let path = format!("{prefix}{}", folder.name);
        let children_prefix = format!("{path} / ");
        let is_inside = |child: &&FolderEntry| child.parent_id == Some(folder.id);
        let subfolders = folders.iter().filter(is_inside);
        rows.push(FolderRow {
            id: folder.id.to_owned(),
            parent_id: folder.parent_id.map(str::to_owned),
            name: folder.name.to_owned(),
            path,
            depth,
            subfolders: subfolders.count(),
        });
        append(rows, folders, Some(folder.id), &children_prefix, depth + 1);
    }
}
