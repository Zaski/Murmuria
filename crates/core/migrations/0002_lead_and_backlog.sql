-- The lead's conversation state and the project backlog (record 0007).

-- The Claude Code session the lead resumes for each project, so it keeps the conversation's context.
CREATE TABLE lead_sessions (
  project_id INTEGER PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
  session_id TEXT    NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;

-- What a message is: the conversation itself, or a notice from Murmuria (the lead could not answer, a pause...).
ALTER TABLE messages ADD COLUMN kind TEXT NOT NULL DEFAULT 'text' CHECK (kind IN ('text', 'notice', 'error'));

-- Ideas, improvements, known bugs and future features. The user and the lead write entries; other starlings
-- propose them, and a proposal waits for the lead or the user.
CREATE TABLE backlog (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  kind        TEXT    NOT NULL CHECK (kind IN ('idea', 'improvement', 'bug', 'feature')),
  title       TEXT    NOT NULL CHECK (length(trim(title)) > 0),
  details     TEXT    NOT NULL DEFAULT '',
  state       TEXT    NOT NULL DEFAULT 'open' CHECK (state IN ('proposed', 'open', 'planned', 'done', 'dropped')),
  trigger_note TEXT   NOT NULL DEFAULT '',             -- when to revisit it, in words ("after the first stable version")
  author      TEXT    NOT NULL,                       -- user, lead, or the starling that proposed it
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX backlog_project_state ON backlog(project_id, state);
