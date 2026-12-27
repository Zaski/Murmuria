-- Three more effects of an option: where a song the coach proposed goes, or that it stays out. Rebuilt as in 0030;
-- nothing references this table, so its rows move as they are.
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
                                'reroute', 'add_song_project', 'add_song_global', 'drop_song'))
) STRICT;
INSERT INTO decision_options_new(id, decision_id, label, pros, cons, body, media, note, starred, summary,
                                 recommended, effect)
SELECT id, decision_id, label, pros, cons, body, media, note, starred, summary, recommended, effect
FROM decision_options;
DROP TABLE decision_options;
ALTER TABLE decision_options_new RENAME TO decision_options;
CREATE INDEX decision_options_by_decision ON decision_options(decision_id);

-- An owner's answer finds the gap its decision proposed.
CREATE INDEX song_gaps_by_decision ON song_gaps(decision_id) WHERE decision_id IS NOT NULL;
