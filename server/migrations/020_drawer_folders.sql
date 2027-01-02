-- Folders in a drawer, such as the receipts of each year. Everyone who sees the drawer sees and changes them.
CREATE TABLE drawer_folders (
    id TEXT PRIMARY KEY,
    drawer_id TEXT NOT NULL REFERENCES drawers (id) ON DELETE CASCADE,
    parent_id TEXT,
    name TEXT NOT NULL,
    -- `name`, lowercased and NFC normalized by the application, because SQLite folds only ASCII.
    name_key TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- Only for the foreign key below.
    UNIQUE (id, drawer_id),
    -- Checked at the end of the statement: a drawer is deleted with all its folders, but a folder that still
    -- has others in it cannot be deleted.
    FOREIGN KEY (parent_id, drawer_id) REFERENCES drawer_folders (id, drawer_id)
) STRICT;
CREATE UNIQUE INDEX drawer_folders_name ON drawer_folders (drawer_id, coalesce(parent_id, ''), name_key);
CREATE INDEX drawer_folders_parent ON drawer_folders (parent_id, drawer_id);

ALTER TABLE drawer_items ADD COLUMN folder_id TEXT REFERENCES drawer_folders (id);
CREATE INDEX drawer_items_folder ON drawer_items (folder_id, drawer_id);

-- A composite foreign key would need the table to be rebuilt, which would take the files from their items.
CREATE TRIGGER drawer_items_folder_insert BEFORE INSERT ON drawer_items
WHEN NEW.folder_id IS NOT NULL
    AND NOT EXISTS (SELECT 1 FROM drawer_folders WHERE id = NEW.folder_id AND drawer_id = NEW.drawer_id)
BEGIN
    SELECT RAISE(ABORT, 'folder belongs to another drawer');
END;

CREATE TRIGGER drawer_items_folder_update BEFORE UPDATE OF folder_id, drawer_id ON drawer_items
WHEN NEW.folder_id IS NOT NULL
    AND NOT EXISTS (SELECT 1 FROM drawer_folders WHERE id = NEW.folder_id AND drawer_id = NEW.drawer_id)
BEGIN
    SELECT RAISE(ABORT, 'folder belongs to another drawer');
END;

CREATE TRIGGER drawer_folders_delete BEFORE DELETE ON drawer_folders BEGIN
    UPDATE drawer_items SET folder_id = NULL WHERE folder_id = OLD.id;
END;
