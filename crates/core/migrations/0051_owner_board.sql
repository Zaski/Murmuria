-- What the owner's board says of a piece in the owner's own language, what it is for and in which order it goes; and when
-- the owner saw it done, which takes it off the board.
CREATE TABLE objectives (
  id         INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  title      TEXT    NOT NULL CHECK (length(trim(title)) > 0),
  icon       TEXT    NOT NULL DEFAULT 'house' CHECK (icon IN ('house', 'compass', 'sliders', 'star', 'shield', 'bolt')),
  state      TEXT    NOT NULL DEFAULT 'active' CHECK (state IN ('active', 'met', 'dropped')),
  created_at INTEGER NOT NULL,
  UNIQUE (project_id, title)
) STRICT;

ALTER TABLE tasks ADD COLUMN owner_title TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN owner_summary TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN objective_id INTEGER REFERENCES objectives(id) ON DELETE SET NULL;
ALTER TABLE tasks ADD COLUMN value TEXT NOT NULL DEFAULT '' CHECK (value IN ('', 'high', 'medium', 'low'));
-- The lower, the sooner; without one a piece goes after those that have it, oldest first.
ALTER TABLE tasks ADD COLUMN rank INTEGER;
ALTER TABLE tasks ADD COLUMN seen_at INTEGER;

ALTER TABLE direction_tasks ADD COLUMN gives TEXT NOT NULL DEFAULT '';
ALTER TABLE direction_tasks ADD COLUMN value TEXT NOT NULL DEFAULT '';
