// Comments on backlog entries: the order they show in and the text a comment may be sent with.

import type { BacklogComment } from "./api";

/** The oldest first; comments made in the same millisecond keep the order they were made in. */
export function oldestFirst(list: readonly BacklogComment[]): BacklogComment[] {
  return [...list].sort((a, b) => a.created_at - b.created_at || a.id - b.id);
}

/** The text to send, trimmed, or null when there is nothing to send. */
export function commentText(draft: string): string | null {
  const text = draft.trim();
  return text ? text : null;
}
