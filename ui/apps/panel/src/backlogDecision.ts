// A proposed backlog entry is accepted or dropped through a decision linked to it, never by a direct button.
import type { BacklogDecisionRequest, BacklogEffect, BacklogEntry, BacklogState } from "./api";

/** What an entry offers: buttons that change its state, and whether a decision is to be opened or followed. */
export type EntryActions = {
  states: BacklogState[];
  /** A proposed entry with no open decision: "Decide" opens one. */
  decide: boolean;
  /** The decision waiting for the owner, to follow. */
  open: number | null;
  /** The latest decision made on it, as the record of why it changed. */
  last: number | null;
};

/** An idea the team offers the owner and nobody has decided on. One with its decision open shows as that decision. */
export const offered = (e: Pick<BacklogEntry, "audience" | "state" | "open_decision_id">) =>
  e.audience !== "team" && e.state === "proposed" && !e.open_decision_id;

export function entryActions(e: BacklogEntry): EntryActions {
  const open = e.open_decision_id ?? null;
  const last = open === null ? (e.last_decision_id ?? null) : null;
  if (e.state === "proposed") return { states: [], decide: open === null, open, last };
  const states: BacklogState[] =
    e.state === "done" || e.state === "dropped"
      ? ["open"]
      : [...(e.state === "open" ? (["planned"] as BacklogState[]) : []), "done", "dropped"];
  return { states, decide: false, open, last };
}

// The question is when, not whether: what the team proposes improves the product.
const OPTIONS: [string, BacklogEffect][] = [
  ["accept", "planned"],
  ["later", ""],
  ["drop", "dropped"],
];

/** The decision on a proposed entry, in the words of `word` (one language): accepting first, as the recommendation. */
export function decisionRequest(e: BacklogEntry, word: (key: string) => string): BacklogDecisionRequest {
  return {
    title: word("backlogDecision.title").replace("{title}", e.title),
    group: word("backlogDecision.group"),
    summary: word("backlogDecision.summary"),
    recommendation: word("backlogDecision.recommendation"),
    options: OPTIONS.map(([k, effect], i) => ({
      label: word(`backlogDecision.${k}`),
      summary: word(`backlogDecision.${k}.summary`),
      pros: word(`backlogDecision.${k}.pros`),
      cons: word(`backlogDecision.${k}.cons`),
      recommended: i === 0,
      effect,
    })),
    labels: {
      kind: word(`backlog.kind.${e.kind}`),
      trigger: word("backlogDecision.trigger"),
      comments: word("backlogDecision.comments"),
      user: word("backlogDecision.you"),
      lead: word("author.lead"),
    },
  };
}
