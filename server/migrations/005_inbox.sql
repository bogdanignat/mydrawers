-- What a user has to be told. It belongs to the user, not to one of his AI apps.
CREATE TABLE inbox_items (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('reminder', 'list_shared', 'task_assigned')),
    list_id TEXT NOT NULL REFERENCES task_lists (id) ON DELETE CASCADE,
    task_id TEXT REFERENCES tasks (id) ON DELETE CASCADE,
    -- The day of the task that a reminder is about, on the task's own calendar.
    occurs_on TEXT,
    -- Who shared the list or assigned the task.
    caused_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    -- Names what happened, so that nobody is told twice about it.
    cause TEXT NOT NULL,
    visible_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    acknowledged_at INTEGER,
    UNIQUE (user_id, cause),
    CHECK ((kind = 'list_shared') = (task_id IS NULL)),
    CHECK ((kind = 'reminder') = (occurs_on IS NOT NULL))
) STRICT;
CREATE INDEX inbox_items_open ON inbox_items (user_id, visible_at) WHERE acknowledged_at IS NULL;
CREATE INDEX inbox_items_list ON inbox_items (list_id);
CREATE INDEX inbox_items_task ON inbox_items (task_id);
CREATE INDEX inbox_items_caused_by ON inbox_items (caused_by);
CREATE INDEX inbox_items_age ON inbox_items (visible_at);
