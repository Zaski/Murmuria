-- A part a restricted model refused while the owner chooses what to do with it (`models.refusals` = ask): which seat,
-- the model that refused, why, the decision that asks and whether the owner chose to move it. Empty when nothing waits.
ALTER TABLE work_orders ADD COLUMN refusal TEXT NOT NULL DEFAULT '' CHECK (refusal = '' OR json_valid(refusal));
