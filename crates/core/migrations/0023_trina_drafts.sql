-- What a starling raises for the owner (a question or a report) is first a hidden draft that the lead rewrites.
ALTER TABLE decisions ADD COLUMN drafting INTEGER NOT NULL DEFAULT 0 CHECK (drafting IN (0, 1));
ALTER TABLE decisions ADD COLUMN draft TEXT NOT NULL DEFAULT '';
ALTER TABLE decisions ADD COLUMN written_by TEXT NOT NULL DEFAULT '';
ALTER TABLE decisions ADD COLUMN write_attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE decisions ADD COLUMN why TEXT NOT NULL DEFAULT '';
ALTER TABLE decisions ADD COLUMN improves TEXT NOT NULL DEFAULT '';
ALTER TABLE docs ADD COLUMN drafting INTEGER NOT NULL DEFAULT 0 CHECK (drafting IN (0, 1));
ALTER TABLE docs ADD COLUMN draft TEXT NOT NULL DEFAULT '';
ALTER TABLE docs ADD COLUMN written_by TEXT NOT NULL DEFAULT '';
ALTER TABLE docs ADD COLUMN write_attempts INTEGER NOT NULL DEFAULT 0;
CREATE INDEX decisions_drafting ON decisions(project_id) WHERE drafting = 1;
CREATE INDEX docs_drafting ON docs(project_id) WHERE drafting = 1;
