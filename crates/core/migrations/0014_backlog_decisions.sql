-- Accepting or dropping a proposed backlog entry is a decision linked to the entry. Every round and every later
-- decision on the same entry keeps the link, as the record of why it changed. Each option says what choosing it does
-- to the entry: '' leaves it proposed, 'planned' plans it, 'dropped' drops it.
-- Existing entries are left as they are: proposed ones are decided from now on through a decision.
ALTER TABLE decisions ADD COLUMN backlog_id INTEGER REFERENCES backlog(id) ON DELETE SET NULL;
CREATE INDEX decisions_by_backlog ON decisions(backlog_id);
ALTER TABLE decision_options ADD COLUMN effect TEXT NOT NULL DEFAULT '' CHECK (effect IN ('', 'planned', 'dropped'));
