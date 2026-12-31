-- Two items that belong together, also from different drawers. A link has no direction: the smaller id
-- is always first, so a pair is there only once and an item is never linked to itself.
CREATE TABLE drawer_item_links (
    item_a TEXT NOT NULL REFERENCES drawer_items (id) ON DELETE CASCADE,
    item_b TEXT NOT NULL REFERENCES drawer_items (id) ON DELETE CASCADE,
    -- Who linked them.
    actor_type TEXT NOT NULL CHECK (actor_type IN ('user', 'mcp')),
    actor_id TEXT NOT NULL,
    actor_label TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (item_a, item_b),
    CHECK (item_a < item_b)
) STRICT;
CREATE INDEX drawer_item_links_b ON drawer_item_links (item_b);
