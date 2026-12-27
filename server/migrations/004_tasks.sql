-- An IANA name, such as `Europe/Bucharest`.
ALTER TABLE users ADD COLUMN timezone TEXT;

-- A shopping list is a list like any other.
CREATE TABLE task_lists (
    id TEXT PRIMARY KEY,
    owner_id TEXT NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    name TEXT NOT NULL,
    visibility TEXT NOT NULL CHECK (visibility IN ('private', 'shared')),
    -- Grows when the list itself is changed, not its tasks.
    version INTEGER NOT NULL,
    last_actor_type TEXT NOT NULL CHECK (last_actor_type IN ('user', 'mcp')),
    last_actor_id TEXT NOT NULL,
    last_actor_label TEXT NOT NULL,
    archived_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX task_lists_owner ON task_lists (owner_id);

CREATE TABLE tasks (
    id TEXT PRIMARY KEY,
    list_id TEXT NOT NULL REFERENCES task_lists (id) ON DELETE RESTRICT,
    title TEXT NOT NULL,
    -- Plain text.
    details TEXT NOT NULL DEFAULT '',
    -- `YYYY-MM-DD` and `HH:MM`, on the calendar and the clock of `timezone`. The time is when the
    -- activity starts.
    due_on TEXT,
    due_time TEXT,
    -- Copied from the user who sets the time, so that a later change of his profile moves nothing.
    timezone TEXT,
    duration_minutes INTEGER CHECK (duration_minutes BETWEEN 1 AND 1440),
    -- Who takes care of it. Gives no access and takes none away.
    assigned_to TEXT REFERENCES users (id) ON DELETE SET NULL,
    completed_at INTEGER,
    completed_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    version INTEGER NOT NULL,
    last_actor_type TEXT NOT NULL CHECK (last_actor_type IN ('user', 'mcp')),
    last_actor_id TEXT NOT NULL,
    last_actor_label TEXT NOT NULL,
    deleted_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    CHECK (due_time IS NULL OR due_on IS NOT NULL),
    CHECK ((due_time IS NULL) = (timezone IS NULL)),
    CHECK (duration_minutes IS NULL OR due_time IS NOT NULL),
    CHECK (completed_by IS NULL OR completed_at IS NOT NULL)
) STRICT;
CREATE INDEX tasks_list ON tasks (list_id, completed_at);
CREATE INDEX tasks_recent ON tasks (updated_at, id);
CREATE INDEX tasks_assigned ON tasks (assigned_to);
CREATE INDEX tasks_completed_by ON tasks (completed_by);
