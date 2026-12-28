-- Everything the owner is told goes through one department.
UPDATE departments SET name = 'Communication', activation = 'always' WHERE key = 'content' AND project_id IS NULL;

-- What the owner has once a piece is finished, in one or two sentences of theirs.
ALTER TABLE tasks ADD COLUMN owner_result TEXT NOT NULL DEFAULT '';
