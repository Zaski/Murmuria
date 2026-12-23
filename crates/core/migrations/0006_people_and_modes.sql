-- Projects can be archived. Tasks say which department they belong to (the existing domain column) and who created
-- them; decisions say who asks and what kind of choice they are.
ALTER TABLE projects ADD COLUMN archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1));
ALTER TABLE tasks ADD COLUMN created_by TEXT NOT NULL DEFAULT 'lead';
ALTER TABLE decisions ADD COLUMN asked_by TEXT NOT NULL DEFAULT 'lead';
ALTER TABLE decisions ADD COLUMN kind TEXT NOT NULL DEFAULT 'product';
