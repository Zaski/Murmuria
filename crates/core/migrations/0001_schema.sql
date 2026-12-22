-- Murmuria's database. Design rules:
-- - foreign keys with cascades, so deleting a project removes everything that hangs from it;
-- - lists that were JSON blobs (dependencies, findings, decision options) are tables;
-- - STRICT tables, so a wrong type is an error instead of silently stored;
-- - times are UTC milliseconds since the Unix epoch (INTEGER), named *_at;
-- - nothing secret is stored: accounts name a credential kept by the operating system, never the credential.
-- Until the first release this file may still change; after it, changes go in new migrations.

CREATE TABLE projects (
  id          INTEGER PRIMARY KEY,
  name        TEXT    NOT NULL UNIQUE CHECK (length(trim(name)) > 0),
  description TEXT    NOT NULL DEFAULT '',
  folder      TEXT,                                   -- local folder; local data, never published
  autorun     INTEGER NOT NULL DEFAULT 1 CHECK (autorun IN (0, 1)),
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
) STRICT;

-- Repositories per project, each with its own account (default: the account configured globally).
CREATE TABLE repositories (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  provider    TEXT    NOT NULL,                       -- github, gitlab, forgejo...
  account     TEXT    NOT NULL,                       -- login; its credential lives in the OS keychain
  remote      TEXT    NOT NULL,
  is_default  INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
  exposed     INTEGER NOT NULL DEFAULT 1 CHECK (exposed IN (0, 1)) -- exposed projects always run the lookout
) STRICT;

CREATE TABLE blocks (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  title       TEXT    NOT NULL,
  domain      TEXT    NOT NULL,
  state       TEXT    NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'closed')),
  created_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE tasks (
  id               INTEGER PRIMARY KEY,
  project_id       INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  parent_id        INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
  block_id         INTEGER REFERENCES blocks(id) ON DELETE SET NULL,
  title            TEXT    NOT NULL,
  objective        TEXT    NOT NULL DEFAULT '',
  done_when        TEXT    NOT NULL DEFAULT '',
  request          TEXT    NOT NULL DEFAULT '',        -- the user's own words, kept whole
  kind             TEXT    NOT NULL DEFAULT 'code',
  domain           TEXT    NOT NULL DEFAULT '',
  state            TEXT    NOT NULL DEFAULT 'todo'
                   CHECK (state IN ('todo', 'working', 'waiting_user', 'blocked', 'paused', 'done', 'cancelled')),
  stage            TEXT    NOT NULL DEFAULT 'queued',
  review_round     INTEGER NOT NULL DEFAULT 0 CHECK (review_round BETWEEN 0 AND 3), -- record 0003: at most 3
  waiting_for      TEXT    NOT NULL DEFAULT '',        -- what the user is asked, when waiting_user
  paused_until     INTEGER,
  pause_reason     TEXT    NOT NULL DEFAULT '',
  outcome          TEXT    NOT NULL DEFAULT '',
  created_at       INTEGER NOT NULL,
  updated_at       INTEGER NOT NULL,
  state_changed_at INTEGER NOT NULL
) STRICT;
CREATE INDEX tasks_project_state ON tasks(project_id, state);

CREATE TABLE task_dependencies (
  task_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  depends_on INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  PRIMARY KEY (task_id, depends_on),
  CHECK (task_id <> depends_on)
) STRICT;

-- Review findings, round by round.
CREATE TABLE findings (
  id         INTEGER PRIMARY KEY,
  task_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  round      INTEGER NOT NULL,
  severity   TEXT    NOT NULL CHECK (severity IN ('blocking', 'major', 'minor')),
  text       TEXT    NOT NULL,
  state      TEXT    NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'fixed', 'deferred', 'rejected')),
  created_at INTEGER NOT NULL
) STRICT;

-- One row per agent call: who, with which model, and what it cost.
CREATE TABLE runs (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  task_id     INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
  role        TEXT    NOT NULL,
  provider    TEXT    NOT NULL,
  model       TEXT    NOT NULL,
  tokens_in   INTEGER NOT NULL DEFAULT 0,
  tokens_out  INTEGER NOT NULL DEFAULT 0,
  tokens_cache INTEGER NOT NULL DEFAULT 0,
  cost_usd    REAL    NOT NULL DEFAULT 0,
  duration_ms INTEGER NOT NULL DEFAULT 0,
  ok          INTEGER NOT NULL CHECK (ok IN (0, 1)),
  note        TEXT    NOT NULL DEFAULT '',
  started_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX runs_project_time ON runs(project_id, started_at);

-- The conversation with the project lead.
CREATE TABLE messages (
  id         INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  author     TEXT    NOT NULL CHECK (author IN ('user', 'lead')),
  body       TEXT    NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

-- Rules the team follows: written by the user or learned from a task. No project = every project.
CREATE TABLE rules (
  id             INTEGER PRIMARY KEY,
  project_id     INTEGER REFERENCES projects(id) ON DELETE CASCADE,
  text           TEXT    NOT NULL,
  learned_from   INTEGER REFERENCES tasks(id) ON DELETE SET NULL, -- null = written by the user
  active         INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
  created_at     INTEGER NOT NULL
) STRICT;

-- The Decisions tab of every project (record 0003).
CREATE TABLE decisions (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  title       TEXT    NOT NULL,
  weight      TEXT    NOT NULL DEFAULT 'normal' CHECK (weight IN ('small', 'normal', 'blocking')),
  state       TEXT    NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'decided', 'reopened')),
  decided_by  TEXT    CHECK (decided_by IN ('owner', 'murmuria')),
  chosen      INTEGER,                                -- a decision_options id
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE decision_options (
  id          INTEGER PRIMARY KEY,
  decision_id INTEGER NOT NULL REFERENCES decisions(id) ON DELETE CASCADE,
  label       TEXT    NOT NULL,
  pros        TEXT    NOT NULL DEFAULT '',
  cons        TEXT    NOT NULL DEFAULT ''
) STRICT;

CREATE TABLE decision_comments (
  id          INTEGER PRIMARY KEY,
  decision_id INTEGER NOT NULL REFERENCES decisions(id) ON DELETE CASCADE,
  author      TEXT    NOT NULL,
  body        TEXT    NOT NULL,
  created_at  INTEGER NOT NULL
) STRICT;

-- Usage caps (record 0003). A rule with no end is fixed; one with an end date or an end event is temporary.
-- No project = the user's global cap. With no global rule the product default applies (100 %).
CREATE TABLE usage_caps (
  id                INTEGER PRIMARY KEY,
  project_id        INTEGER REFERENCES projects(id) ON DELETE CASCADE,
  usage_window      TEXT    NOT NULL DEFAULT 'weekly' CHECK (usage_window IN ('weekly', 'five_hour')),
  pct               REAL    NOT NULL CHECK (pct BETWEEN 0 AND 100),
  may_exceed_global INTEGER NOT NULL DEFAULT 0 CHECK (may_exceed_global IN (0, 1)), -- set by the owner only
  starts_at         INTEGER NOT NULL,
  ends_at           INTEGER,
  ends_on_event     TEXT,                             -- such as reset_used
  reason            TEXT    NOT NULL DEFAULT '',
  created_at        INTEGER NOT NULL
) STRICT;

-- Things that happened to the account and end temporary caps (a free reset used, a plan change...).
CREATE TABLE usage_events (
  name TEXT    NOT NULL,
  at   INTEGER NOT NULL,
  PRIMARY KEY (name, at)
) STRICT;

-- Settings by layer: no project = global. Values are JSON.
CREATE TABLE settings (
  project_id INTEGER REFERENCES projects(id) ON DELETE CASCADE,
  key        TEXT    NOT NULL,
  value      TEXT    NOT NULL CHECK (json_valid(value)),
  updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX settings_layer ON settings(coalesce(project_id, 0), key);

-- Every process Murmuria, its agents or its supervisor started, so panic and the guard stop only those.
CREATE TABLE processes (
  pid        INTEGER NOT NULL,
  started_at INTEGER NOT NULL,
  parent     INTEGER,
  kind       TEXT    NOT NULL,
  task_id    INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
  PRIMARY KEY (pid, started_at)
) STRICT;

-- Recent events with their sequence number, so a client that reconnects can catch up.
CREATE TABLE events (
  seq        INTEGER PRIMARY KEY AUTOINCREMENT,
  at         INTEGER NOT NULL,
  kind       TEXT    NOT NULL,
  project_id INTEGER REFERENCES projects(id) ON DELETE CASCADE,
  body       TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(body))
);
CREATE INDEX events_at ON events(at);
