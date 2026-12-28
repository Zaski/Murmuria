-- Specialties a department head creates for one piece of work. A starling-kind one can be assigned like a house
-- specialty, a song-kind one is know-how to carry. It lives only while its piece does (temporary), unless the owner
-- keeps it (kept); a dropped one stays as a record. The piece that created it owns it: deleting the piece deletes it.
CREATE TABLE custom_specialties (
  id            INTEGER PRIMARY KEY,
  project_id    INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  department_id INTEGER NOT NULL REFERENCES departments(id) ON DELETE CASCADE,
  task_id       INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  key           TEXT    NOT NULL,
  name          TEXT    NOT NULL,
  kind          TEXT    NOT NULL CHECK (kind IN ('starling', 'song')),
  description   TEXT    NOT NULL,
  songs         TEXT    NOT NULL DEFAULT '[]',
  state         TEXT    NOT NULL DEFAULT 'temporary' CHECK (state IN ('temporary', 'kept', 'dropped')),
  reason        TEXT    NOT NULL DEFAULT '',
  decision_id   INTEGER REFERENCES decisions(id) ON DELETE SET NULL,
  created_at    INTEGER NOT NULL,
  UNIQUE (project_id, department_id, key)
) STRICT;
CREATE INDEX custom_specialties_by_task ON custom_specialties(task_id);
CREATE INDEX custom_specialties_by_decision ON custom_specialties(decision_id) WHERE decision_id IS NOT NULL;

-- Two more effects of an option: keeping a temporary specialty, or letting it go. Rebuilt as in 0040; nothing
-- references this table, so its rows move as they are. The two triggers of 0040 that read it are dropped for the
-- rebuild and created again as they were.
DROP TRIGGER extra_yes_is_the_owners;
DROP TRIGGER extra_grants_need_the_owner;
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
                                'reroute', 'add_song_project', 'add_song_global', 'drop_song', 'extra_yes',
                                'extra_confirm', 'extra_no', 'keep_specialty', 'drop_specialty'))
) STRICT;
INSERT INTO decision_options_new(id, decision_id, label, pros, cons, body, media, note, starred, summary,
                                 recommended, effect)
SELECT id, decision_id, label, pros, cons, body, media, note, starred, summary, recommended, effect
FROM decision_options;
DROP TABLE decision_options;
ALTER TABLE decision_options_new RENAME TO decision_options;
CREATE INDEX decision_options_by_decision ON decision_options(decision_id);

CREATE TRIGGER extra_yes_is_the_owners BEFORE UPDATE OF state, decided_by, chosen ON decisions
WHEN NEW.state = 'decided' AND NEW.decided_by IS NOT 'owner'
  AND EXISTS (SELECT 1 FROM decision_options o
              WHERE o.id = NEW.chosen AND o.effect IN ('extra_yes', 'extra_confirm'))
BEGIN
  SELECT RAISE(ABORT, 'owner_only');
END;

CREATE TRIGGER extra_grants_need_the_owner BEFORE UPDATE OF state ON extra_grants
WHEN NEW.state IN ('first_yes', 'armed')
  AND (NOT EXISTS (SELECT 1 FROM decisions d JOIN decision_options o ON o.id = d.chosen
                   WHERE d.id = NEW.first_decision_id AND d.project_id = NEW.project_id AND d.state = 'decided'
                     AND d.decided_by = 'owner' AND o.effect = 'extra_yes')
       OR (NEW.state = 'armed'
           AND NOT EXISTS (SELECT 1 FROM decisions d JOIN decision_options o ON o.id = d.chosen
                           WHERE d.id = NEW.second_decision_id AND d.project_id = NEW.project_id
                             AND d.state = 'decided' AND d.decided_by = 'owner' AND o.effect = 'extra_confirm')))
BEGIN
  SELECT RAISE(ABORT, 'extra usage needs the owner''s two yeses');
END;
