-- A chat notice about a task knows its task and carries a fingerprint (its kind and content, plus what the body
-- leaves out, such as why a task was blocked). A task notice equal to the last notice of the same task is not posted
-- again, also after a restart. Older notices and every other message keep both empty. Deleting a task keeps its
-- notices in the chat: they only lose the link.
ALTER TABLE messages ADD COLUMN task_id INTEGER REFERENCES tasks(id) ON DELETE SET NULL;
ALTER TABLE messages ADD COLUMN fingerprint TEXT;
CREATE INDEX messages_by_task ON messages(task_id, id) WHERE task_id IS NOT NULL;
