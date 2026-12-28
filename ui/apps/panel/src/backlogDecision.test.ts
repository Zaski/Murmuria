import { describe, expect, it } from "vitest";
import type { BacklogEntry } from "./api";
import { decisionRequest, entryActions } from "./backlogDecision";
import { txIn } from "./i18n";

const entry = (state: BacklogEntry["state"], over: Partial<BacklogEntry> = {}): BacklogEntry => ({
  id: 3,
  project_id: 1,
  audience: "owner",
  department: "engineering",
  kind: "feature",
  title: "Export to PDF",
  details: "",
  state,
  trigger_note: "",
  author: "starling",
  created_at: 0,
  updated_at: 0,
  open_decision_id: null,
  last_decision_id: null,
  ...over,
});

describe("what a backlog entry offers", () => {
  it("only a decision for a proposed entry, never a direct accept or drop", () => {
    expect(entryActions(entry("proposed"))).toEqual({ states: [], decide: true, open: null, last: null });
  });
  it("the open decision instead of a new one, while it waits", () => {
    expect(entryActions(entry("proposed", { open_decision_id: 9, last_decision_id: 4 }))).toEqual({
      states: [],
      decide: false,
      open: 9,
      last: null,
    });
  });
  it("the last decision as a record, after «later»", () => {
    expect(entryActions(entry("proposed", { last_decision_id: 4 }))).toEqual({ states: [], decide: true, open: null, last: 4 });
  });
  it("the usual buttons in any other state", () => {
    expect(entryActions(entry("open")).states).toEqual(["planned", "done", "dropped"]);
    expect(entryActions(entry("planned", { last_decision_id: 4 }))).toEqual({
      states: ["done", "dropped"],
      decide: false,
      open: null,
      last: 4,
    });
    expect(entryActions(entry("dropped")).states).toEqual(["open"]);
    expect(entryActions(entry("done")).states).toEqual(["open"]);
  });
});

describe("the decision on a proposed entry", () => {
  for (const l of ["es", "en"] as const) {
    it(`reads whole in ${l}, accepting first and recommended`, () => {
      const word = (k: string) => txIn(l, k);
      const r = decisionRequest(entry("proposed"), word);
      expect(r.title).toContain("Export to PDF");
      expect(r.title).not.toContain("{title}");
      expect(r.group).toBe(word("backlogDecision.group"));
      expect(r.options.map((o) => [o.label, o.effect, o.recommended])).toEqual([
        [word("backlogDecision.accept"), "planned", true],
        [word("backlogDecision.later"), "", false],
        [word("backlogDecision.drop"), "dropped", false],
      ]);
      for (const o of r.options) {
        for (const text of [o.label, o.summary, o.pros, o.cons]) {
          expect(text).not.toMatch(/^backlogDecision\./);
          expect(text.trim()).not.toBe("");
        }
      }
      for (const text of [r.summary, r.recommendation, ...Object.values(r.labels)]) {
        expect(text).not.toMatch(/^(backlog|backlogDecision|author)\./);
      }
      expect(r.labels.kind).toBe(word("backlog.kind.feature"));
    });
  }
  it("is in Spanish and in English", () => {
    const es = decisionRequest(entry("proposed"), (k) => txIn("es", k));
    const en = decisionRequest(entry("proposed"), (k) => txIn("en", k));
    expect(es.options[1].label).toBe("Más adelante");
    expect(en.options[1].label).toBe("Later");
    expect(es.title).toBe("¿Cuándo hacemos «Export to PDF»?");
    expect(en.title).toBe("When do we do “Export to PDF”?");
    // The cost in usage is no reason to give: every change has one.
    for (const o of [...es.options, ...en.options]) expect(`${o.pros} ${o.cons}`).not.toMatch(/uso|usage|token/i);
  });
});
