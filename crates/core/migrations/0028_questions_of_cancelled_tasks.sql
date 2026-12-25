-- A question an agent asked for a task is settled when that task is cancelled: nobody waits for the answer any more,
-- so the owner is not asked. It stays on record, settled by Murmuria with no option chosen. A trigger, because a task
-- is cancelled from many places (its owner, its piece, a new plan, the head's ruling).

CREATE TRIGGER question_of_a_cancelled_task AFTER UPDATE OF state ON tasks
WHEN NEW.state = 'cancelled' AND OLD.state <> 'cancelled' AND OLD.blocked_by_decision IS NOT NULL
BEGIN
  UPDATE decisions SET state = 'decided', decided_by = 'murmuria', drafting = 0, updated_at = NEW.updated_at
  WHERE id = OLD.blocked_by_decision AND state = 'pending'
    AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.blocked_by_decision = OLD.blocked_by_decision AND t.id <> OLD.id
                      AND t.state <> 'cancelled');
END;
