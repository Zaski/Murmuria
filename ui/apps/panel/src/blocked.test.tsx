import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider, createMemoryHistory, createRootRoute, createRouter } from "@tanstack/react-router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type Decision, type Task } from "./api";
import { BlocksTasks, waitedDecision, waitingText } from "./blocked";
import { Board, TaskCard } from "./Board";
import { count, fmt, t, tx, est } from "./i18n";

const task: Task = {
  id: 1,
  project_id: 1,
  parent_id: null,
  title: "Precios",
  objective: "Mostrar precios",
  done_when: "",
  request: "",
  state: "blocked",
  stage: "blocked",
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
  blocked_by_decision: 5,
  integration: "",
  main_sha: "",
  phase: "",
  created_at: 0,
  updated_at: 0,
  state_changed_at: 0,
  usage: { runs: 0, tokens_in: 0, tokens_out: 0, tokens_cache: 0, cost_usd: 0, paid_usd: 0, duration_ms: 0 },
};

const decision = (id: number, over: Partial<Decision> = {}): Decision => ({
  id,
  project_id: 1,
  title: "Tarea #1: ¿Euros?",
  weight: "blocking",
  state: "pending",
  decided_by: null,
  chosen: null,
  group_id: null,
  group_title: null,
  context: "¿Euros o dólares?",
  round: 1,
  previous_id: null,
  comment: "",
  feedback_sent_at: null,
  superseded: false,
  asked_by: "starling",
  kind: "technical",
  created_at: 0,
  updated_at: 0,
  summary: "",
  recommendation: "",
  backlog_id: null,
  request_id: null,
  purpose: "",
  basis: "",
  options: [],
  blocks: [{ task_id: 1, title: "Precios" }],
  ...over,
});

/** Render inside a router and a query cache that already holds the project's decisions. */
async function show(ui: ReactNode, decisions: Decision[]) {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  client.setQueryData(["decisions", 1], decisions);
  const root = createRootRoute({ component: () => <>{ui}</> });
  const router = createRouter({ routeTree: root, history: createMemoryHistory({ initialEntries: ["/"] }) });
  const view = render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router as never} />
    </QueryClientProvider>,
  );
  await router.load();
  return view;
}

const noLinks = { waitsFor: new Map(), unblocks: new Map(), runs: new Map() };

afterEach(cleanup);

describe("a task blocked by a decision", () => {
  it("follows the decision to its newest round", () => {
    const old = decision(5, { superseded: true });
    const next = decision(6, { previous_id: 5, title: "¿Moneda?" });
    expect(waitedDecision(task, [old, next])?.id).toBe(6);
    expect(waitedDecision({ ...task, state: "todo" }, [old, next])).toBeUndefined();
    expect(waitedDecision({ ...task, blocked_by_decision: null }, [old])).toBeUndefined();
  });

  it("says which decision it waits for, with the decision's number and title", () => {
    expect(waitingText(task, decision(5))).toBe(fmt("board.waitingDecision", { id: 5, title: "Tarea #1: ¿Euros?" }));
    expect(waitingText(task, undefined)).toContain("5");
    for (const k of ["board.waitingDecision", "decisions.blocksTask", "notice.task_waiting"]) expect(tx(k)).not.toBe(k);
  });

  it("shows the reason on the board as a link to the decision, and nowhere to answer", async () => {
    const { container } = await show(<TaskCard task={task} links={noLinks} byId={new Map([[1, task]])} on={{}} />, [decision(5)]);
    const link = await screen.findByRole("link", { name: new RegExp(waitingText(task, decision(5)).replace(/[?¿]/g, ".")) });
    expect(link.getAttribute("href")).toBe("/p/1/decisions/5");
    expect(container.querySelector("textarea, input[type=text], form")).toBeNull();
    expect(container.textContent).not.toContain("¿Euros o dólares?");
  });

  it("offers neither reject nor retry on the board: the decision answers it", async () => {
    await show(<TaskCard task={task} links={noLinks} byId={new Map([[1, task]])} on={{}} open />, [decision(5)]);
    expect(screen.queryByRole("button", { name: t("task.reject") })).toBeNull();
    expect(screen.queryByRole("button", { name: t("task.retry") })).toBeNull();
    expect(screen.getByRole("button", { name: t("task.delete") })).toBeTruthy();
  });

  it("lists on the decision the tasks it blocks, each a link to the board", async () => {
    await show(<BlocksTasks project={1} blocks={decision(5).blocks} />, []);
    const link = await screen.findByRole("link");
    expect(link.textContent).toContain(fmt("decisions.blocksTask", { id: 1, title: "Precios" }));
    expect(link.getAttribute("href")).toBe("/p/1/board");
  });
});

describe("the controls on a task card", () => {
  const queued: Task = { ...task, id: 2, title: "Carrito", state: "todo", stage: "queued", blocked_by_decision: null };
  const four = ["task.reject", "task.retry", "task.delete", "task.runNow"] as const;

  it("offers run now on an open queued card", async () => {
    await show(<TaskCard task={queued} links={noLinks} byId={new Map([[2, queued]])} on={{}} open />, []);
    expect(screen.getByRole("button", { name: t("task.runNow") })).toBeTruthy();
    expect(screen.getByRole("button", { name: t("task.delete") })).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("task.reject") })).toBeNull();
  });

  it("offers none of them on a running task", async () => {
    const working: Task = { ...queued, state: "working", stage: "building" };
    await show(<TaskCard task={working} links={noLinks} byId={new Map([[2, working]])} on={{}} open />, []);
    for (const k of four) expect(screen.queryByRole("button", { name: t(k) })).toBeNull();
  });

  it("asks before deleting, naming the tasks that waited for it", async () => {
    // jsdom has no modal dialogs: opening one only needs to mark it open here.
    HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
      this.open = true;
    };
    const after: Task = { ...queued, id: 3, title: "Pago" };
    const links = { ...noLinks, unblocks: new Map([[2, [3]]]) };
    await show(<TaskCard task={queued} links={links} byId={new Map([[2, queued], [3, after]])} on={{}} open />, []);
    expect(document.querySelector("dialog")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("task.delete") }));
    const sheet = document.querySelector("dialog")!;
    expect(sheet.textContent).toContain(t("task.delete.deps"));
    expect(sheet.textContent).toContain("#3 Pago");
  });

  const states: [string, Partial<Task>, string[]][] = [
    ["done", { state: "done", stage: "done" }, ["task.redo", "task.reject", "task.delete"]],
    ["cancelled", { state: "cancelled", stage: "cancelled" }, ["task.redo", "task.delete"]],
    ["paused", { state: "paused", stage: "paused" }, ["task.resume", "task.cancel", "task.retry", "task.delete"]],
    [
      "blocked without a decision",
      { state: "blocked", stage: "blocked" },
      ["task.pause", "task.done", "task.cancel", "task.retry", "task.reject", "task.delete"],
    ],
    [
      "blocked by a decision",
      { state: "blocked", stage: "blocked", blocked_by_decision: 5 },
      ["task.pause", "task.done", "task.cancel", "task.delete"],
    ],
    ["proposed", { state: "todo", stage: "proposed" }, ["task.pause", "task.done", "task.cancel", "task.delete"]],
    ["queued", { state: "todo", stage: "queued" }, ["task.pause", "task.done", "task.cancel", "task.runNow", "task.delete"]],
    ["working", { state: "working", stage: "building" }, []],
  ];
  for (const [name, over, want] of states) {
    it(`offers on a ${name} card exactly its controls, and no way back to todo but redo`, async () => {
      const card: Task = { ...queued, ...over };
      const { container } = await show(<TaskCard task={card} links={noLinks} byId={new Map([[2, card]])} on={{}} open />, [
        decision(5),
      ]);
      await screen.findByText(card.title);
      const labels = [...container.querySelectorAll("details.task > .actions button")].map((b) => b.textContent);
      expect(labels).toEqual(want.map((k) => tx(k)));
      for (const word of ["Reabrir", "Reopen"]) expect(screen.queryByRole("button", { name: word })).toBeNull();
    });
  }

  it("asks how to redo a done task in a sheet that exists only while open, continuing by default", async () => {
    HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
      this.open = true;
    };
    HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
      this.open = false;
      this.dispatchEvent(new Event("close"));
    };
    const done: Task = { ...queued, state: "done", stage: "done", review_round: 1 };
    const retry = vi.spyOn(api, "retryTask").mockResolvedValue({ ...done, state: "todo", stage: "queued" });
    await show(<TaskCard task={done} links={noLinks} byId={new Map([[2, done]])} on={{}} open />, []);
    const open = () => {
      fireEvent.click(screen.getByRole("button", { name: t("task.redo") }));
      const sheets = document.querySelectorAll("dialog");
      expect(sheets.length).toBe(1);
      return sheets[0];
    };
    const choice = (sheet: HTMLDialogElement, key: "task.redo.continue" | "task.redo.scratch") =>
      within(sheet).getByRole("radio", { name: new RegExp(t(key)) }) as HTMLInputElement;

    expect(document.querySelector("dialog")).toBeNull();
    let sheet = open();
    expect(sheet.querySelectorAll("input[type=radio]").length).toBe(2);
    expect(choice(sheet, "task.redo.continue").checked).toBe(true);
    expect(choice(sheet, "task.redo.scratch").checked).toBe(false);
    // Picking from scratch and going back leaves nothing behind: the next opening continues again.
    fireEvent.click(choice(sheet, "task.redo.scratch"));
    expect(choice(sheet, "task.redo.scratch").checked).toBe(true);
    fireEvent.click(within(sheet).getByRole("button", { name: t("task.back") }));
    expect(document.querySelector("dialog")).toBeNull();
    sheet = open();
    expect(choice(sheet, "task.redo.continue").checked).toBe(true);

    fireEvent.click(within(sheet).getByRole("button", { name: t("task.redo.send") }));
    await waitFor(() => expect(retry).toHaveBeenLastCalledWith(2, false));
    await waitFor(() => expect(document.querySelector("dialog")).toBeNull());

    sheet = open();
    fireEvent.click(choice(sheet, "task.redo.scratch"));
    fireEvent.click(within(sheet).getByRole("button", { name: t("task.redo.send") }));
    await waitFor(() => expect(retry).toHaveBeenLastCalledWith(2, true));
    expect(retry).toHaveBeenCalledTimes(2);
    retry.mockRestore();
  });
});

describe("the cancelled column", () => {
  it("lists cancelled tasks so they can be redone, and stays once they are gone", async () => {
    const done: Task = { ...task, id: 7, state: "done", stage: "done", blocked_by_decision: null };
    const cancelled: Task = { ...done, id: 8, title: "Cancelada", state: "cancelled", stage: "cancelled" };
    let tasks = [done, cancelled];
    const spies = [
      vi.spyOn(api, "tasks").mockImplementation(async () => tasks),
      vi.spyOn(api, "graph").mockResolvedValue({ dependencies: [], runs: [] }),
      vi.spyOn(api, "settings").mockResolvedValue([]),
      vi.spyOn(api, "lessons").mockResolvedValue([]),
      vi.spyOn(api, "departments").mockResolvedValue({ exposed: false, request: 0, departments: [] }),
    ];
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const root = createRootRoute({ component: () => <Board id={1} /> });
    const router = createRouter({ routeTree: root, history: createMemoryHistory({ initialEntries: ["/"] }) });
    const { container } = render(
      <QueryClientProvider client={client}>
        <RouterProvider router={router as never} />
      </QueryClientProvider>,
    );
    await router.load();
    await waitFor(() => expect(container.querySelector('section.column.cancelled details.task[data-task="8"]')).not.toBeNull());
    const before = [...container.querySelectorAll("section.column")].map((s) => s.className);
    // Redone: the column empties but keeps its place, so nothing after it slides.
    tasks = [done, { ...cancelled, state: "todo", stage: "queued" }];
    await client.invalidateQueries({ queryKey: ["tasks", 1] });
    await waitFor(() => expect(container.querySelector('section.column.todo details.task[data-task="8"]')).not.toBeNull());
    expect([...container.querySelectorAll("section.column")].map((s) => s.className)).toEqual(before);
    expect(container.querySelector("section.column.cancelled details.task")).toBeNull();
    for (const s of spies) s.mockRestore();
  });
});

describe("the cost on a task card", () => {
  const queued: Task = { ...task, id: 4, state: "todo", stage: "queued", blocked_by_decision: null };
  const card = (t: Task) => <TaskCard task={t} links={noLinks} byId={new Map([[4, t]])} on={{}} />;

  it("shows what the task cost, quietly, once it cost something", async () => {
    const paid: Task = { ...queued, usage: { ...queued.usage, runs: 3, cost_usd: 0.42 } };
    const { container } = await show(card(paid), []);
    const line = container.querySelector(".task-cost");
    expect(line?.textContent).toBe(fmt("task.cost", { usd: est(0.42), runs: count("task.runs", 3) }));
    expect(line?.classList.contains("risen")).toBe(false);
  });

  it("marks the cost line only when its cost just went up", async () => {
    const paid: Task = { ...queued, usage: { ...queued.usage, runs: 3, cost_usd: 0.42 } };
    const { container } = await show(
      <TaskCard task={paid} links={noLinks} byId={new Map([[4, paid]])} on={{}} risen />,
      [],
    );
    expect(container.querySelector(".task-cost")?.className).toBe("task-cost risen");
  });

  it("shows nothing while the cost is zero, even after runs", async () => {
    const free: Task = { ...queued, usage: { ...queued.usage, runs: 2, tokens_in: 500 } };
    const { container } = await show(card(free), []);
    await screen.findByText(free.title);
    expect(container.querySelector(".task-cost")).toBeNull();
  });
});
