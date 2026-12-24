-- Integration: a task that passed review is rebased on the project's base branch, checked and moved onto it as one
-- commit. The task keeps where it stands in that flow, so a restart, a retry and the scheduler all see it.
-- `tasks.state` is left alone: widening its CHECK would rebuild the table and cascade into runs, events and
-- findings.
ALTER TABLE tasks ADD COLUMN integration TEXT NOT NULL DEFAULT ''
  CHECK (integration IN ('', 'pending', 'integrated', 'failed', 'kept'));
-- The commit the task's worktree started from.
ALTER TABLE tasks ADD COLUMN base_sha TEXT NOT NULL DEFAULT '';
-- The task's commit on the base branch once integrated.
ALTER TABLE tasks ADD COLUMN main_sha TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN integrated_at INTEGER;
-- The paths the branch changes, as a JSON list; the scheduler holds back tasks that overlap an unintegrated one.
ALTER TABLE tasks ADD COLUMN touches TEXT NOT NULL DEFAULT '[]';

-- The decision that asks what to do with a cancelled task's kept work.
ALTER TABLE decisions ADD COLUMN kept_task INTEGER REFERENCES tasks(id) ON DELETE SET NULL;

-- Two more effects of a decision's option: keep the work of a cancelled task, or drop its branch. Nothing
-- references this table, so its rows move as they are (as in 0022).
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
              CHECK (effect IN ('', 'planned', 'dropped', 'go', 'keep_work', 'drop_work'))
) STRICT;
INSERT INTO decision_options_new(id, decision_id, label, pros, cons, body, media, note, starred, summary,
                                 recommended, effect)
SELECT id, decision_id, label, pros, cons, body, media, note, starred, summary, recommended, effect
FROM decision_options;
DROP TABLE decision_options;
ALTER TABLE decision_options_new RENAME TO decision_options;
CREATE INDEX decision_options_by_decision ON decision_options(decision_id);
