-- Project direction: every request gets a plan from the direction head. A plan is versioned per request (a new
-- version supersedes the last one) and holds the request's classification, the departments convened and left out,
-- how their heads coordinate, what each head is told, the council's objections and rulings, the specialists asked,
-- the usage estimate and the interim tasks it files. Jobs are durable, so a request handed over is never lost on a
-- restart.

CREATE TABLE direction_jobs (
  id          INTEGER PRIMARY KEY,
  request_id  INTEGER NOT NULL REFERENCES requests(id) ON DELETE CASCADE,
  kind        TEXT    NOT NULL CHECK (kind IN ('plan', 'replan')),
  note        TEXT    NOT NULL DEFAULT '',
  decision_id INTEGER REFERENCES decisions(id) ON DELETE SET NULL,
  attempts    INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
  created_at  INTEGER NOT NULL,
  done_at     INTEGER
) STRICT;
CREATE INDEX direction_jobs_pending ON direction_jobs(done_at, id);
CREATE INDEX direction_jobs_request ON direction_jobs(request_id);

CREATE TABLE direction_plans (
  id              INTEGER PRIMARY KEY,
  request_id      INTEGER NOT NULL REFERENCES requests(id) ON DELETE CASCADE,
  version         INTEGER NOT NULL CHECK (version >= 1),
  state           TEXT    NOT NULL
                  CHECK (state IN ('kickoff', 'filed', 'done', 'dropped', 'superseded', 'fallback')),
  size            TEXT    NOT NULL CHECK (size IN ('question', 'script', 'improvement', 'project')),
  types           TEXT    NOT NULL DEFAULT '',
  criticality     TEXT    NOT NULL CHECK (criticality IN ('low', 'normal', 'high')),
  template        TEXT    NOT NULL DEFAULT '',
  coordination    TEXT    NOT NULL CHECK (coordination IN ('relay', 'council')),
  council_rounds  INTEGER NOT NULL DEFAULT 0 CHECK (council_rounds BETWEEN 0 AND 2),
  consulted       INTEGER NOT NULL DEFAULT 0 CHECK (consulted IN (0, 1)),
  needs_owner     INTEGER NOT NULL DEFAULT 0 CHECK (needs_owner IN (0, 1)),
  summary         TEXT    NOT NULL DEFAULT '',
  owner_summary   TEXT    NOT NULL DEFAULT '',
  estimate_usd    REAL    NOT NULL DEFAULT 0 CHECK (estimate_usd >= 0),
  spent_usd       REAL    NOT NULL DEFAULT 0,
  estimate_basis  TEXT    NOT NULL DEFAULT 'defaults' CHECK (estimate_basis IN ('project', 'house', 'defaults')),
  week_budget_usd REAL    NOT NULL DEFAULT 0,
  week_pct        REAL,
  week_used_pct   REAL,
  week_left_pct   REAL,
  fits            INTEGER NOT NULL DEFAULT 1 CHECK (fits IN (0, 1)),
  kickoff         INTEGER NOT NULL DEFAULT 0 CHECK (kickoff IN (0, 1)),
  over_warned     INTEGER NOT NULL DEFAULT 0 CHECK (over_warned IN (0, 1)),
  -- The kickoff decision, while the plan waits for the owner's go-ahead.
  decision_id     INTEGER REFERENCES decisions(id) ON DELETE SET NULL,
  uncovered       TEXT    NOT NULL DEFAULT '',
  unsettled       TEXT    NOT NULL DEFAULT '',
  owner_note      TEXT    NOT NULL DEFAULT '',
  created_at      INTEGER NOT NULL,
  updated_at      INTEGER NOT NULL,
  UNIQUE (request_id, version)
) STRICT;

CREATE TABLE direction_team (
  plan_id       INTEGER NOT NULL REFERENCES direction_plans(id) ON DELETE CASCADE,
  department    TEXT    NOT NULL,
  position      INTEGER NOT NULL,
  state         TEXT    NOT NULL CHECK (state IN ('convened', 'dismissed', 'left_out', 'unavailable')),
  from_template INTEGER NOT NULL DEFAULT 0 CHECK (from_template IN (0, 1)),
  why           TEXT    NOT NULL DEFAULT '',
  owner_why     TEXT    NOT NULL DEFAULT '',
  points        TEXT    NOT NULL DEFAULT '',
  assignment    TEXT    NOT NULL DEFAULT '',
  context       TEXT    NOT NULL DEFAULT '',
  dismissed_at  INTEGER,
  PRIMARY KEY (plan_id, department)
) STRICT;

CREATE TABLE direction_tasks (
  plan_id    INTEGER NOT NULL REFERENCES direction_plans(id) ON DELETE CASCADE,
  position   INTEGER NOT NULL,
  department TEXT    NOT NULL,
  title      TEXT    NOT NULL,
  objective  TEXT    NOT NULL,
  done_when  TEXT    NOT NULL DEFAULT '',
  size       TEXT    NOT NULL CHECK (size IN ('small', 'normal', 'large')),
  after      TEXT    NOT NULL DEFAULT '',
  task_id    INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
  PRIMARY KEY (plan_id, position)
) STRICT;
CREATE INDEX direction_tasks_task ON direction_tasks(task_id);

-- At most two council rounds; a head that objects must give evidence.
CREATE TABLE direction_council (
  id         INTEGER PRIMARY KEY,
  plan_id    INTEGER NOT NULL REFERENCES direction_plans(id) ON DELETE CASCADE,
  round      INTEGER NOT NULL CHECK (round BETWEEN 1 AND 2),
  department TEXT    NOT NULL,
  agreed     INTEGER NOT NULL CHECK (agreed IN (0, 1)),
  objection  TEXT    NOT NULL DEFAULT '',
  evidence   TEXT    NOT NULL DEFAULT '',
  change     TEXT    NOT NULL DEFAULT '',
  ruling     TEXT    NOT NULL DEFAULT '' CHECK (ruling IN ('', 'accepted', 'partly', 'rejected')),
  reason     TEXT    NOT NULL DEFAULT '',
  CHECK (agreed = 1 OR length(trim(evidence)) > 0)
) STRICT;

CREATE TABLE direction_consults (
  id         INTEGER PRIMARY KEY,
  plan_id    INTEGER NOT NULL REFERENCES direction_plans(id) ON DELETE CASCADE,
  department TEXT    NOT NULL,
  specialty  TEXT    NOT NULL DEFAULT '',
  question   TEXT    NOT NULL,
  answer     TEXT    NOT NULL DEFAULT '',
  evidence   TEXT    NOT NULL DEFAULT ''
) STRICT;

ALTER TABLE tasks ADD COLUMN request_id INTEGER REFERENCES requests(id) ON DELETE SET NULL;
ALTER TABLE runs ADD COLUMN request_id INTEGER REFERENCES requests(id) ON DELETE SET NULL;
ALTER TABLE decisions ADD COLUMN request_id INTEGER REFERENCES requests(id) ON DELETE SET NULL;
-- kickoff: the go-ahead on a plan; behalf: a choice the direction head made, or proposes, for the owner.
ALTER TABLE decisions ADD COLUMN purpose TEXT NOT NULL DEFAULT '' CHECK (purpose IN ('', 'kickoff', 'behalf'));
-- How a choice made for the owner was reached: alone, after the heads' council, or after asking a specialist.
ALTER TABLE decisions ADD COLUMN basis TEXT NOT NULL DEFAULT '';
CREATE INDEX tasks_by_request ON tasks(request_id);
CREATE INDEX runs_by_request ON runs(request_id);
CREATE INDEX decisions_by_request ON decisions(request_id);

-- A kickoff option goes ahead with the plan: the options table is rebuilt to allow that effect. Nothing references
-- it, so its rows move as they are.
CREATE TABLE decision_options_new (
  id          INTEGER PRIMARY KEY,
  decision_id INTEGER NOT NULL REFERENCES decisions(id) ON DELETE CASCADE,
  label       TEXT    NOT NULL,
  pros        TEXT    NOT NULL DEFAULT '',
  cons        TEXT    NOT NULL DEFAULT '',
  body        TEXT    NOT NULL DEFAULT '',
  media       TEXT    NOT NULL DEFAULT '',
  note        TEXT    NOT NULL DEFAULT '',
  starred     INTEGER NOT NULL DEFAULT 0 CHECK (starred IN (0, 1)),
  summary     TEXT    NOT NULL DEFAULT '',
  recommended INTEGER NOT NULL DEFAULT 0 CHECK (recommended IN (0, 1)),
  effect      TEXT    NOT NULL DEFAULT '' CHECK (effect IN ('', 'planned', 'dropped', 'go'))
) STRICT;
INSERT INTO decision_options_new(id, decision_id, label, pros, cons, body, media, note, starred, summary,
                                 recommended, effect)
SELECT id, decision_id, label, pros, cons, body, media, note, starred, summary, recommended, effect
FROM decision_options;
DROP TABLE decision_options;
ALTER TABLE decision_options_new RENAME TO decision_options;
CREATE INDEX decision_options_by_decision ON decision_options(decision_id);
