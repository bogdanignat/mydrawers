-- What those who see an item write to each other about it. There is no trash for them.
CREATE TABLE drawer_comments (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES drawer_items (id) ON DELETE CASCADE,
    -- Who wrote it.
    actor_type TEXT NOT NULL CHECK (actor_type IN ('user', 'mcp')),
    actor_id TEXT NOT NULL,
    actor_label TEXT NOT NULL,
    -- Plain text.
    text TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX drawer_comments_item ON drawer_comments (item_id, created_at, id);
