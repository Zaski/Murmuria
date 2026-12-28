import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, createRootRoute, createRouter, RouterProvider } from "@tanstack/react-router";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type Department, type OwnerBoard, type OwnerCard } from "./api";
import { Board, mapColumns } from "./Board";
import { nowLine, STATES } from "./cards";
import { fmt, keysIn, t, tx } from "./i18n";
import { Today } from "./Today";

const way = { plan: "todo", build: "todo", quality: "todo", security: "todo", told: "todo" } as const;
const card = (id: number, over: Partial<OwnerCard> = {}): OwnerCard => ({
  id,
  title: `F${id}`,
  summary: "",
  how: "",
  screen: "",
  objective: null,
  state: "next",
  reason: "none",
  until: null,
  decision: null,
  phase: "",
  small: false,
  department: "",
  value: "",
  place: null,
  way,
  done_orders: 0,
  total_orders: 0,
  orders: [],
  starlings: 0,
  waits_for: [],
  unlocks: [],
  redone: 0,
  minutes: 0,
  cost_usd: 0,
  paid_usd: 0,
  runs: 0,
  origin: "direction",
  request: null,
  branch: "",
  created_at: 1,
  changed_at: 1,
  ...over,
});
const order = (id: number, state: "done" | "running" | "next", stage = "") => ({
  id,
  code: `W-1.${id}`,
  title: `O${id}`,
  state,
  stage,
  specialty: "backend",
  starlings: 1,
  model: "sonnet",
  songs: [],
  passes: { built: state === "done" ? 2 : 0, head: 0, quality: 0, security: 0 },
  cost_usd: 0,
});
const board = (cards: OwnerCard[], over: Partial<OwnerBoard> = {}): OwnerBoard => ({
  mood: "well",
  ordered: null,
  reason: "none",
  until: null,
  starlings: 1,
  questions: 0,
  pulse: { running: 1, needs_you: 0, next: 1, waiting: 1, paused: 0, done: 1 },
  objectives: [{ id: 1, title: "Goal", icon: "house", state: "active" }],
  cards,
  ...over,
});
const running = card(1, { state: "running", objective: 1, done_orders: 1, total_orders: 2, starlings: 1, redone: 1, minutes: 90, cost_usd: 12, orders: [order(11, "done"), order(12, "running", "visto")], unlocks: [3] });
const all = board([running, card(2, { place: 1 }), card(3, { state: "waiting", reason: "another_piece", waits_for: [1] }), card(4, { state: "done" })]);

beforeEach(() => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.open = true;
  };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
  };
  localStorage.clear();
  vi.spyOn(api, "tasks").mockResolvedValue([]);
  vi.spyOn(api, "graph").mockResolvedValue({ dependencies: [], runs: [] });
  vi.spyOn(api, "settings").mockResolvedValue([]);
  vi.spyOn(api, "projectSongs").mockResolvedValue([]);
  vi.spyOn(api, "decisions").mockResolvedValue([]);
  vi.spyOn(api, "docs").mockResolvedValue([]);
  vi.spyOn(api, "messages").mockResolvedValue({ messages: [], lead_busy: false });
  vi.spyOn(api, "usageNow").mockRejectedValue(new Error("off"));
  vi.spyOn(api, "departments").mockResolvedValue({ exposed: false, request: 0, departments: [] });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function show(page: React.ReactElement, b: OwnerBoard) {
  vi.spyOn(api, "cards").mockResolvedValue(b);
  const root = createRootRoute({ component: () => page });
  const router = createRouter({ routeTree: root, history: createMemoryHistory({ initialEntries: ["/"] }) });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const view = render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router as never} />
    </QueryClientProvider>,
  );
  await router.load();
  return view;
}

describe("the board", () => {
  it("opens on the list: what runs, then the queue, what waits and what is done", async () => {
    const { container } = await show(<Board id={1} />, all);
    await waitFor(() => expect(container.querySelectorAll("[data-card]")).toHaveLength(4));
    expect([...container.querySelectorAll("[data-card]")].map((e) => e.getAttribute("data-card"))).toEqual(["1", "2", "3", "4"]);
    // The marks say themselves in words, and none shows for a zero.
    const live = container.querySelector<HTMLElement>('[data-card="1"]')!;
    expect(within(live).getByText(fmt("card.unlocks", { names: "F3" }))).toBeTruthy();
    expect(within(live).getByText(fmt("card.redone.one", { n: 1 }))).toBeTruthy();
    expect(container.querySelectorAll('[data-card="2"] .mark')).toHaveLength(0);
  });

  it("filters by a count of the pulse and lets go of it", async () => {
    const { container } = await show(<Board id={1} />, all);
    const beat = await screen.findByRole("button", { name: new RegExp(tx("pulse.waiting")) });
    fireEvent.click(beat);
    expect(container.querySelectorAll("[data-card]")).toHaveLength(1);
    fireEvent.click(beat);
    expect(container.querySelectorAll("[data-card]")).toHaveLength(4);
  });

  it("opens one panel of one size for every tab, and marks a done feature as seen when it closes", async () => {
    const seen = vi.spyOn(api, "taskSeen").mockResolvedValue(undefined);
    const { container } = await show(<Board id={1} />, all);
    await waitFor(() => expect(container.querySelector('[data-card="4"]')).not.toBeNull());
    fireEvent.click(container.querySelector('[data-card="4"]')!);
    const panel = container.querySelector("dialog.card-panel")!;
    for (const k of ["way", "team", "agents", "summary"]) {
      fireEvent.click(screen.getByRole("tab", { name: tx(`panel.${k}`) }));
      expect(container.querySelector("dialog.card-panel")).toBe(panel);
      expect(panel.getAttribute("style")).toBeNull();
    }
    fireEvent.click(screen.getByRole("button", { name: t("app.close") }));
    await waitFor(() => expect(container.querySelector("dialog.card-panel")).toBeNull());
    expect(seen).toHaveBeenCalledWith(4);
  });

  it("opens the panel of the feature an order belongs to", async () => {
    const { container } = await show(<Board id={1} task={12} />, all);
    await waitFor(() => expect(container.querySelector("dialog.card-panel h2")?.textContent).toBe("F1"));
  });

  it("puts each feature of the map after what it waits for, and next to what follows it", () => {
    const list = [card(1), card(2, { waits_for: [1] }), card(3, { waits_for: [2] }), card(4), card(5, { waits_for: [3, 4] })];
    expect([...mapColumns(list)].sort((a, b) => a[0] - b[0])).toEqual([[1, 0], [2, 1], [3, 2], [4, 2], [5, 3]]);
    // A loop the data should not have is cut, not followed for ever.
    expect(mapColumns([card(1, { waits_for: [2] }), card(2, { waits_for: [1] })]).size).toBe(2);
  });
});

describe("what a card says", () => {
  it("says who has it now, from the core's stage", () => {
    expect(nowLine(running, all)).toBe(fmt("now.visto", { who: "", title: "O12" }));
    expect(nowLine(all.cards[2]!, all)).toBe(fmt("now.waits", { title: "F1" }));
    const limited = card(9, { state: "paused", reason: "usage_limit" });
    expect(nowLine(limited, all)).toBe(tx("reason.usage_limit"));
  });

  it("names a head's made-to-measure specialty as written, not by a key", () => {
    const engineering = {
      key: "engineering",
      head: "Bit",
      custom: false,
      name: "engineering",
      specialties: [
        { key: "backend", name: "Backend", state: "permanent" },
        { key: "loom_tuner", name: "Loom tuner", state: "temporary" },
      ],
    } as unknown as Department;
    const at = (specialty: string) =>
      card(5, { state: "running", department: "engineering", total_orders: 1, orders: [{ ...order(51, "running", "building"), specialty }] });
    const made = nowLine(at("loom_tuner"), all, [engineering]);
    expect(made).toBe(fmt("now.starling", { who: "Loom tuner", title: "O51" }));
    expect(made).not.toContain("spec.engineering.loom_tuner");
    // The house's keep their name in the owner's language.
    expect(nowLine(at("backend"), all, [engineering])).toBe(fmt("now.starling", { who: tx("spec.engineering.backend"), title: "O51" }));
  });

  it("has words in both languages for every state, reason and mood", () => {
    for (const s of STATES) for (const k of ["card.state", "card.group"]) expect(tx(`${k}.${s}`)).not.toBe(`${k}.${s}`);
    for (const p of ["reason.", "mood.", "today.", "now.", "card.", "panel."]) expect(keysIn("es", p)).toEqual(keysIn("en", p));
  });
});

describe("today", () => {
  it("shows the state as a landscape and says it in words", async () => {
    const { container } = await show(<Today id={1} />, all);
    await waitFor(() => expect(container.querySelector(".landscape.well svg")).not.toBeNull());
    expect(container.querySelector(".landscape h2")?.textContent).toBe("F1");
    expect(screen.getByText(tx("mood.well"))).toBeTruthy();
    expect(screen.getByText(t("today.nothing"))).toBeTruthy();
  });

  it("puts the owner first when something waits for them", async () => {
    const { container } = await show(<Today id={1} />, { ...all, mood: "needs", questions: 2 });
    await waitFor(() => expect(container.querySelector(".landscape.needs")).not.toBeNull());
    expect(screen.getByText(fmt("today.needs.other", { n: 2 }))).toBeTruthy();
  });
});
