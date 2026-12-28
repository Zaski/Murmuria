-- How much context each agent call was given, in characters: the whole sealed message, and the part of it the
-- head chose (the order's do, why, files, the text of parts, positions and legs, and the deliveries it follows).
ALTER TABLE runs ADD COLUMN brief_chars INTEGER NOT NULL DEFAULT 0;
ALTER TABLE runs ADD COLUMN passed_chars INTEGER NOT NULL DEFAULT 0;
