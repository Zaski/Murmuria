-- How the team improves the way it works: each cycle looks at what the last features took and tries a few changes, each
-- with the measure it must better. A change that does not is undone.
CREATE TABLE improvement_cycles (
  id         INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  cause      TEXT    NOT NULL CHECK (cause IN ('features', 'overspent', 'repeated_fault', 'stalled', 'asked')),
  measures   TEXT    NOT NULL CHECK (json_valid(measures)),
  found      TEXT    NOT NULL DEFAULT '',             -- in the owner's language
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX improvement_cycles_by_project ON improvement_cycles(project_id, id);

CREATE TABLE improvements (
  id         INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  cycle_id   INTEGER NOT NULL REFERENCES improvement_cycles(id) ON DELETE CASCADE,
  title      TEXT    NOT NULL CHECK (length(trim(title)) > 0),
  why        TEXT    NOT NULL DEFAULT '',
  kind       TEXT    NOT NULL CHECK (kind IN ('rule', 'setting')),
  department TEXT    NOT NULL DEFAULT '',             -- whose rule it is; empty for every department's
  setting    TEXT    NOT NULL DEFAULT '',
  value      TEXT    NOT NULL CHECK (length(trim(value)) > 0),
  previous   TEXT,                                    -- the project's own value it replaced, when it had one
  measure    TEXT    NOT NULL CHECK (measure IN ('cost', 'orders', 'passes', 'returned', 'hours', 'faults')),
  baseline   REAL    NOT NULL,
  result     REAL,
  state      TEXT    NOT NULL DEFAULT 'trying' CHECK (state IN ('trying', 'kept', 'undone')),
  created_at INTEGER NOT NULL,
  judged_at  INTEGER,
  CHECK ((kind = 'setting') = (setting <> ''))
) STRICT;
CREATE INDEX improvements_by_project ON improvements(project_id, state, id);

-- Why the queue goes in the order it does, as Product last put it.
CREATE TABLE queue_orders (
  id         INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  why        TEXT    NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX queue_orders_by_project ON queue_orders(project_id, id);

-- Who an idea is for: product ideas are the owner's; what the agents leave to tidy up is their head's.
ALTER TABLE backlog ADD COLUMN audience TEXT NOT NULL DEFAULT 'owner' CHECK (audience IN ('owner', 'team'));
ALTER TABLE backlog ADD COLUMN department TEXT NOT NULL DEFAULT 'engineering';
UPDATE backlog SET audience = 'team' WHERE author NOT IN ('user', 'lead') AND kind <> 'feature';
