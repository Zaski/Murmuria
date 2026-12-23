import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider, createMemoryHistory, createRootRoute, createRouter } from "@tanstack/react-router";
import { cleanup, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { Decision, Task } from "./api";
import { BlocksTasks, waitedDecision, waitingText } from "./blocked";
import { TaskCard } from "./Board";
import { fmt, tx } from "./i18n";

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
  brief: "",
  domain: "",
  created_by: "lead",
  paused_until: null,
  pause_reason: "",
  blocked_by_decision: 5,
  created_at: 0,
  updated_at: 0,
  state_changed_at: 0,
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
  asked_by: "builder",
  kind: "technical",
  created_at: 0,
  updated_at: 0,
  summary: "",
  recommendation: "",
  backlog_id: null,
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

  it("lists on the decision the tasks it blocks, each a link to the board", async () => {
    await show(<BlocksTasks project={1} blocks={decision(5).blocks} />, []);
    const link = await screen.findByRole("link");
    expect(link.textContent).toContain(fmt("decisions.blocksTask", { id: 1, title: "Precios" }));
    expect(link.getAttribute("href")).toBe("/p/1/board");
  });
});
