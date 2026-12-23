-- An agent's question is a decision, and the task it stops is blocked by it until the owner answers. The task points
-- at the decision it waits for; a new round of the decision takes the link over.
ALTER TABLE tasks ADD COLUMN blocked_by_decision INTEGER REFERENCES decisions(id) ON DELETE SET NULL;
CREATE INDEX tasks_blocked_by_decision ON tasks(blocked_by_decision);

-- Questions asked the old way (a task waiting_user with its question in waiting_for) become decisions the owner
-- answers in words: one per task, in a group named after the task, with the question whole as the context. The
-- title is the question's first line when it is short, else the task's title. A marker at the start of the title
-- ties each new decision to its task until it is taken off; waiting_for is emptied only after it was copied.
INSERT INTO decision_groups(project_id, title, created_at)
SELECT DISTINCT project_id, title, CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
FROM tasks WHERE state = 'waiting_user'
ON CONFLICT DO NOTHING;

INSERT INTO decisions(project_id, title, weight, state, group_id, context, round, asked_by, kind, created_at, updated_at)
SELECT t.project_id,
       '[task ' || t.id || '] ' || CASE
         WHEN length(trim(substr(t.waiting_for, 1, instr(t.waiting_for || char(10), char(10)) - 1))) BETWEEN 1 AND 120
           THEN trim(substr(t.waiting_for, 1, instr(t.waiting_for || char(10), char(10)) - 1))
         ELSE t.title
       END,
       'blocking', 'pending',
       (SELECT g.id FROM decision_groups g WHERE g.project_id = t.project_id AND g.title = t.title),
       t.waiting_for, 1, 'builder', 'technical',
       CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER), CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
FROM tasks t WHERE t.state = 'waiting_user';

UPDATE tasks SET blocked_by_decision = (
  SELECT max(d.id) FROM decisions d
  WHERE d.project_id = tasks.project_id AND d.title LIKE '[task ' || tasks.id || '] %'
) WHERE state = 'waiting_user';

UPDATE decisions SET title = substr(title, instr(title, '] ') + 2)
WHERE id IN (SELECT blocked_by_decision FROM tasks WHERE state = 'waiting_user' AND blocked_by_decision IS NOT NULL);

UPDATE tasks SET state = 'blocked', stage = 'blocked', waiting_for = '',
  updated_at = CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER),
  state_changed_at = CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
WHERE state = 'waiting_user' AND blocked_by_decision IS NOT NULL;
