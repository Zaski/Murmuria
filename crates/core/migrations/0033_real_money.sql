-- What a run was really charged, next to what it would cost paid by use: the plan and local models charge nothing more.
ALTER TABLE runs ADD COLUMN paid_usd REAL NOT NULL DEFAULT 0 CHECK (paid_usd >= 0);
UPDATE runs SET paid_usd = cost_usd WHERE provider NOT IN ('', 'claude', 'ollama');

-- How much of the plan each window has used, as the provider last said it: the usage caps are measured against it.
CREATE TABLE plan_windows (
  provider     TEXT    NOT NULL,
  usage_window TEXT    NOT NULL CHECK (usage_window IN ('weekly', 'five_hour')),
  used_pct     REAL    NOT NULL CHECK (used_pct >= 0),
  resets_at    INTEGER NOT NULL,
  seen_at      INTEGER NOT NULL,
  PRIMARY KEY (provider, usage_window)
) STRICT;
