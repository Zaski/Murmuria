-- Department heads split each piece of a request into work orders, one starling each. A work order is a task row
-- (its parent is the piece) plus the order's own fields here. The briefer, the architect and the product head are
-- gone as fixed stages, so their settings, the brief column and their role names go with them.

-- One row per work order; the task row holds its title, what to do (objective), done_when, size and state.
CREATE TABLE work_orders (
  task_id     INTEGER PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
  piece_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  -- Each time the head writes orders for the piece is a batch; a retried piece gets a new one.
  batch       INTEGER NOT NULL CHECK (batch >= 1),
  position    INTEGER NOT NULL CHECK (position >= 1),
  specialty   TEXT    NOT NULL CHECK (length(trim(specialty)) > 0),
  starlings   INTEGER NOT NULL CHECK (starlings BETWEEN 1 AND 4),
  formation   TEXT    NOT NULL CHECK (formation IN ('solo', 'parallel', 'chorus', 'debate', 'relay')),
  rounds      INTEGER NOT NULL CHECK (rounds BETWEEN 1 AND 3),
  model       TEXT    NOT NULL CHECK (length(trim(model)) > 0),
  effort      TEXT    NOT NULL CHECK (effort IN ('auto', 'low', 'medium', 'high', 'xhigh', 'max')),
  location    TEXT    NOT NULL CHECK (location IN ('local', 'remote')),
  unrestricted INTEGER NOT NULL DEFAULT 0 CHECK (unrestricted IN (0, 1)),
  -- Space-separated song refs, `<department>.<specialty>`.
  songs       TEXT    NOT NULL DEFAULT '',
  -- One project path per line.
  files       TEXT    NOT NULL DEFAULT '',
  -- Only when it changes how the work is done.
  why         TEXT    NOT NULL DEFAULT '',
  -- A change order edits the project; a report order answers with a text the later orders read.
  delivers    TEXT    NOT NULL DEFAULT 'change' CHECK (delivers IN ('change', 'report')),
  delivery    TEXT    NOT NULL DEFAULT '',
  -- What the code corrected in the head's order, one line each.
  note        TEXT    NOT NULL DEFAULT '',
  created_at  INTEGER NOT NULL,
  CHECK (formation <> 'solo' OR starlings = 1),
  CHECK (formation <> 'debate' OR starlings = 2),
  CHECK (formation IN ('solo', 'debate') OR starlings >= 2),
  UNIQUE (piece_id, batch, position)
) STRICT;
CREATE INDEX work_orders_by_piece ON work_orders(piece_id, batch);

-- What the head said about each batch: its summary and the choices it settled, one per line.
CREATE TABLE head_plans (
  piece_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  batch       INTEGER NOT NULL CHECK (batch >= 1),
  department  TEXT    NOT NULL,
  summary     TEXT    NOT NULL DEFAULT '',
  settled     TEXT    NOT NULL DEFAULT '',
  created_at  INTEGER NOT NULL,
  PRIMARY KEY (piece_id, batch)
) STRICT;

-- Lessons are kept per department: only a department's own reach its head and its starlings. Old lessons take the
-- department of the task they came from, or engineering (the old pipeline was all code work).
CREATE TABLE team_memory_new (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  department  TEXT    NOT NULL CHECK (length(trim(department)) > 0 AND department NOT GLOB '*[^a-z0-9_]*'),
  text        TEXT    NOT NULL CHECK (length(trim(text)) > 0),
  source_task INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
  created_at  INTEGER NOT NULL,
  active      INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1))
) STRICT;
INSERT INTO team_memory_new(id, project_id, department, text, source_task, created_at, active)
  SELECT m.id, m.project_id,
         coalesce(nullif((SELECT t.department FROM tasks t WHERE t.id = m.source_task), ''), 'engineering'),
         m.text, m.source_task, m.created_at, m.active
  FROM team_memory m;
DROP TABLE team_memory;
ALTER TABLE team_memory_new RENAME TO team_memory;
CREATE INDEX team_memory_by_department ON team_memory(project_id, department, active, id);

ALTER TABLE tasks DROP COLUMN brief;

-- The worker of one work order is a starling; heads have one setting for council and for work orders.
UPDATE settings SET key = 'starling.model' WHERE key = 'builder.model';
UPDATE settings SET key = 'starling.effort' WHERE key = 'builder.effort';
UPDATE settings SET key = 'tools.heads_may_choose' WHERE key = 'tools.architect_may_choose';
DELETE FROM settings WHERE key LIKE 'architect.%' OR key LIKE 'briefer.%' OR key LIKE 'product_head.%';

-- The old role names in the history.
UPDATE runs SET role = 'starling' WHERE role = 'builder';
UPDATE runs SET role = 'head' WHERE role IN ('architect', 'briefer', 'product_head');
UPDATE decisions SET asked_by = 'starling' WHERE asked_by = 'builder';
UPDATE decisions SET asked_by = 'head' WHERE asked_by IN ('architect', 'briefer', 'product_head');
UPDATE docs SET author = 'starling' WHERE author = 'builder';
UPDATE docs SET author = 'head' WHERE author IN ('architect', 'briefer', 'product_head');
UPDATE backlog SET author = 'starling' WHERE author = 'builder';
UPDATE messages SET body = replace(body, '|builder|', '|starling|')
  WHERE body LIKE 'question|%' OR body LIKE 'report|%';
UPDATE messages SET body = replace(replace(replace(body, '|architect|', '|head|'), '|briefer|', '|head|'),
                                   '|product_head|', '|head|')
  WHERE body LIKE 'question|%' OR body LIKE 'report|%';
