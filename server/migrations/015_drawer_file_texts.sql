-- What is written in the files of the items, as Markdown. The server does not read the files: an app does,
-- and sends the text.
CREATE TABLE drawer_file_texts (
    file_id TEXT PRIMARY KEY REFERENCES drawer_files (id) ON DELETE CASCADE,
    -- The item of the file, so that the text goes with it: the file itself waits to be deleted from the
    -- bucket.
    item_id TEXT NOT NULL REFERENCES drawer_items (id) ON DELETE CASCADE,
    content_md TEXT NOT NULL,
    -- `content_md`, lowercased and without diacritics, by the application.
    search_key TEXT NOT NULL,
    -- Of `content_md`, in characters and in bytes of UTF-8.
    char_count INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    -- Who wrote it last.
    actor_type TEXT NOT NULL CHECK (actor_type IN ('user', 'mcp')),
    actor_id TEXT NOT NULL,
    actor_label TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX drawer_file_texts_item ON drawer_file_texts (item_id);
