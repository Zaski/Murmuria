-- Builders and reviewers: a task's size picks its lane (small ones skip the reviewer) and the branch keeps its work.
ALTER TABLE tasks ADD COLUMN size TEXT NOT NULL DEFAULT 'normal' CHECK (size IN ('small', 'normal', 'large'));
ALTER TABLE tasks ADD COLUMN branch TEXT NOT NULL DEFAULT '';

-- Decisions in groups, each one its own page, iterated in rounds: the latest round comes first and earlier ones stay
-- as its history. The owner stars options, leaves a note on each and a general comment, then chooses or asks for
-- another round.
CREATE TABLE decision_groups (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  title       TEXT    NOT NULL CHECK (length(trim(title)) > 0),
  description TEXT    NOT NULL DEFAULT '',
  created_at  INTEGER NOT NULL,
  UNIQUE (project_id, title)
) STRICT;

ALTER TABLE decisions ADD COLUMN group_id INTEGER REFERENCES decision_groups(id) ON DELETE SET NULL;
ALTER TABLE decisions ADD COLUMN context TEXT NOT NULL DEFAULT '';
ALTER TABLE decisions ADD COLUMN round INTEGER NOT NULL DEFAULT 1 CHECK (round >= 1);
ALTER TABLE decisions ADD COLUMN previous_id INTEGER REFERENCES decisions(id) ON DELETE SET NULL;
ALTER TABLE decisions ADD COLUMN comment TEXT NOT NULL DEFAULT '';
ALTER TABLE decisions ADD COLUMN feedback_sent_at INTEGER;
CREATE INDEX decisions_previous ON decisions(previous_id);

ALTER TABLE decision_options ADD COLUMN body TEXT NOT NULL DEFAULT '';
-- A picture for the option: a path inside the project's folder, served by the core.
ALTER TABLE decision_options ADD COLUMN media TEXT NOT NULL DEFAULT '';
ALTER TABLE decision_options ADD COLUMN note TEXT NOT NULL DEFAULT '';
ALTER TABLE decision_options ADD COLUMN starred INTEGER NOT NULL DEFAULT 0 CHECK (starred IN (0, 1));
