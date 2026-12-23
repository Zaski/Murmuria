import { describe, expect, it } from "vitest";
import type { ProjectSummary } from "./api";
import { groupOf, needs, starlings } from "./groups";

const base: ProjectSummary = {
  id: 1,
  name: "A",
  description: "",
  folder: "x",
  autorun: true,
  archived: false,
  created_at: 0,
  updated_at: 0,
  todo: 0,
  proposed: 0,
  paused: 0,
  working: 0,
  waiting: 0,
  blocked: 0,
  done: 0,
  pending_decisions: 0,
  open_backlog: 0,
  last_activity: 0,
  lead_busy: false,
};

describe("sidebar groups", () => {
  it("puts what needs the owner first, even when the project is busy", () => {
    const p = { ...base, working: 1, pending_decisions: 2, proposed: 1 };
    expect(groupOf(p)).toBe("needs");
    expect(needs(p)).toBe(3);
  });
  it("counts a task waiting for a decision once, through its decision", () => {
    expect(needs({ ...base, pending_decisions: 1, waiting: 1 })).toBe(1);
    expect(needs({ ...base, blocked: 1 })).toBe(1);
    expect(groupOf({ ...base, pending_decisions: 1, waiting: 1 })).toBe("needs");
  });
  it("tells working, queued, paused and idle apart", () => {
    expect(groupOf({ ...base, lead_busy: true })).toBe("working");
    expect(starlings({ ...base, working: 1, lead_busy: true })).toBe(2);
    expect(groupOf({ ...base, todo: 2 })).toBe("queued");
    expect(groupOf({ ...base, todo: 2, autorun: false })).toBe("paused");
    expect(groupOf({ ...base, autorun: false })).toBe("paused");
    expect(groupOf(base)).toBe("idle");
  });
  it("keeps archived projects apart whatever they hold", () => {
    expect(groupOf({ ...base, archived: true, waiting: 3 })).toBe("archived");
  });
});
