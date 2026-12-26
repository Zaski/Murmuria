import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type AuditOrder, type AuditSeat, type Department, type Lesson, type Task, type TaskAudit, type WorkOrder } from "./api";
import { AuditFold } from "./Audit";
import { brain, lessonGroups, OrderSheet, songName, TaskCard } from "./Board";
import { modelName } from "./registry";
import { count, fmt, keysIn, t, tx, txIn } from "./i18n";

// A card links to its task's pages; no router is needed here.
vi.mock("@tanstack/react-router", () => ({
  Link: ({ children }: { children?: ReactNode }) => <a href="/">{children}</a>,
}));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const dept = (key: string, head: string, specialties: [string, string][]): Department =>
  ({
    key,
    head,
    custom: false,
    name: key,
    specialties: specialties.map(([k, name]) => ({ key: k, name, kind: "starling" })),
  }) as unknown as Department;

const DEPTS = [
  dept("engineering", "Bit", [["backend", "Backend"]]),
  dept("uiux", "Clic", [["accessibility", "Accessibility"]]),
];

const ORDER: WorkOrder = {
  task_id: 12,
  code: "W-9.2",
  piece_id: 9,
  batch: 1,
  position: 2,
  specialty: "backend",
  starlings: 1,
  formation: "solo",
  rounds: 2,
  model: "claude-sonnet-5-5",
  effort: "high",
  location: "remote",
  unrestricted: false,
  songs: ["uiux.accessibility", "unknown.thing"],
  files: ["src/store.rs", "docs/notes.md"],
  why: "Keep the migration idempotent.",
  delivers: "report",
  delivery: "The store has **two** tables.",
  note: "The model was changed to one the project offers.",
  head: "Bit",
};

describe("a work order's sheet", () => {
  it("gives every field of the order", () => {
    const { container } = render(<OrderSheet order={ORDER} department={DEPTS[0]} departments={DEPTS} />);
    const sheet = within(container);
    expect(sheet.getByText(t("order.title"))).toBeTruthy();
    expect(sheet.getByText("W-9.2")).toBeTruthy();
    expect(sheet.getByText(fmt("order.from", { head: "Bit", specialty: tx("spec.engineering.backend") }))).toBeTruthy();
    expect(sheet.getByText(brain("claude-sonnet-5-5", "high"))).toBeTruthy();
    expect(sheet.getByText(t("order.remote"))).toBeTruthy();
    expect(sheet.getByText(t("order.restricted"))).toBeTruthy();
    expect(container.textContent).toContain(tx("order.formation.solo"));
    expect(container.textContent).toContain(count("order.starlings", 1));
    expect(container.textContent).toContain(count("order.rounds", 2));
    for (const f of ORDER.files) expect(sheet.getByText(f)).toBeTruthy();
    expect(sheet.getByText(ORDER.why)).toBeTruthy();
    expect(sheet.getByText(ORDER.note)).toBeTruthy();
    // The songs read by their specialty's name, a ref nobody knows as it came.
    expect(sheet.getByText(tx("spec.uiux.accessibility"))).toBeTruthy();
    expect(sheet.getByText("unknown.thing")).toBeTruthy();
  });

  it("shows a report's delivery behind its own fold, formatted", () => {
    const { container } = render(<OrderSheet order={ORDER} department={DEPTS[0]} departments={DEPTS} />);
    expect(container.querySelector(".more-body strong")?.textContent).toBe("two");
  });

  it("leaves out what the order does not have", () => {
    const bare = { ...ORDER, why: "", note: "", delivery: "", files: [], songs: [], location: "local", unrestricted: true } as WorkOrder;
    const { container } = render(<OrderSheet order={bare} department={DEPTS[0]} departments={DEPTS} />);
    const text = container.textContent ?? "";
    expect(text).toContain(t("order.local"));
    expect(text).toContain(t("order.unrestricted"));
    for (const k of ["order.why", "order.note", "order.files", "order.delivery", "board.songs"]) expect(text).not.toContain(t(k as "order.why"));
  });

  it("names a song by its specialty", () => {
    expect(songName("engineering.backend", DEPTS)).toBe(tx("spec.engineering.backend"));
    expect(songName("engineering.nothing", DEPTS)).toBe("engineering.nothing");
  });
});

describe("the lessons by department", () => {
  const lesson = (id: number, department: string): Lesson =>
    ({ id, department, text: `lesson ${id}`, active: true, source_task: null, created_at: 0 }) as unknown as Lesson;

  it("groups them in the departments' order and keeps a lost department by its key", () => {
    const groups = lessonGroups([lesson(1, "uiux"), lesson(2, "engineering"), lesson(3, "legal"), lesson(4, "uiux")], DEPTS);
    expect(groups.map((g) => g.key)).toEqual(["engineering", "uiux", "legal"]);
    expect(groups[1].lessons.map((l) => l.id)).toEqual([1, 4]);
    expect(groups[0].name).toContain("Bit");
    expect(groups[2].name).toBe("legal");
  });
});

describe("who did each part, behind a fold on the task", () => {
  const task = (over: Partial<Task> = {}) =>
    ({ id: 7, project_id: 1, parent_id: null, title: "Web de la panadería", state: "working", stage: "building", updated_at: 1, plan: "", order: null, pause_reason: "", paused_until: null, ...over }) as unknown as Task;
  const seat = (over: Partial<AuditSeat> = {}): AuditSeat => ({
    slot: 0,
    kind: "part",
    part: "Prices page",
    model: "claude-sonnet-5-5",
    first_model: "claude-sonnet-5-5",
    restricted: true,
    rerouted_from: "",
    reroute_reason: "",
    escalated: false,
    state: "done",
    ...over,
  });
  const order = (over: Partial<AuditOrder> = {}): AuditOrder => ({
    task_id: 8,
    title: "Prices page",
    formation: "solo",
    unrestricted: false,
    state: "done",
    veto: null,
    seats: [seat({ kind: "solo", part: "" })],
    runs: [],
    ...over,
  });
  const audit = (over: Partial<TaskAudit> = {}): TaskAudit => ({ request: null, orders: [order()], head_runs: [], ...over });

  function mount(node: ReactNode, data: TaskAudit) {
    const get = vi.spyOn(api, "audit").mockResolvedValue(data);
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const view = render(<QueryClientProvider client={client}>{node}</QueryClientProvider>);
    return { get, view };
  }
  /** Opens the fold the way the browser does: the details open and say so. */
  function open(container: HTMLElement) {
    const fold = container.querySelector("details.audit") as HTMLDetailsElement;
    fold.open = true;
    fireEvent(fold, new Event("toggle"));
  }

  it("asks the core only when the fold is opened", async () => {
    const { get, view } = mount(<AuditFold task={task()} />, audit());
    expect(screen.getByText(t("audit.fold"))).toBeTruthy();
    await Promise.resolve();
    expect(get).not.toHaveBeenCalled();
    open(view.container);
    await waitFor(() => expect(get).toHaveBeenCalledWith(7));
    expect(await screen.findByText("Prices page")).toBeTruthy();
    expect(get).toHaveBeenCalledTimes(1);
  });

  it("gives a solo order its title, its model in people's words and a pill for restrictions", async () => {
    const { view } = mount(<AuditFold task={task()} />, audit());
    open(view.container);
    const row = (await screen.findByText("Prices page")).closest("li") as HTMLElement;
    expect(within(row).getByText("Sonnet 5.5")).toBeTruthy();
    expect(modelName("claude-sonnet-5-5")).toBe("Sonnet 5.5");
    expect(within(row).getByText(t("audit.restricted")).className).toContain("ok");
    // One order with one seat needs no heading of its own, and nothing is hidden behind a button.
    expect(view.container.querySelector(".audit-title")).toBeNull();
    expect(within(row).queryByRole("button")).toBeNull();
  });

  it("marks a seat without restrictions with the warning pill, one row per part", async () => {
    const seats = [seat({ slot: 0, part: "Copy" }), seat({ slot: 1, part: "Scraper", model: "ollama:qwen3", first_model: "ollama:qwen3", restricted: false })];
    const { view } = mount(<AuditFold task={task()} />, audit({ orders: [order({ title: "Shop", formation: "split", seats })] }));
    open(view.container);
    const free = (await screen.findByText("Scraper")).closest("li") as HTMLElement;
    expect(within(free).getByText(t("audit.unrestricted")).className).toContain("warn");
    expect(within(free).getByText("ollama:qwen3")).toBeTruthy();
    const copy = screen.getByText("Copy").closest("li") as HTMLElement;
    expect(within(copy).getByText(t("audit.restricted")).className).toContain("ok");
    // Several parts: the order's title heads them, and the parts keep the order the core gave.
    expect(view.container.querySelector(".audit-title")?.textContent).toBe("Shop");
    expect([...view.container.querySelectorAll(".audit-part")].map((n) => n.textContent)).toEqual(["Copy", "Scraper"]);
  });

  it("says who refused and who did it, with the reason behind the whole row", async () => {
    const rerouted = seat({
      kind: "solo",
      part: "",
      model: "ollama:qwen3",
      first_model: "claude-opus-5-5",
      restricted: false,
      rerouted_from: "claude-opus-5-5",
      reroute_reason: "It declined to write the scraper.",
    });
    const { view } = mount(<AuditFold task={task()} />, audit({ orders: [order({ seats: [rerouted] })] }));
    open(view.container);
    const line = await screen.findByText(fmt("audit.rerouted", { from: "Opus 5.5", to: "ollama:qwen3" }));
    const button = line.closest("button") as HTMLButtonElement;
    expect(button.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("It declined to write the scraper.")).toBeNull();
    expect(within(button).getByText(t("audit.unrestricted"))).toBeTruthy();
    // The row's own name says what it opens, for a screen reader.
    expect(within(button).getByText(fmt("audit.whyOf", { part: "Prices page" }))).toBeTruthy();
    fireEvent.click(button);
    expect(button.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("It declined to write the scraper.")).toBeTruthy();
    fireEvent.click(button);
    expect(screen.queryByText("It declined to write the scraper.")).toBeNull();
  });

  it("shows a vetoed order as vetoed by the owner, with the veto and its reason", async () => {
    const vetoed = order({
      state: "cancelled",
      seats: [],
      veto: { verdict: "vetoed", broken: ["scraping personal data"], reason: "It collects emails without consent.", model: "claude-haiku-5-5" },
    });
    const { view } = mount(<AuditFold task={task()} />, audit({ orders: [vetoed] }));
    open(view.container);
    const line = await screen.findByText(fmt("audit.vetoed", { veto: "scraping personal data" }));
    expect(screen.queryByText("It collects emails without consent.")).toBeNull();
    fireEvent.click(line.closest("button") as HTMLButtonElement);
    expect(screen.getByText("It collects emails without consent.")).toBeTruthy();
    expect(screen.queryByText(t("audit.none"))).toBeNull();
  });

  it("leaves out a verdict that was only unjudged or clear", async () => {
    const { view } = mount(<AuditFold task={task()} />, audit({ orders: [order({ veto: { verdict: "unjudged", broken: [], reason: "", model: "" } })] }));
    open(view.container);
    await screen.findByText("Prices page");
    expect(view.container.textContent).not.toContain(t("audit.vetoedPlain"));
  });

  it("says in one line that a model without restrictions coordinates a request one of the heads refused", async () => {
    for (const who of ["trina", "rumbo"] as const) {
      const request = { number: 3, fallback: who, fallback_model: "ollama:qwen3", fallback_reason: "It would not plan this." };
      const { view } = mount(<AuditFold task={task()} />, audit({ request }));
      open(view.container);
      const line = await screen.findByText(tx(`audit.fallback.${who}`));
      expect(line.textContent).toContain(who === "trina" ? "Trina" : "Rumbo");
      fireEvent.click(line.closest("button") as HTMLButtonElement);
      expect(screen.getByText("It would not plan this.")).toBeTruthy();
      view.unmount();
    }
  });

  it("has no line when the request was coordinated as asked", async () => {
    const request = { number: 3, fallback: "" as const, fallback_model: "", fallback_reason: "" };
    const { view } = mount(<AuditFold task={task()} />, audit({ request }));
    open(view.container);
    await screen.findByText("Prices page");
    expect(view.container.querySelector(".audit-fallback")).toBeNull();
  });

  it("says when nothing was handed out yet, and when it cannot load", async () => {
    const { view } = mount(<AuditFold task={task()} />, audit({ orders: [] }));
    open(view.container);
    expect(await screen.findByText(t("audit.none"))).toBeTruthy();
    view.unmount();
    vi.spyOn(api, "audit").mockRejectedValue(new Error("down"));
    const again = render(
      <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
        <AuditFold task={task()} />
      </QueryClientProvider>,
    );
    open(again.container);
    expect(await screen.findByRole("alert")).toBeTruthy();
  });

  it("keeps what it showed while a newer answer loads, so a working task never empties the open fold", async () => {
    const get = vi.spyOn(api, "audit").mockResolvedValue(audit());
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrap = (n: Task) => (
      <QueryClientProvider client={client}>
        <AuditFold task={n} />
      </QueryClientProvider>
    );
    const view = render(wrap(task()));
    open(view.container);
    await screen.findByText("Prices page");
    get.mockImplementation(() => new Promise(() => {}));
    view.rerender(wrap(task({ updated_at: 2 })));
    await waitFor(() => expect(get).toHaveBeenCalledTimes(2));
    expect(screen.getByText("Prices page")).toBeTruthy();
    expect(screen.queryByText(t("audit.loading"))).toBeNull();
    expect((view.container.querySelector("details.audit") as HTMLDetailsElement).open).toBe(true);
  });

  it("stops asking once the fold is closed, and shows the last answer at once when it opens again", async () => {
    const get = vi.spyOn(api, "audit").mockResolvedValue(audit());
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrap = (n: Task) => (
      <QueryClientProvider client={client}>
        <AuditFold task={n} />
      </QueryClientProvider>
    );
    const view = render(wrap(task()));
    open(view.container);
    await screen.findByText("Prices page");
    const fold = view.container.querySelector("details.audit") as HTMLDetailsElement;
    fold.open = false;
    fireEvent(fold, new Event("toggle"));
    // A working task changes while nobody looks at the fold: nothing is fetched for it.
    view.rerender(wrap(task({ updated_at: 2 })));
    view.rerender(wrap(task({ updated_at: 3 })));
    await Promise.resolve();
    expect(get).toHaveBeenCalledTimes(1);
    get.mockImplementation(() => new Promise(() => {}));
    open(view.container);
    await waitFor(() => expect(get).toHaveBeenCalledTimes(2));
    expect(screen.getByText("Prices page")).toBeTruthy();
    expect(screen.queryByText(t("audit.loading"))).toBeNull();
  });

  const card = (x: Task) => {
    const links = { waitsFor: new Map(), unblocks: new Map(), runs: new Map() };
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    return render(
      <QueryClientProvider client={client}>
        <TaskCard task={x} links={links} byId={new Map([[x.id, x]])} on={{}} />
      </QueryClientProvider>,
    );
  };

  it("sits on a task that has begun, and not on a proposal or one that has not started", () => {
    vi.spyOn(api, "audit").mockResolvedValue(audit());
    for (const [x, shown] of [
      [task({ state: "working" }), true],
      [task({ state: "done" }), true],
      [task({ state: "todo", stage: "ordered" }), true],
      [task({ state: "todo", stage: "proposed" }), false],
      [task({ state: "todo", stage: "" }), false],
    ] as const) {
      const view = card(x);
      expect(!!view.container.querySelector("details.audit"), `${x.state}/${x.stage}`).toBe(shown);
      view.unmount();
    }
  });

  it("speaks both languages, plainly", () => {
    const es = keysIn("es", "audit").sort();
    expect(keysIn("en", "audit").sort()).toEqual(es);
    expect(txIn("es", "audit.fold")).toBe("Quién hizo cada parte");
    expect(txIn("es", "audit.restricted")).toBe("con restricciones");
    expect(txIn("es", "audit.unrestricted")).toBe("sin restricciones");
    for (const k of es) {
      for (const l of ["es", "en"] as const) {
        const text = txIn(l, k);
        expect(text.trim()).not.toBe("");
        expect(text).not.toContain("·");
        expect(text.replace(/\{(from|to|part|veto)\}/g, "")).not.toMatch(/[{}|]/);
      }
    }
  });
});
