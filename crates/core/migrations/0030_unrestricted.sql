-- Vetoes of work and of models, and what happens to a part a restricted model refused: the seat and the run keep
-- the model they were moved off, the request keeps the fallback that planned it, and every veto check is on record.

-- The model a seat was moved off after a refusal, and why.
ALTER TABLE order_members ADD COLUMN rerouted_from TEXT NOT NULL DEFAULT '';
ALTER TABLE order_members ADD COLUMN reroute_reason TEXT NOT NULL DEFAULT '';
-- The model a run's seat was moved off.
ALTER TABLE runs ADD COLUMN rerouted_from TEXT NOT NULL DEFAULT '';

-- Who planned a request when its planner could not: Trina or the route. Empty when nobody stood in.
ALTER TABLE requests ADD COLUMN fallback TEXT NOT NULL DEFAULT '' CHECK (fallback IN ('', 'trina', 'rumbo'));
ALTER TABLE requests ADD COLUMN fallback_model TEXT NOT NULL DEFAULT '';
ALTER TABLE requests ADD COLUMN fallback_reason TEXT NOT NULL DEFAULT '';

-- One row per judgment of whether a request or an order breaks a veto of work. `digest` identifies the text that
-- was judged, so the same text is not judged twice; `broken` lists the veto values it broke.
CREATE TABLE veto_checks (
  id         INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  request_id INTEGER REFERENCES requests(id) ON DELETE CASCADE,
  task_id    INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
  subject    TEXT    NOT NULL CHECK (subject IN ('request', 'order')),
  digest     TEXT    NOT NULL,
  verdict    TEXT    NOT NULL CHECK (verdict IN ('clear', 'vetoed', 'unjudged')),
  broken     TEXT    NOT NULL DEFAULT '[]' CHECK (json_valid(broken)),
  reason     TEXT    NOT NULL DEFAULT '',
  model      TEXT    NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX veto_checks_by_task    ON veto_checks(task_id);
CREATE INDEX veto_checks_by_request ON veto_checks(request_id);
CREATE INDEX veto_checks_by_digest  ON veto_checks(project_id, digest);

-- One more effect of an option: move a refused part to another model. Rebuilt as in 0026; nothing references this
-- table, so its rows move as they are.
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
  effect      TEXT    NOT NULL DEFAULT ''
              CHECK (effect IN ('', 'planned', 'dropped', 'go', 'keep_work', 'drop_work', 'accept_order', 'drop_order',
                                'reroute'))
) STRICT;
INSERT INTO decision_options_new(id, decision_id, label, pros, cons, body, media, note, starred, summary,
                                 recommended, effect)
SELECT id, decision_id, label, pros, cons, body, media, note, starred, summary, recommended, effect
FROM decision_options;
DROP TABLE decision_options;
ALTER TABLE decision_options_new RENAME TO decision_options;
CREATE INDEX decision_options_by_decision ON decision_options(decision_id);
