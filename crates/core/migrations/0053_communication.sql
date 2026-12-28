-- Everything the owner is told goes through one department.
UPDATE departments SET name = 'Communication', activation = 'always' WHERE key = 'content' AND project_id IS NULL;
