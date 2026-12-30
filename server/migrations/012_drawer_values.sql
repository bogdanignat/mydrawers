-- Numbers that the items of a drawer have over time, such as the odometer of a car.
CREATE TABLE drawer_series (
    id TEXT PRIMARY KEY,
    drawer_id TEXT NOT NULL REFERENCES drawers (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    label TEXT NOT NULL,
    -- Of all its values.
    unit TEXT NOT NULL,
    UNIQUE (drawer_id, key),
    UNIQUE (drawer_id, id)
) STRICT;

-- Only for the foreign key below.
CREATE UNIQUE INDEX drawer_items_in_drawer ON drawer_items (drawer_id, id);

CREATE TABLE drawer_values (
    id TEXT PRIMARY KEY,
    -- In both foreign keys, so that the series and the item are always from the same drawer.
    drawer_id TEXT NOT NULL,
    series_id TEXT NOT NULL,
    item_id TEXT NOT NULL,
    -- `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`, without a time zone. Both compare correctly as text.
    measured_at TEXT NOT NULL,
    value REAL NOT NULL,
    -- The limits between which the value is considered normal.
    low REAL,
    high REAL,
    note TEXT,
    UNIQUE (series_id, item_id, measured_at),
    FOREIGN KEY (drawer_id, series_id) REFERENCES drawer_series (drawer_id, id) ON DELETE CASCADE,
    FOREIGN KEY (drawer_id, item_id) REFERENCES drawer_items (drawer_id, id) ON DELETE CASCADE
) STRICT;
CREATE INDEX drawer_values_series ON drawer_values (series_id, measured_at, id);
CREATE INDEX drawer_values_item ON drawer_values (item_id, measured_at, id);
