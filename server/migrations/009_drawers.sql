-- Collections of similar things, such as books or medicines.
CREATE TABLE drawers (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    name TEXT NOT NULL,
    visibility TEXT NOT NULL CHECK (visibility IN ('private', 'shared')),
    -- JSON, validated by the application: the fields of the items and how they are shown.
    view_spec TEXT NOT NULL,
    -- Grows when the drawer itself is changed, not its items.
    version INTEGER NOT NULL,
    last_actor_type TEXT NOT NULL CHECK (last_actor_type IN ('user', 'mcp')),
    last_actor_id TEXT NOT NULL,
    last_actor_label TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX drawers_owner ON drawers (owner_id);

CREATE TABLE drawer_items (
    id TEXT PRIMARY KEY,
    drawer_id TEXT NOT NULL REFERENCES drawers (id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    -- Plain text.
    notes TEXT NOT NULL DEFAULT '',
    -- A JSON object with a string for each key. Keeps the values of fields that were later removed
    -- from `view_spec`.
    fields TEXT NOT NULL DEFAULT '{}',
    -- `YYYY-MM-DD`.
    due_on TEXT,
    -- `title`, `notes` and the values of `fields`, lowercased and NFC normalized by the application,
    -- because SQLite folds only ASCII.
    search_key TEXT NOT NULL,
    version INTEGER NOT NULL,
    last_actor_type TEXT NOT NULL CHECK (last_actor_type IN ('user', 'mcp')),
    last_actor_id TEXT NOT NULL,
    last_actor_label TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX drawer_items_recent ON drawer_items (drawer_id, updated_at, id);
CREATE INDEX drawer_items_due ON drawer_items (due_on) WHERE due_on IS NOT NULL;

-- The content is in the bucket, under `files/<id>`.
CREATE TABLE drawer_files (
    id TEXT PRIMARY KEY,
    -- Without an item, the file has to be deleted from the bucket.
    item_id TEXT REFERENCES drawer_items (id) ON DELETE SET NULL,
    name TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    -- Only for images that can be shown.
    image_type TEXT CHECK (image_type IN ('jpeg', 'png', 'webp', 'gif')),
    uploaded_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    -- Empty until the content is in the bucket.
    stored_at INTEGER
) STRICT;
CREATE INDEX drawer_files_item ON drawer_files (item_id);
CREATE INDEX drawer_files_sweep ON drawer_files (item_id) WHERE item_id IS NULL OR stored_at IS NULL;
