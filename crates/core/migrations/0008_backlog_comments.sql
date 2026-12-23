-- Comments on backlog entries. Commenting leaves the entry's state and updated_at as they are.
CREATE TABLE backlog_comments (
  id INTEGER PRIMARY KEY,
  backlog_id INTEGER NOT NULL REFERENCES backlog(id) ON DELETE CASCADE,
  body TEXT NOT NULL CHECK (length(trim(body)) > 0),
  author TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX backlog_comments_by_entry ON backlog_comments(backlog_id, id);
