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
    -- Copied from the user who sets the time, also the one of a reminder, so that a later change of
    -- his profile moves nothing.
    timezone TEXT,
    duration_minutes INTEGER CHECK (duration_minutes BETWEEN 1 AND 1440),
    -- `due_on` is the first day from which the task repeats, and `repeat_until` the last one.
    repeat_every TEXT CHECK (repeat_every IN ('daily', 'weekly')),
    -- As `mon,wed`, from Monday on. Without it, the weekday of `due_on`.
    repeat_weekdays TEXT,
    repeat_until TEXT,
    -- At most one of them: how long before `due_time` or, for a task without a time, `HH:MM` on its
    -- day.
    reminder_minutes INTEGER CHECK (reminder_minutes BETWEEN 0 AND 1440),
    reminder_time TEXT,
    -- When the schedule or the reminder was last changed. What had already started then gets no
    -- reminder.
    reminder_since INTEGER,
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
    CHECK ((due_time IS NULL AND reminder_time IS NULL) = (timezone IS NULL)),
    CHECK (reminder_minutes IS NULL OR due_time IS NOT NULL),
    CHECK (reminder_time IS NULL OR (due_on IS NOT NULL AND due_time IS NULL)),
    CHECK ((reminder_minutes IS NULL AND reminder_time IS NULL) = (reminder_since IS NULL)),
    CHECK (duration_minutes IS NULL OR due_time IS NOT NULL),
    CHECK (completed_by IS NULL OR completed_at IS NOT NULL),
    CHECK (repeat_every IS NULL OR due_on IS NOT NULL),
    CHECK (repeat_weekdays IS NULL OR (repeat_every IS 'weekly' AND repeat_weekdays <> '')),
    CHECK (repeat_until IS NULL OR repeat_every IS NOT NULL),
    CHECK (repeat_every IS NULL OR completed_at IS NULL)
) STRICT;
CREATE INDEX tasks_list ON tasks (list_id, completed_at);
CREATE INDEX tasks_recent ON tasks (updated_at, id);
CREATE INDEX tasks_assigned ON tasks (assigned_to);
CREATE INDEX tasks_completed_by ON tasks (completed_by);
CREATE INDEX tasks_reminder ON tasks (due_on) WHERE reminder_since IS NOT NULL;

-- The days of repeating tasks that were done or skipped. The other days are not stored.
CREATE TABLE task_occurrences (
    task_id TEXT NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    -- A day on the calendar of the task's own time zone.
    occurs_on TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('done', 'skipped')),
    marked_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    marked_at INTEGER NOT NULL,
    PRIMARY KEY (task_id, occurs_on)
) STRICT;
CREATE INDEX task_occurrences_day ON task_occurrences (occurs_on);
CREATE INDEX task_occurrences_marked_by ON task_occurrences (marked_by);
