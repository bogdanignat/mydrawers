-- Links with which an app adds one file to an item. Each is deleted when it is used.
CREATE TABLE drawer_upload_links (
    token_hash BLOB PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES drawer_items (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- What the app was connected with when it asked: one of the two, always of this user.
    grant_id TEXT REFERENCES oauth_grants (id) ON DELETE CASCADE,
    token_id TEXT REFERENCES mcp_tokens (id) ON DELETE CASCADE,
    -- The name of the app.
    label TEXT NOT NULL,
    -- Of the file.
    name TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    CHECK ((grant_id IS NULL) != (token_id IS NULL))
) STRICT;
CREATE INDEX drawer_upload_links_user ON drawer_upload_links (user_id);
