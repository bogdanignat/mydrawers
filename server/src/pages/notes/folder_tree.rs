use crate::notes::model::Folder;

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
pub fn rows(folders: &[Folder]) -> Vec<FolderRow> {
    let mut rows = Vec::with_capacity(folders.len());
    append(&mut rows, folders, None, "", 0);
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

fn append(
    rows: &mut Vec<FolderRow>,
    folders: &[Folder],
    parent_id: Option<&str>,
    prefix: &str,
    depth: usize,
) {
    for folder in folders {
        if folder.parent_id.as_deref() != parent_id {
            continue;
        }
        let path = format!("{prefix}{}", folder.name);
        let children_prefix = format!("{path} / ");
        let is_inside = |child: &&Folder| child.parent_id.as_ref() == Some(&folder.id);
        let subfolders = folders.iter().filter(is_inside);
        rows.push(FolderRow {
            id: folder.id.clone(),
            parent_id: folder.parent_id.clone(),
            name: folder.name.clone(),
            path,
            depth,
            subfolders: subfolders.count(),
        });
        append(rows, folders, Some(&folder.id), &children_prefix, depth + 1);
    }
}
