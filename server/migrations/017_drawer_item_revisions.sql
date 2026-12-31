-- When it was last changed who sees the drawer. What was replaced until then, also in that same second, may
-- be private, so only the owner sees it.
ALTER TABLE drawers ADD COLUMN history_from INTEGER NOT NULL DEFAULT 0;

-- What an item had before, saved with every change of its content.
CREATE TABLE drawer_item_revisions (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES drawer_items (id) ON DELETE CASCADE,
    -- The last version of the item that had this content.
    version INTEGER NOT NULL,
    title TEXT NOT NULL,
    notes TEXT NOT NULL,
    -- As in drawer_items, also with the values of fields that were removed from the drawer.
    fields TEXT NOT NULL,
    due_on TEXT,
    remind_days_before INTEGER,
    -- Who replaced this content, at created_at.
    actor_type TEXT NOT NULL CHECK (actor_type IN ('user', 'mcp')),
    actor_id TEXT NOT NULL,
    actor_label TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (item_id, version)
) STRICT;
