-- Paid extra usage of a project: what the owner allowed and up to how much. A grant is asked, gets the owner's first
-- yes, then their confirmation (armed); a no on either question revokes it, and the start of a new plan window ends
-- it for good. The rules that keep money from being spent without the owner are in the triggers below as well as in
-- the core, so no path that writes the database directly can arm a grant.
CREATE TABLE extra_grants (
  id                 INTEGER PRIMARY KEY,
  project_id         INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  state              TEXT    NOT NULL DEFAULT 'asked'
                     CHECK (state IN ('asked', 'first_yes', 'armed', 'revoked', 'ended')),
  -- The most the grant may spend, in US dollars, as the owner was asked for it.
  cap_usd            REAL    NOT NULL CHECK (cap_usd > 0),
  -- The question whether to buy extra usage at all, and the one that confirms it.
  first_decision_id  INTEGER REFERENCES decisions(id) ON DELETE SET NULL,
  second_decision_id INTEGER REFERENCES decisions(id) ON DELETE SET NULL,
  asked_at           INTEGER NOT NULL,
  first_yes_at       INTEGER,
  armed_at           INTEGER,
  -- When it was revoked or ended.
  closed_at          INTEGER
) STRICT;
CREATE INDEX extra_grants_by_project ON extra_grants(project_id);
-- One grant at a time per project: the next outage asks again only once the last grant ended.
CREATE UNIQUE INDEX extra_grants_current ON extra_grants(project_id) WHERE state <> 'ended';
CREATE INDEX extra_grants_by_first_decision ON extra_grants(first_decision_id);
CREATE INDEX extra_grants_by_second_decision ON extra_grants(second_decision_id);

-- A run on extra usage points at the grant that paid it: what a grant spent is the sum of its runs' `paid_usd`.
ALTER TABLE runs ADD COLUMN extra_grant_id INTEGER REFERENCES extra_grants(id) ON DELETE SET NULL;
CREATE INDEX runs_by_extra_grant ON runs(extra_grant_id) WHERE extra_grant_id IS NOT NULL;

-- Three more effects of an option: the answers to the two questions of extra usage. Rebuilt as in 0039; nothing
-- references this table, so its rows move as they are.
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
                                'extra_confirm', 'extra_no'))
) STRICT;
INSERT INTO decision_options_new(id, decision_id, label, pros, cons, body, media, note, starred, summary,
                                 recommended, effect)
SELECT id, decision_id, label, pros, cons, body, media, note, starred, summary, recommended, effect
FROM decision_options;
DROP TABLE decision_options;
ALTER TABLE decision_options_new RENAME TO decision_options;
CREATE INDEX decision_options_by_decision ON decision_options(decision_id);

-- Only the owner says yes to spending money: Murmuria, Project direction or any other path deciding for them may
-- only pick the no.
CREATE TRIGGER extra_yes_is_the_owners BEFORE UPDATE OF state, decided_by, chosen ON decisions
WHEN NEW.state = 'decided' AND NEW.decided_by IS NOT 'owner'
  AND EXISTS (SELECT 1 FROM decision_options o
              WHERE o.id = NEW.chosen AND o.effect IN ('extra_yes', 'extra_confirm'))
BEGIN
  SELECT RAISE(ABORT, 'owner_only');
END;

-- A grant starts asked.
CREATE TRIGGER extra_grants_start_asked BEFORE INSERT ON extra_grants
WHEN NEW.state <> 'asked'
BEGIN
  SELECT RAISE(ABORT, 'an extra usage grant starts asked');
END;

-- An ended grant stays ended, and what it may spend never changes.
CREATE TRIGGER extra_grants_keep_their_cap BEFORE UPDATE ON extra_grants
WHEN OLD.state = 'ended' OR NEW.cap_usd <> OLD.cap_usd OR NEW.project_id <> OLD.project_id
  OR NEW.first_decision_id IS NOT OLD.first_decision_id
BEGIN
  SELECT RAISE(ABORT, 'an extra usage grant keeps its project, question and cap, and an ended one stays ended');
END;

-- The first yes needs the owner's yes on the first question; arming needs it and their confirmation on the second.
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
