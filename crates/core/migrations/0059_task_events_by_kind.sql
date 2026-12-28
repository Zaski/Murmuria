-- The newest events of one kind across a project's tasks (the context warnings a head reads) seek this index and stop
-- after a few rows, instead of walking every event.
CREATE INDEX task_events_by_kind ON task_events(kind, id);
