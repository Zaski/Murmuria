-- How the owner sees or tries a finished piece: one sentence, and the page of Murmuria it is on when it is one of its own.
ALTER TABLE tasks ADD COLUMN owner_try TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN owner_screen TEXT NOT NULL DEFAULT '';
