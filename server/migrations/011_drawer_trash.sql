-- When it was moved to the trash; empty while it is active. The items of a drawer in the trash keep their own.
ALTER TABLE drawers ADD COLUMN trashed_at INTEGER;
ALTER TABLE drawer_items ADD COLUMN trashed_at INTEGER;
