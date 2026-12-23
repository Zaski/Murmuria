-- The project's documentation: the owner's maxims and rules (every agent of the project reads the active ones),
-- reports for the owner (what was done while they were away, proposals) and plain notes.
CREATE TABLE docs (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  kind        TEXT    NOT NULL CHECK (kind IN ('maxim', 'rule', 'report', 'note')),
  title       TEXT    NOT NULL CHECK (length(trim(title)) > 0),
  body        TEXT    NOT NULL DEFAULT '',
  author      TEXT    NOT NULL DEFAULT 'user',
  active      INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX docs_by_project ON docs(project_id, kind, id);
