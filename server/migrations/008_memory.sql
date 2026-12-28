-- Short facts about the family and its members, one on each row.
CREATE TABLE memories (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    visibility TEXT NOT NULL CHECK (visibility IN ('private', 'shared')),
    topic TEXT NOT NULL DEFAULT '',
    text TEXT NOT NULL,
    -- `topic` and `text` lowercased and NFC normalized by the application, because SQLite folds only
    -- ASCII.
    search_key TEXT NOT NULL,
    version INTEGER NOT NULL,
    last_actor_type TEXT NOT NULL CHECK (last_actor_type IN ('user', 'mcp')),
    last_actor_id TEXT NOT NULL,
    last_actor_label TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX idx_memories_owner ON memories (owner_id);
