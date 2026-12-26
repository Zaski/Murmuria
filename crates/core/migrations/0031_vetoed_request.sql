-- A request with no plan whose English brief breaks a veto of work, or that Vigía cannot judge, is stopped before any
-- coordinator reads it: the flag shows it as `vetoed` until a plan is saved for it.
ALTER TABLE requests ADD COLUMN vetoed INTEGER NOT NULL DEFAULT 0 CHECK (vetoed IN (0, 1));
