-- Work orders run in five formations, with brakes on rounds, proof, settled findings, model escalation, the head's
-- ruling at the cap and the bar agreed at the start.

-- The bar: the order's done_when as it was when the order was written. Reviews judge against it.
ALTER TABLE work_orders ADD COLUMN bar TEXT NOT NULL DEFAULT '';
UPDATE work_orders SET bar = coalesce((SELECT t.done_when FROM tasks t WHERE t.id = work_orders.task_id), '');
-- What each formation needs, as JSON arrays. parts: [{"title","what","files":[…]}]; models: one ref per starling,
-- models[0] = model; positions: exactly two texts (debate); legs: up to one text per leg (relay).
ALTER TABLE work_orders ADD COLUMN parts     TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(parts) AND json_type(parts) = 'array');
ALTER TABLE work_orders ADD COLUMN models    TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(models) AND json_type(models) = 'array');
ALTER TABLE work_orders ADD COLUMN positions TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(positions) AND json_type(positions) = 'array');
ALTER TABLE work_orders ADD COLUMN legs      TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(legs) AND json_type(legs) = 'array');
-- Where the order stands in its formation, so a restart resumes it.
ALTER TABLE work_orders ADD COLUMN phase TEXT NOT NULL DEFAULT ''
  CHECK (phase IN ('', 'members', 'examining', 'arbitrating', 'merging', 'reviewing', 'ruling'));
-- The piece worktree's HEAD when the order started; members branch off it (detached, no branch).
ALTER TABLE work_orders ADD COLUMN start_sha TEXT NOT NULL DEFAULT '';
-- Debate: the head's ruling and the dissent; the member that builds it (debate) or was kept (chorus).
ALTER TABLE work_orders ADD COLUMN ruling  TEXT NOT NULL DEFAULT '';
ALTER TABLE work_orders ADD COLUMN dissent TEXT NOT NULL DEFAULT '';
ALTER TABLE work_orders ADD COLUMN kept_slot INTEGER CHECK (kept_slot IS NULL OR kept_slot BETWEEN 1 AND 4);
-- The head's (or the owner's) verdict at the round cap, and why.
ALTER TABLE work_orders ADD COLUMN verdict TEXT NOT NULL DEFAULT '' CHECK (verdict IN ('', 'accept', 'drop'));
ALTER TABLE work_orders ADD COLUMN verdict_note TEXT NOT NULL DEFAULT '';
-- A change waiting for the owner's verdict is taken out of the shared worktree: the binary patch and the linked
-- repositories' patches ({"<rel>": "<patch>"}).
ALTER TABLE work_orders ADD COLUMN parked_patch  TEXT NOT NULL DEFAULT '';
ALTER TABLE work_orders ADD COLUMN parked_shared TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(parked_shared));
-- A dropped order's change, cut to 80 000 bytes, so nothing is lost without a trace.
ALTER TABLE work_orders ADD COLUMN dropped_patch TEXT NOT NULL DEFAULT '';

-- One row per starling of an order. Solo has one (slot 1, kind solo), which holds its model as escalation moves it.
CREATE TABLE order_members (
  task_id        INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  slot           INTEGER NOT NULL CHECK (slot BETWEEN 1 AND 4),
  kind           TEXT    NOT NULL CHECK (kind IN ('solo', 'part', 'candidate', 'position', 'leg')),
  model          TEXT    NOT NULL CHECK (length(trim(model)) > 0),   -- the model it runs on now
  first_model    TEXT    NOT NULL CHECK (length(trim(first_model)) > 0),
  title          TEXT    NOT NULL DEFAULT '',                       -- part title
  brief          TEXT    NOT NULL DEFAULT '',                       -- part what / position / leg text
  files          TEXT    NOT NULL DEFAULT '',                       -- one path per line (parts)
  state          TEXT    NOT NULL DEFAULT 'waiting'
                 CHECK (state IN ('waiting', 'working', 'done', 'failed', 'merged', 'kept', 'discarded')),
  rounds         INTEGER NOT NULL DEFAULT 0 CHECK (rounds BETWEEN 0 AND 3),   -- retries this member spent
  turns          INTEGER NOT NULL DEFAULT 0 CHECK (turns BETWEEN 0 AND 2),    -- debate turns taken
  summary        TEXT    NOT NULL DEFAULT '',
  checks         TEXT    NOT NULL DEFAULT '',
  commit_message TEXT    NOT NULL DEFAULT '',
  delivery       TEXT    NOT NULL DEFAULT '',   -- report part/candidate/leg, debate proposal
  rebuttal       TEXT    NOT NULL DEFAULT '',
  handoff        TEXT    NOT NULL DEFAULT '',
  shared         TEXT    NOT NULL DEFAULT '{}' CHECK (json_valid(shared)),   -- {"<rel>": "<patch>"}
  faults         INTEGER NOT NULL DEFAULT 0,    -- proven serious faults (chorus)
  patch          TEXT    NOT NULL DEFAULT '',   -- a discarded or cancelled member's change, clipped
  note           TEXT    NOT NULL DEFAULT '',
  created_at     INTEGER NOT NULL,
  updated_at     INTEGER NOT NULL,
  PRIMARY KEY (task_id, slot)
) STRICT;

-- Chorus: which member examined which candidate (each pair at most once), and the faults it found.
CREATE TABLE member_exams (
  task_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  candidate  INTEGER NOT NULL CHECK (candidate BETWEEN 1 AND 4),
  examiner   INTEGER NOT NULL CHECK (examiner BETWEEN 1 AND 4),
  created_at INTEGER NOT NULL,
  PRIMARY KEY (task_id, candidate, examiner),
  CHECK (candidate <> examiner)
) STRICT;
CREATE TABLE member_faults (
  id         INTEGER PRIMARY KEY,
  task_id    INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  candidate  INTEGER NOT NULL,
  examiner   INTEGER NOT NULL,
  severity   TEXT    NOT NULL CHECK (severity IN ('blocking', 'major', 'minor')),
  text       TEXT    NOT NULL,
  proof      TEXT    NOT NULL DEFAULT '',    -- JSON {"kind","where","evidence"} or ''
  proven     INTEGER NOT NULL DEFAULT 0 CHECK (proven IN (0, 1)),
  created_at INTEGER NOT NULL,
  CHECK (candidate <> examiner)
) STRICT;
CREATE INDEX member_faults_by_candidate ON member_faults(task_id, candidate);

-- Findings carry their proof, what they rest on, where they came from and the severity first asked.
ALTER TABLE findings ADD COLUMN proof    TEXT NOT NULL DEFAULT '';
ALTER TABLE findings ADD COLUMN unproven INTEGER NOT NULL DEFAULT 0 CHECK (unproven IN (0, 1));
ALTER TABLE findings ADD COLUMN basis    TEXT NOT NULL DEFAULT '' CHECK (basis IN ('', 'bar', 'rule', 'defect', 'new'));
ALTER TABLE findings ADD COLUMN source   TEXT NOT NULL DEFAULT ''
  CHECK (source IN ('', 'reviewer', 'final_reviewer', 'lookout', 'examiner'));
ALTER TABLE findings ADD COLUMN asked    TEXT NOT NULL DEFAULT '';

-- A run of one starling of a formation, and the model it was escalated from.
ALTER TABLE runs ADD COLUMN member INTEGER CHECK (member IS NULL OR member BETWEEN 1 AND 4);
ALTER TABLE runs ADD COLUMN escalated_from TEXT NOT NULL DEFAULT '';
CREATE INDEX runs_by_task_member ON runs(task_id, member);

-- The decision that records the head's (or asks the owner's) verdict on an order at its round cap.
ALTER TABLE decisions ADD COLUMN ruling_task INTEGER REFERENCES tasks(id) ON DELETE SET NULL;

-- Two more effects of an option: accept an order as it is, or drop it. Rebuilt as in 0025.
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
              CHECK (effect IN ('', 'planned', 'dropped', 'go', 'keep_work', 'drop_work', 'accept_order', 'drop_order'))
) STRICT;
INSERT INTO decision_options_new(id, decision_id, label, pros, cons, body, media, note, starred, summary,
                                 recommended, effect)
SELECT id, decision_id, label, pros, cons, body, media, note, starred, summary, recommended, effect
FROM decision_options;
DROP TABLE decision_options;
ALTER TABLE decision_options_new RENAME TO decision_options;
CREATE INDEX decision_options_by_decision ON decision_options(decision_id);
