-- How many days before `due_on` those who see the drawer are told.
ALTER TABLE drawer_items ADD COLUMN remind_days_before INTEGER
    CHECK (remind_days_before BETWEEN 0 AND 365);
-- When the reminder or its date was last changed. What had already passed then has no reminder.
ALTER TABLE drawer_items ADD COLUMN remind_since INTEGER
    CHECK ((remind_days_before IS NULL) = (remind_since IS NULL)
           AND (remind_days_before IS NULL OR due_on IS NOT NULL));
CREATE INDEX drawer_items_remind ON drawer_items (due_on)
    WHERE remind_days_before IS NOT NULL AND trashed_at IS NULL;

-- SQLite cannot change a CHECK, so the inbox is made again. Dropping the old table also deletes the
-- deliveries of its items, so they are kept aside.
CREATE TABLE event_deliveries_backup AS SELECT * FROM event_deliveries;

CREATE TABLE inbox_items_new (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('reminder', 'list_shared', 'task_assigned', 'drawer_due')),
    list_id TEXT REFERENCES task_lists (id) ON DELETE CASCADE,
    task_id TEXT REFERENCES tasks (id) ON DELETE CASCADE,
    drawer_id TEXT REFERENCES drawers (id) ON DELETE CASCADE,
    drawer_item_id TEXT REFERENCES drawer_items (id) ON DELETE CASCADE,
    -- The day of the task that a reminder is about, on the task's own calendar, or the date of the
    -- item in a drawer.
    occurs_on TEXT,
    -- Who shared the list or assigned the task.
    caused_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    -- Names what happened, so that nobody is told twice about it.
    cause TEXT NOT NULL,
    visible_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    acknowledged_at INTEGER,
    UNIQUE (user_id, cause),
    CHECK ((kind = 'drawer_due') = (list_id IS NULL)),
    CHECK ((kind = 'drawer_due') = (drawer_id IS NOT NULL)),
    CHECK ((kind = 'drawer_due') = (drawer_item_id IS NOT NULL)),
    CHECK ((kind IN ('reminder', 'task_assigned')) = (task_id IS NOT NULL)),
    CHECK ((kind IN ('reminder', 'drawer_due')) = (occurs_on IS NOT NULL))
) STRICT;
INSERT INTO inbox_items_new (id, user_id, kind, list_id, task_id, occurs_on, caused_by, cause,
                             visible_at, created_at, acknowledged_at)
    SELECT id, user_id, kind, list_id, task_id, occurs_on, caused_by, cause, visible_at, created_at,
           acknowledged_at
    FROM inbox_items;
DROP TABLE inbox_items;
ALTER TABLE inbox_items_new RENAME TO inbox_items;
CREATE INDEX inbox_items_open ON inbox_items (user_id, visible_at) WHERE acknowledged_at IS NULL;
CREATE INDEX inbox_items_list ON inbox_items (list_id);
CREATE INDEX inbox_items_task ON inbox_items (task_id);
CREATE INDEX inbox_items_drawer ON inbox_items (drawer_id);
CREATE INDEX inbox_items_drawer_item ON inbox_items (drawer_item_id);
CREATE INDEX inbox_items_caused_by ON inbox_items (caused_by);
CREATE INDEX inbox_items_age ON inbox_items (visible_at);

INSERT INTO event_deliveries (subscription_id, item_id, attempts, next_attempt_at)
    SELECT subscription_id, item_id, attempts, next_attempt_at FROM event_deliveries_backup;
DROP TABLE event_deliveries_backup;
