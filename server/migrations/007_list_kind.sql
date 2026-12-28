-- What the list is for. A checklist is done when all its items are checked.
ALTER TABLE task_lists ADD COLUMN kind TEXT NOT NULL DEFAULT 'todo' CHECK (kind IN ('todo', 'checklist'));
