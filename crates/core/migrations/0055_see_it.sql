-- How the owner sees or tries a finished piece: one sentence, and the page of Murmuria it is on when it is one of its own.
ALTER TABLE tasks ADD COLUMN owner_try TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN owner_screen TEXT NOT NULL DEFAULT '';
-- What an agent writes down goes through a head first, whatever its kind: the owner reads what a head passed on.
UPDATE backlog SET audience = 'team'
WHERE audience = 'owner' AND author NOT IN ('user', 'lead') AND state IN ('open', 'proposed')
  AND NOT EXISTS (SELECT 1 FROM backlog_comments c WHERE c.backlog_id = backlog.id AND c.author = 'head');
