-- A project's phase (setting `project.phase`) may be overridden by one feature, and every shortcut a prototype takes is
-- kept until the project becomes a product. The number leaves room for the branches already in flight.
ALTER TABLE tasks ADD COLUMN phase TEXT NOT NULL DEFAULT '' CHECK (phase IN ('', 'prototype', 'product'));

CREATE TABLE shortcuts (
  id         INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  task_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  text       TEXT    NOT NULL CHECK (length(trim(text)) > 0),
  state      TEXT    NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'planned')),
  created_at INTEGER NOT NULL,
  UNIQUE (task_id, text)
) STRICT;
CREATE INDEX shortcuts_project_state ON shortcuts(project_id, state);
