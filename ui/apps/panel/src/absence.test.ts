import { describe, expect, it } from "vitest";
import type { Decision, Doc, Task } from "./api";
import { digest, isEmpty } from "./absence";

const task = (id: number, state: Task["state"], at: number, by: number | null = null) =>
  ({ id, title: `t${id}`, state, state_changed_at: at, blocked_by_decision: by }) as Task;
const decision = (id: number, state: Decision["state"], at: number, by: Decision["decided_by"] = "murmuria") =>
  ({ id, title: `d${id}`, state, updated_at: at, decided_by: by }) as Decision;
const doc = (id: number, kind: Doc["kind"], author: string, at: number) => ({ id, title: `r${id}`, kind, author, created_at: at }) as Doc;

describe("what changed while the owner was away", () => {
  it("counts only what happened after they left", () => {
    const d = digest(
      100,
      [task(1, "done", 50), task(2, "done", 150), task(3, "blocked", 160), task(4, "blocked", 170, 9), task(5, "working", 180)],
      [decision(1, "decided", 90), decision(2, "decided", 120), decision(3, "pending", 130), decision(4, "decided", 140, "owner")],
      [doc(1, "report", "claude", 140), doc(2, "report", "user", 150), doc(3, "rule", "user", 150)],
    );
    expect(d.done.map((x) => x.id)).toEqual([2]);
    // A task waiting on a question is in the header already, not here.
    expect(d.troubled.map((x) => x.id)).toEqual([3]);
    // The owner's own answers (4) are not news to them.
    expect(d.decided.map((x) => x.id)).toEqual([2]);
    expect(d.reports.map((x) => x.id)).toEqual([1]);
  });

  it("is empty when nothing happened", () => {
    expect(isEmpty(digest(100, [task(1, "done", 50)], [], []))).toBe(true);
  });
});
