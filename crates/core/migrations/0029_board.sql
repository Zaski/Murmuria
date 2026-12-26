-- The department board: what one department asks of another and what a finished piece hands to the pieces that wait
-- for it. A post belongs to a project and may name the request it came from; the pieces it comes from and goes to
-- are kept as long as they exist.
CREATE TABLE board_posts (
  id              INTEGER PRIMARY KEY,
  project_id      INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  request_id      INTEGER REFERENCES requests(id) ON DELETE SET NULL,
  kind            TEXT    NOT NULL CHECK (kind IN ('ask', 'delivery')),
  from_department TEXT    NOT NULL CHECK (from_department <> ''),
  to_department   TEXT    NOT NULL CHECK (to_department <> ''),
  -- The piece that wrote it, and the piece it is addressed to.
  from_piece      INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
  for_piece       INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
  -- A delivery answers the ask that waited for it.
  reply_to        INTEGER REFERENCES board_posts(id) ON DELETE SET NULL,
  title           TEXT    NOT NULL CHECK (trim(title) <> ''),
  body            TEXT    NOT NULL CHECK (trim(body) <> ''),
  done_when       TEXT    NOT NULL DEFAULT '',
  created_at      INTEGER NOT NULL,
  CHECK (kind <> 'ask' OR from_department <> to_department)
) STRICT;
CREATE INDEX board_posts_by_project ON board_posts(project_id, id);
CREATE INDEX board_posts_by_for_piece ON board_posts(for_piece);
CREATE INDEX board_posts_by_from_piece ON board_posts(from_piece);
-- A piece hands its delivery to each waiting piece once.
CREATE UNIQUE INDEX board_posts_one_delivery ON board_posts(from_piece, for_piece) WHERE kind = 'delivery';
