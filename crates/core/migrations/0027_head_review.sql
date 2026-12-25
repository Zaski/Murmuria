-- The head of an order's department reviews what its starlings deliver, in place of the generic reviewer, and Visto,
-- Quality's review through its lenses, takes the place of the last reviewer before the commit: their runs and
-- findings carry the roles head_review and visto, the old roles' settings go, and the history takes the new names.

DELETE FROM settings WHERE key LIKE 'reviewer.%' OR key LIKE 'final\_reviewer.%' ESCAPE '\';
UPDATE runs SET role = 'head_review' WHERE role = 'reviewer';
UPDATE runs SET role = 'visto' WHERE role = 'final_reviewer';

ALTER TABLE findings ADD COLUMN source_next TEXT NOT NULL DEFAULT ''
  CHECK (source_next IN ('', 'head_review', 'visto', 'lookout', 'examiner'));
UPDATE findings SET source_next = CASE source
  WHEN 'reviewer' THEN 'head_review'
  WHEN 'final_reviewer' THEN 'visto'
  ELSE source END;
ALTER TABLE findings DROP COLUMN source;
ALTER TABLE findings RENAME COLUMN source_next TO source;
