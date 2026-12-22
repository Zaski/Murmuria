-- Usage caps are checked against what every agent call spent in a window (the last five hours, the last week),
-- across all projects: look runs up by time alone.
CREATE INDEX runs_time ON runs(started_at);
