-- What each agent run came to (ok, refusal, partial, loop, repeated, stalled; empty when not judged), with the
-- reason in `note`, and a short hash of its answer to tell a repeat of the previous round.
ALTER TABLE runs ADD COLUMN outcome TEXT NOT NULL DEFAULT '';
ALTER TABLE runs ADD COLUMN digest TEXT NOT NULL DEFAULT '';
