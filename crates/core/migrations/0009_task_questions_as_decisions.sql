-- An agent's question is a decision, and the task it stops is blocked by it until the owner chooses. The task points
-- at the decision it waits for; a new round of the decision takes the link over.
ALTER TABLE tasks ADD COLUMN blocked_by_decision INTEGER REFERENCES decisions(id) ON DELETE SET NULL;
CREATE INDEX tasks_blocked_by_decision ON tasks(blocked_by_decision);

-- Questions asked the old way (a task waiting_user with its question in waiting_for) become decisions: one per task,
-- in a group per task, with the question whole as the context and two neutral options. waiting_for is emptied only
-- after it was copied.
INSERT INTO decision_groups(project_id, title, created_at)
SELECT project_id, 'Tarea #' || id || ' · ' || title, CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
FROM tasks WHERE state = 'waiting_user'
ON CONFLICT DO NOTHING;

INSERT INTO decisions(project_id, title, weight, state, group_id, context, round, asked_by, kind, created_at, updated_at)
SELECT t.project_id, 'Tarea #' || t.id || ': ' || t.title, 'blocking', 'pending',
       (SELECT g.id FROM decision_groups g WHERE g.project_id = t.project_id AND g.title = 'Tarea #' || t.id || ' · ' || t.title),
       t.waiting_for, 1, 'builder', 'technical',
       CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER), CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
FROM tasks t WHERE t.state = 'waiting_user';

UPDATE tasks SET blocked_by_decision = (
  SELECT max(d.id) FROM decisions d
  WHERE d.project_id = tasks.project_id AND d.title = 'Tarea #' || tasks.id || ': ' || tasks.title
    AND d.asked_by = 'builder' AND d.weight = 'blocking' AND d.state = 'pending'
) WHERE state = 'waiting_user';

INSERT INTO decision_options(decision_id, label)
SELECT blocked_by_decision, 'Seguir como propones' FROM tasks
WHERE state = 'waiting_user' AND blocked_by_decision IS NOT NULL;
INSERT INTO decision_options(decision_id, label)
SELECT blocked_by_decision, 'No hacerlo así (explícalo en el comentario)' FROM tasks
WHERE state = 'waiting_user' AND blocked_by_decision IS NOT NULL;

UPDATE tasks SET state = 'blocked', stage = 'blocked', waiting_for = '',
  updated_at = CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER),
  state_changed_at = CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
WHERE state = 'waiting_user' AND blocked_by_decision IS NOT NULL;
