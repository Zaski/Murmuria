-- A task's own history of what happened to it outside the agent runs. At startup, a task left working by a stop or a
-- crash goes back to the queue with a `resumed` event; its next builder is told to review what the earlier attempt
-- left in the worktree. Deleting a task deletes its events: they are part of the task.
CREATE TABLE task_events (
  id INTEGER PRIMARY KEY,
  task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  note TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX task_events_by_task ON task_events(task_id, id);
