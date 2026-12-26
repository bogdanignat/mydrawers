CREATE TABLE folders (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    parent_id TEXT,
    name TEXT NOT NULL,
    -- `name` lowercased and NFC normalized by the application, because SQLite folds only ASCII.
    name_key TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- The target of the composite keys that keep folders and notes under one owner.
    UNIQUE (id, owner_id),
    FOREIGN KEY (parent_id, owner_id) REFERENCES folders (id, owner_id) ON DELETE RESTRICT
) STRICT;
CREATE UNIQUE INDEX folders_name ON folders (owner_id, coalesce(parent_id, ''), name_key);
CREATE INDEX folders_parent ON folders (parent_id, owner_id);

CREATE TABLE notes (
    -- The rowid used by notes_fts; a declared column stays the same after a VACUUM.
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE,
    owner_id TEXT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    folder_id TEXT,
    title TEXT NOT NULL,
    content_md TEXT NOT NULL,
    visibility TEXT NOT NULL CHECK (visibility IN ('private', 'shared')),
    -- Older revisions may hold private text, so only the owner can see them.
    shared_from_version INTEGER,
    version INTEGER NOT NULL,
    last_actor_type TEXT NOT NULL CHECK (last_actor_type IN ('user', 'mcp')),
    last_actor_id TEXT NOT NULL,
    last_actor_label TEXT NOT NULL,
    deleted_at INTEGER,
    deleted_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    CHECK ((visibility = 'shared') = (shared_from_version IS NOT NULL)),
    FOREIGN KEY (folder_id, owner_id) REFERENCES folders (id, owner_id)
) STRICT;
CREATE INDEX notes_owner ON notes (owner_id);
CREATE INDEX notes_folder ON notes (folder_id, owner_id);
CREATE INDEX notes_recent ON notes (updated_at, id);
CREATE INDEX notes_deleted_by ON notes (deleted_by);

-- ON DELETE SET NULL on the composite key would also clear owner_id.
CREATE TRIGGER folders_delete BEFORE DELETE ON folders BEGIN
    UPDATE notes SET folder_id = NULL WHERE folder_id = old.id;
END;

CREATE TABLE note_tags (
    note_id TEXT NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    PRIMARY KEY (note_id, tag)
) STRICT;
CREATE INDEX note_tags_tag ON note_tags (tag);

-- Past titles and contents, saved when they are replaced.
CREATE TABLE note_revisions (
    id TEXT PRIMARY KEY,
    note_id TEXT NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
    -- The last version of the note that had this text.
    version INTEGER NOT NULL,
    title TEXT NOT NULL,
    content_md TEXT NOT NULL,
    -- Who replaced this text, at created_at.
    actor_type TEXT NOT NULL CHECK (actor_type IN ('user', 'mcp')),
    actor_id TEXT NOT NULL,
    actor_label TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (note_id, version)
) STRICT;

CREATE VIRTUAL TABLE notes_fts USING fts5 (
    title,
    content_md,
    content = 'notes',
    content_rowid = 'seq',
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER notes_fts_insert AFTER INSERT ON notes BEGIN
    INSERT INTO notes_fts (rowid, title, content_md) VALUES (new.seq, new.title, new.content_md);
END;
CREATE TRIGGER notes_fts_delete AFTER DELETE ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, content_md)
    VALUES ('delete', old.seq, old.title, old.content_md);
END;
CREATE TRIGGER notes_fts_update AFTER UPDATE OF title, content_md ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, content_md)
    VALUES ('delete', old.seq, old.title, old.content_md);
    INSERT INTO notes_fts (rowid, title, content_md) VALUES (new.seq, new.title, new.content_md);
END;
