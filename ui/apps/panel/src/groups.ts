// Where each project goes in the sidebar. A project sits in the first group that fits: what needs the owner comes
// before what uses resources, so nothing that waits for them is hidden under a busy project.

import type { ProjectSummary } from "./api";

export const GROUPS = ["needs", "working", "queued", "paused", "idle", "archived"] as const;
export type Group = (typeof GROUPS)[number];

/** What the owner has to do in a project: decide, unblock or approve. A task waiting for a decision is not counted
 * again: its decision already is. */
export function needs(p: ProjectSummary): number {
  return p.pending_decisions + p.blocked + p.proposed;
}

export function groupOf(p: ProjectSummary): Group {
  if (p.archived) return "archived";
  if (needs(p) > 0) return "needs";
  if (p.working > 0 || p.lead_busy) return "working";
  if (!p.autorun && p.todo > 0) return "paused";
  if (p.todo > 0) return "queued";
  if (!p.autorun) return "paused";
  return "idle";
}

/** What a project says of itself in one line: the first of these that is so. */
export type Says = "asks" | "stuck" | "proposed" | "working" | "archived" | "paused" | "queued" | "idle";
export function saysOf(p: ProjectSummary): { says: Says; n: number } {
  const n = starlings(p);
  if (p.archived) return { says: "archived", n: 0 };
  if (p.pending_decisions > 0) return { says: "asks", n: p.pending_decisions };
  if (p.blocked > 0) return { says: "stuck", n: p.blocked };
  if (p.proposed > 0) return { says: "proposed", n: p.proposed };
  if (n > 0) return { says: "working", n };
  if (!p.autorun) return { says: "paused", n: 0 };
  return { says: p.todo > 0 ? "queued" : "idle", n: 0 };
}

/** Starlings working in a project now: one per running task, plus Trina while answering. */
export function starlings(p: ProjectSummary): number {
  return p.working + (p.lead_busy ? 1 : 0);
}
