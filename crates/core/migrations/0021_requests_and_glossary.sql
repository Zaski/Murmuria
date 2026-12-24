-- Requests and the glossary. A request is what the owner asked in one turn, as Trina writes it for the team: R-n per
-- project, numbered English points each with the owner's-language version and the exact words it came from (byte
-- offsets into the original, null when the words were not found), and the original kept byte for byte. The glossary
-- holds the owner's own words and what they mean in this project; Trina learns them, the owner can fix them.

CREATE TABLE requests (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  number      INTEGER NOT NULL CHECK (number >= 1),
  title       TEXT    NOT NULL CHECK (length(trim(title)) > 0),   -- English
  owner_title TEXT    NOT NULL CHECK (length(trim(owner_title)) > 0),
  language    TEXT    NOT NULL DEFAULT '',                          -- the owner's language (es, ca, en-gb...), or empty
  original    TEXT    NOT NULL,
  state       TEXT    NOT NULL DEFAULT 'received' CHECK (state IN ('received')),
  refers_to   TEXT    NOT NULL DEFAULT '',                          -- earlier requests it amends or builds on
  message_id  INTEGER REFERENCES messages(id) ON DELETE SET NULL,   -- Trina's reply that carries its receipt
  created_at  INTEGER NOT NULL,
  UNIQUE (project_id, number)
) STRICT;
CREATE INDEX requests_message ON requests(message_id);

CREATE TABLE request_points (
  id          INTEGER PRIMARY KEY,
  request_id  INTEGER NOT NULL REFERENCES requests(id) ON DELETE CASCADE,
  position    INTEGER NOT NULL CHECK (position >= 1),
  kind        TEXT    NOT NULL CHECK (kind IN ('must', 'should', 'constraint', 'open')),
  text        TEXT    NOT NULL CHECK (length(trim(text)) > 0),     -- English, for the team
  owner_text  TEXT    NOT NULL,                                     -- the same point in the owner's language
  departments TEXT    NOT NULL DEFAULT '',                          -- department keys, space-separated: hints only
  UNIQUE (request_id, position)
) STRICT;

CREATE TABLE request_sources (
  point_id    INTEGER NOT NULL REFERENCES request_points(id) ON DELETE CASCADE,
  position    INTEGER NOT NULL CHECK (position >= 1),
  quote       TEXT    NOT NULL,
  start_byte  INTEGER,
  end_byte    INTEGER,
  CHECK ((start_byte IS NULL) = (end_byte IS NULL)),
  CHECK (start_byte IS NULL OR (start_byte >= 0 AND end_byte > start_byte)),
  PRIMARY KEY (point_id, position)
) STRICT;

CREATE TABLE glossary (
  id           INTEGER PRIMARY KEY,
  project_id   INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  term         TEXT    NOT NULL CHECK (length(trim(term)) > 0),
  key          TEXT    NOT NULL CHECK (length(key) > 0),            -- the term normalised, for matching
  meaning      TEXT    NOT NULL CHECK (length(trim(meaning)) > 0),  -- in the owner's language
  learned_in   INTEGER CHECK (learned_in IS NULL OR learned_in >= 1), -- the request number it was learned in
  written_by   TEXT    NOT NULL CHECK (written_by IN ('trina', 'owner')),
  uses         INTEGER NOT NULL DEFAULT 0 CHECK (uses >= 0),
  last_used_at INTEGER,
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX glossary_key ON glossary(project_id, key);

CREATE TABLE request_terms (
  request_id  INTEGER NOT NULL REFERENCES requests(id) ON DELETE CASCADE,
  glossary_id INTEGER NOT NULL REFERENCES glossary(id) ON DELETE CASCADE,
  PRIMARY KEY (request_id, glossary_id)
) STRICT;
