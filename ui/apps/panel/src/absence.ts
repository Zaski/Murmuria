import type { Decision, Doc, Task } from "./api";

/** How long without touching the panel counts as being away. */
export const AWAY_MS = 30 * 60_000;

export type Digest = {
  done: Task[];
  troubled: Task[];
  decided: Decision[];
  reports: Doc[];
};

/**
 * What changed in a project since `since`, for someone who was not looking: finished tasks, tasks that ran into
 * trouble on their own (not a question, which the header already counts), decisions somebody else took and
 * reports written for the owner.
 */
export function digest(since: number, tasks: Task[], decisions: Decision[], docs: Doc[]): Digest {
  const after = (ms: number) => ms > since;
  return {
    done: tasks.filter((x) => x.state === "done" && after(x.state_changed_at)),
    troubled: tasks.filter(
      (x) => (x.state === "blocked" && !x.blocked_by_decision) || (x.state === "cancelled" && after(x.state_changed_at)),
    ).filter((x) => after(x.state_changed_at)),
    // Only what the team settled on its own: the owner's own answers are no news to them.
    decided: decisions.filter((d) => d.state === "decided" && d.decided_by !== "owner" && after(d.updated_at)),
    reports: docs.filter((d) => d.kind === "report" && d.author !== "user" && after(d.created_at)),
  };
}

export function isEmpty(d: Digest): boolean {
  return d.done.length + d.troubled.length + d.decided.length + d.reports.length === 0;
}
