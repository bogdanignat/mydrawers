-- A memory and what it has said over time. The old table is renamed first: if it were dropped while the
-- versions refer to it, they would be deleted with it.
ALTER TABLE memories RENAME TO memories_before;

-- One row for each fact, which stays the same.
CREATE TABLE memories (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    created_at INTEGER NOT NULL
) STRICT;
INSERT INTO memories (id, owner_id, created_at)
    SELECT id, owner_id, created_at FROM memories_before;

-- One row for each change. Rows are only added, and the one with the highest version is the current one.
-- What was replaced before this migration is lost, so the first version can be higher than 1.
CREATE TABLE memory_versions (
    memory_id TEXT NOT NULL REFERENCES memories (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    visibility TEXT NOT NULL CHECK (visibility IN ('private', 'shared')),
    topic TEXT NOT NULL DEFAULT '',
    text TEXT NOT NULL,
    -- `topic` and `text` lowercased and NFC normalized by the application, because SQLite folds only
    -- ASCII.
    search_key TEXT NOT NULL,
    -- Who made this version, at updated_at.
    last_actor_type TEXT NOT NULL CHECK (last_actor_type IN ('user', 'mcp')),
    last_actor_id TEXT NOT NULL,
    last_actor_label TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (memory_id, version)
) STRICT;
INSERT INTO memory_versions (memory_id, version, visibility, topic, text, search_key, last_actor_type,
                             last_actor_id, last_actor_label, updated_at)
    SELECT id, version, visibility, topic, text, search_key, last_actor_type, last_actor_id,
           last_actor_label, updated_at
    FROM memories_before;

DROP TABLE memories_before;
CREATE INDEX idx_memories_owner ON memories (owner_id);
