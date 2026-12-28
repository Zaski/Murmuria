import { describe, expect, it } from "vitest";
import { ApiFailure, type Task } from "./api";
import { at, fmt, t } from "./i18n";
import { actionError, type Controls, dependentsOf, runRefusal, taskControls } from "./taskControls";

const base: Task = {
  id: 1,
  project_id: 1,
  parent_id: null,
  title: "Precios",
  objective: "",
  done_when: "",
  request: "",
  state: "todo",
  stage: "queued",
  review_round: 0,
  outcome: "",
  size: "normal",
  branch: "",
  plan: "",
  order: null,
  department: "",
  created_by: "lead",
  paused_until: null,
  pause_reason: "",
  blocked_by_decision: null,
  integration: "",
  main_sha: "",
  phase: "",
  created_at: 0,
  updated_at: 0,
  state_changed_at: 0,
  usage: { runs: 0, tokens_in: 0, tokens_out: 0, tokens_cache: 0, cost_usd: 0, paid_usd: 0, duration_ms: 0 },
};

const task = (over: Partial<Task>): Task => ({ ...base, ...over });

describe("the controls a card offers", () => {
  const cases: [string, Partial<Task>, Controls][] = [
    ["queued", { state: "todo" }, { reject: false, retry: false, redo: false, delete: true, runNow: true }],
    ["proposed", { state: "todo", stage: "proposed" }, { reject: false, retry: false, redo: false, delete: true, runNow: false }],
    ["working", { state: "working", stage: "building" }, { reject: false, retry: false, redo: false, delete: false, runNow: false }],
    ["blocked", { state: "blocked" }, { reject: true, retry: true, redo: false, delete: true, runNow: false }],
    [
      "waiting for a decision",
      { state: "blocked", blocked_by_decision: 4 },
      { reject: false, retry: false, redo: false, delete: true, runNow: false },
    ],
    ["paused", { state: "paused" }, { reject: false, retry: true, redo: false, delete: true, runNow: false }],
    ["done", { state: "done" }, { reject: true, retry: false, redo: true, delete: true, runNow: false }],
    ["cancelled", { state: "cancelled" }, { reject: false, retry: false, redo: true, delete: true, runNow: false }],
  ];
  for (const [name, over, want] of cases) {
    it(`on a task ${name}`, () => expect(taskControls(task(over))).toEqual(want));
  }
});

describe("the tasks that waited for one", () => {
  it("lists them by number and title, whatever their state", () => {
    const a = task({ id: 2, title: "Carrito", state: "done" });
    const b = task({ id: 3, title: "Pago", state: "todo" });
    const links = { unblocks: new Map([[1, [2, 3]]]) };
    const byId = new Map([a, b].map((x) => [x.id, x]));
    expect(dependentsOf(base, links, byId)).toEqual([
      { id: 2, title: "Carrito" },
      { id: 3, title: "Pago" },
    ]);
    expect(dependentsOf(a, links, byId)).toEqual([]);
  });
});

describe("why a task cannot run now", () => {
  const refused = (body: Record<string, unknown>) => new ApiFailure(409, String(body.code), null, body);

  it("names the tasks it waits for", () => {
    const text = runRefusal(refused({ code: "dependencies", error: "…", dependencies: [4, 7] }));
    expect(text).toBe(fmt("run.why.dependencies", { ids: "#4, #7" }));
    expect(text).toContain("#4");
  });

  it("says until when the provider's limit or the cap holds", () => {
    const until = Date.now() + 3_600_000;
    expect(runRefusal(refused({ code: "provider_limit", until }))).toBe(fmt("run.why.provider_limit", { when: at(until) }));
    expect(runRefusal(refused({ code: "cap", detail: "weekly", resumes_at: until }))).toBe(fmt("run.why.cap", { when: at(until) }));
    expect(runRefusal(refused({ code: "cap", detail: "weekly", resumes_at: null }))).toBe(t("run.why.capOpen"));
  });

  it("has its own words for each known code", () => {
    expect(runRefusal(refused({ code: "project_busy", error: "Another task" }))).toBe(t("run.why.project_busy"));
  });

  it("falls back to the core's sentence for a code it does not know", () => {
    expect(runRefusal(refused({ code: "something_new", error: "A reason from the core" }))).toBe("A reason from the core");
    expect(runRefusal(refused({ code: "something_new" }))).toBe(t("task.failed"));
    expect(runRefusal(new Error("offline"))).toBe(t("task.failed"));
  });

  it("says a running task cannot be rejected, retried or deleted", () => {
    expect(actionError(refused({ code: "task_running", error: "…" }))).toBe(t("run.why.task_running"));
  });
});

describe("why a card's action did not go through", () => {
  const refused = (code: string) => new ApiFailure(409, code, null, { code, error: "An English sentence" });

  it("has its own words for every code the state change and redo can give", () => {
    for (const code of ["not_found", "invalid", "invalid_json", "task_running", "not_approved", "use_retry"] as const) {
      expect(actionError(refused(code))).toBe(t(`run.why.${code}`));
    }
  });

  it("reads the code by shape, not by class", () => {
    expect(actionError({ code: "use_retry" })).toBe(t("run.why.use_retry"));
  });

  it("never shows the core's English sentence for a code it does not know", () => {
    expect(actionError(refused("something_new"))).toBe(t("task.failed"));
    expect(actionError(new Error("offline"))).toBe(t("task.failed"));
    expect(actionError(null)).toBe(t("task.failed"));
  });
});
