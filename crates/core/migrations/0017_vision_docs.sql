-- A project's vision: how it should be and work, kept for the owner to review and for planning. Agents are not
-- handed it with every task, as they are the active maxims and rules.
CREATE TABLE docs_new (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  kind        TEXT    NOT NULL CHECK (kind IN ('maxim', 'rule', 'report', 'note', 'vision')),
  title       TEXT    NOT NULL CHECK (length(trim(title)) > 0),
  body        TEXT    NOT NULL DEFAULT '',
  author      TEXT    NOT NULL DEFAULT 'user',
  active      INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
) STRICT;
INSERT INTO docs_new SELECT id, project_id, kind, title, body, author, active, created_at, updated_at FROM docs;
DROP TABLE docs;
ALTER TABLE docs_new RENAME TO docs;
CREATE INDEX docs_by_project ON docs(project_id, kind, id);
