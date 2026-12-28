-- What the parts of Murmuria tell each other. A message has a kind, the version of that kind's fields, and the fields:
-- closed values, checked before it is written. What it says in words (`content`) is for people and agents to read.
CREATE TABLE protocol_messages (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  request_id  INTEGER REFERENCES requests(id) ON DELETE SET NULL,
  task_id     INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
  decision_id INTEGER REFERENCES decisions(id) ON DELETE CASCADE,
  kind        TEXT    NOT NULL CHECK (kind IN ('request', 'assignment', 'delivery', 'review', 'question', 'answer',
                                               'pause', 'notice', 'lesson')),
  version     INTEGER NOT NULL,
  sender      TEXT    NOT NULL,
  recipient   TEXT    NOT NULL,
  fields      TEXT    NOT NULL CHECK (json_valid(fields)),
  content     TEXT    NOT NULL DEFAULT '',
  reply_to    INTEGER REFERENCES protocol_messages(id) ON DELETE SET NULL,
  created_at  INTEGER NOT NULL,
  -- Heads assign, organise, communicate and review; the work is a starling's.
  CHECK (kind <> 'assignment' OR recipient LIKE 'starling:%')
) STRICT;
CREATE INDEX protocol_messages_by_task ON protocol_messages(task_id, id);
CREATE INDEX protocol_messages_by_decision ON protocol_messages(decision_id, id);

-- How big a request is, as Trina read it.
ALTER TABLE requests ADD COLUMN size TEXT NOT NULL DEFAULT 'request'
  CHECK (size IN ('question', 'request', 'feature', 'objective'));

-- What a lesson is about, what it teaches, and whether it stops being true.
ALTER TABLE team_memory ADD COLUMN area TEXT NOT NULL DEFAULT 'process'
  CHECK (area IN ('code', 'tests', 'interface', 'data', 'docs', 'tools', 'process'));
ALTER TABLE team_memory ADD COLUMN kind TEXT NOT NULL DEFAULT 'habit'
  CHECK (kind IN ('how_to_test', 'trap', 'habit'));
ALTER TABLE team_memory ADD COLUMN expires INTEGER NOT NULL DEFAULT 0 CHECK (expires IN (0, 1));
