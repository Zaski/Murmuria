-- A question for the owner reads at a glance: a decision carries a one-line summary and why the recommended option;
-- an option a one-line summary and whether it is the recommended one.
ALTER TABLE decisions ADD COLUMN summary TEXT NOT NULL DEFAULT '';
ALTER TABLE decisions ADD COLUMN recommendation TEXT NOT NULL DEFAULT '';
ALTER TABLE decision_options ADD COLUMN summary TEXT NOT NULL DEFAULT '';
ALTER TABLE decision_options ADD COLUMN recommended INTEGER NOT NULL DEFAULT 0 CHECK (recommended IN (0, 1));
