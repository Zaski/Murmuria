-- The briefer's brief for a task: the plan condensed into what the builder needs. Empty until it is made.
ALTER TABLE tasks ADD COLUMN brief TEXT NOT NULL DEFAULT '';
-- The team's memory: short lessons the coach takes from finished tasks, per project, shown to the next agents
-- while active.
CREATE TABLE team_memory (
  id INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  text TEXT NOT NULL CHECK (length(trim(text)) > 0),
  source_task INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL,
  active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1))
) STRICT;
CREATE INDEX team_memory_by_project ON team_memory(project_id, active, id);
