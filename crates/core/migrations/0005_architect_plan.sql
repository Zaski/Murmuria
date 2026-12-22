-- The architect's plan for a task (technical decisions, steps, tools), kept as readable text for the panel and the
-- builder. Empty until the architect has worked on the task.
ALTER TABLE tasks ADD COLUMN plan TEXT NOT NULL DEFAULT '';
