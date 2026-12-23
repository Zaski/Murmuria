-- The effort each agent call was made with (the CLI's --effort); empty when the CLI's own default was used.
ALTER TABLE runs ADD COLUMN effort TEXT NOT NULL DEFAULT '';
