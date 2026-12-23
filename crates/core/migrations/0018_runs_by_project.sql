-- A project's latest run in one seek: its id is the project's usage version.
CREATE INDEX runs_project_latest ON runs(project_id, id);
