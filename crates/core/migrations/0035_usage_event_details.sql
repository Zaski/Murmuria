-- Where a usage event came from: which provider and window it was about, whether the owner said it or Murmuria
-- detected it, and the text that showed it. The table is rebuilt to give each event an id; its rows are kept.
CREATE TABLE usage_events_new (
  id       INTEGER PRIMARY KEY,
  name     TEXT    NOT NULL,
  at       INTEGER NOT NULL,
  provider TEXT    NOT NULL DEFAULT '',
  "window" TEXT    NOT NULL DEFAULT '', -- empty: every window
  source   TEXT    NOT NULL DEFAULT 'manual' CHECK (source IN ('manual', 'detected')),
  evidence TEXT    NOT NULL DEFAULT ''
) STRICT;

INSERT INTO usage_events_new(name, at) SELECT name, at FROM usage_events ORDER BY at, name;
DROP TABLE usage_events;
ALTER TABLE usage_events_new RENAME TO usage_events;

CREATE UNIQUE INDEX usage_events_once ON usage_events(name, provider, "window", at);
