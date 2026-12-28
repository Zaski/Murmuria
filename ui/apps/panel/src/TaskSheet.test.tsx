import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  api,
  ApiFailure,
  type AuditOrder,
  type AuditSeat,
  type Department,
  type Lesson,
  type ResolvedSong,
  type Song,
  type SongAt,
  type SongLayer,
  type SongVersion,
  type Task,
  type TaskAudit,
  type TaskRun,
  type TaskState,
  type WorkOrder,
} from "./api";
import { AuditFold } from "./Audit";
import { brain, lessonGroups, OrderSheet, songName, songsStarted, TaskCard } from "./TaskSheet";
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

const dept = (key: string, head: string, specialties: [string, string, string?][]): Department =>
  ({
    key,
    head,
    custom: false,
    name: key,
    specialties: specialties.map(([k, name, state = "permanent"]) => ({ key: k, name, state })),
  }) as unknown as Department;

const DEPTS = [
  dept("engineering", "Bit", [
    ["backend", "Backend"],
    ["loom_tuner", "Loom tuner", "temporary"],
  ]),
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

const ver = (layer: SongLayer, version: number, body: string, created_at: number, inherit = false): SongVersion => ({
  layer,
  version,
  body: inherit ? "" : body,
  inherit,
  author: "owner",
  note: "",
  created_at,
});

/** The accessibility song as the project reads it: the house's text, rewritten for this project at 2000. */
const PROJECT_SONG: Song = {
  id: 5,
  reference: "uiux.accessibility",
  name: "Accesibilidad web",
  department: "uiux",
  custom: false,
  origin: "seed",
  layer: "project",
  version: 1,
  body: "Project text.",
  vetoed: null,
  lines: [
    { layer: "global", inherits: false, versions: [ver("global", 1, "House text.", 1000)] },
    { layer: "project", inherits: false, versions: [ver("project", 1, "Project text.", 2000)] },
  ],
};

/** The same song as work order 12 reads it; `own` gives the order a text of its own, written at 3000. */
function orderSong(over: Partial<Song> = {}, own = false): Song {
  const order = own
    ? { layer: "order" as const, inherits: false, versions: [ver("order", 1, "Order text.", 3000)] }
    : { layer: "order" as const, inherits: true, versions: [] };
  return {
    ...PROJECT_SONG,
    ...(own ? { layer: "order" as const, version: 1, body: "Order text." } : {}),
    lines: [...PROJECT_SONG.lines, order],
    ...over,
  };
}

/** The song as the core keeps it for order 12: a write changes it, and a later read gives it. */
let orderNow: Song;

/** The library for the project and for order 12 (the `task` the core is asked with). */
function library(order: Song = orderSong()) {
  orderNow = order;
  return vi.spyOn(api, "projectSongs").mockImplementation(async (_p: number, task?: number) => (task === undefined ? [PROJECT_SONG] : [orderNow]));
}

/** The core keeps `s` for the order and answers a write with it, without its lines. */
function keep(s: Song): ResolvedSong {
  orderNow = s;
  const { lines: _, ...r } = s;
  return r;
}

const run = (started_at: number): TaskRun => ({ task_id: 12, role: "worker", provider: "claude", model: "claude-sonnet-5-5", ok: true, cost_usd: 0, started_at, effort: "", note: "" });

/** Mounts a work order's sheet and, unless `folded`, unfolds it the way the owner does: by its summary. */
function mountSheet(props: Partial<Parameters<typeof OrderSheet>[0]> = {}, folded = false) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const r = render(
    <QueryClientProvider client={client}>
      <OrderSheet order={ORDER} department={DEPTS[0]} project={1} state="todo" {...props} />
    </QueryClientProvider>,
  );
  if (!folded) fireEvent.click(within(r.container).getByText(t("order.title")));
  return r;
}

/** Opens a song's chip and gives its panel. */
async function openSong(name: string) {
  const chip = await screen.findByRole("button", { name: new RegExp(`^${name}`) });
  expect(chip.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(chip);
  expect(chip.getAttribute("aria-expanded")).toBe("true");
  const panel = document.getElementById(chip.getAttribute("aria-controls") ?? "") as HTMLElement;
  expect(panel).toBeTruthy();
  expect(within(panel).getByRole("heading", { name })).toBeTruthy();
  return within(panel);
}

describe("a work order's sheet", () => {
  it("gives every field of the order", async () => {
    const get = library();
    const { container } = mountSheet();
    const sheet = within(container);
    // The songs read by their name in the library, a ref the library does not have as it came.
    expect(await sheet.findByText("Accesibilidad web")).toBeTruthy();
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
    const unknown = sheet.getByText("unknown.thing");
    expect(unknown.closest("button")).toBeNull();
    expect(unknown.getAttribute("title")).toBe(t("board.songMissing"));
    // The library is read once as the project sees it, and once as the order does.
    expect(get.mock.calls).toEqual([[1], [1, 12]]);
  });

  it("marks a song vetoed for this order alone before any is opened", async () => {
    library(orderSong({ vetoed: "order" }));
    mountSheet();
    const chip = await screen.findByRole("button", { name: `Accesibilidad web, ${t("board.songVetoed")}` });
    expect(chip.getAttribute("aria-expanded")).toBe("false");
    expect(chip.className).toContain("vetoed");
  });

  it("names a head's made-to-measure specialty as written, not by a key", () => {
    library();
    const { container } = mountSheet({ order: { ...ORDER, specialty: "loom_tuner", songs: [] } });
    expect(within(container).getByText(fmt("order.from", { head: "Bit", specialty: "Loom tuner" }))).toBeTruthy();
    expect(container.textContent).not.toContain("spec.engineering.loom_tuner");
  });

  it("shows a report's delivery behind its own fold, formatted", () => {
    library();
    const { container } = mountSheet();
    expect(container.querySelector(".more-body strong")?.textContent).toBe("two");
  });

  it("leaves out what the order does not have", () => {
    const get = library();
    const bare = { ...ORDER, why: "", note: "", delivery: "", files: [], songs: [], location: "local", unrestricted: true } as WorkOrder;
    const { container } = mountSheet({ order: bare });
    const text = container.textContent ?? "";
    expect(text).toContain(t("order.local"));
    expect(text).toContain(t("order.unrestricted"));
    for (const k of ["order.why", "order.note", "order.files", "order.delivery", "board.songs"]) expect(text).not.toContain(t(k as "order.why"));
    expect(get).not.toHaveBeenCalled();
  });

  it("reads the library only once the sheet is unfolded, and only while the card is open", async () => {
    const get = library();
    const { container } = mountSheet({}, true);
    await new Promise((r) => setTimeout(r, 20));
    expect(get).not.toHaveBeenCalled();
    expect(screen.getByText("uiux.accessibility")).toBeTruthy();
    fireEvent.click(within(container).getByText(t("order.title")));
    expect(await screen.findByRole("button", { name: /^Accesibilidad web/ })).toBeTruthy();
    expect(get).toHaveBeenCalledWith(1);
    cleanup();
    get.mockClear();
    mountSheet({ active: false });
    await new Promise((r) => setTimeout(r, 20));
    expect(get).not.toHaveBeenCalled();
    expect(screen.getByText("uiux.accessibility")).toBeTruthy();
  });

  it("names a song by its name in the library, or by its ref", () => {
    expect(songName("uiux.accessibility", [PROJECT_SONG])).toBe("Accesibilidad web");
    expect(songName("uiux.nothing", [PROJECT_SONG])).toBe("uiux.nothing");
    expect(songName("uiux.accessibility")).toBe("uiux.accessibility");
  });

  it("knows when an order has started: working, ended or with a run", () => {
    for (const s of ["todo", "paused", "blocked"] as const) expect(songsStarted(s, [])).toBe(false);
    for (const s of ["working", "done", "cancelled"] satisfies TaskState[]) expect(songsStarted(s, [])).toBe(true);
    expect(songsStarted("todo", [run(5000)])).toBe(true);
  });
});

describe("a waiting work order's songs", () => {
  it("opens a chip on what its starling will get, from which layer and version", async () => {
    const get = library();
    mountSheet();
    const panel = await openSong("Accesibilidad web");
    await waitFor(() => expect(get).toHaveBeenCalledWith(1, 12));
    expect(await panel.findByText("Project text.")).toBeTruthy();
    expect(panel.getByText(new RegExp(fmt("songs.current.project", { n: 1 })))).toBeTruthy();
    expect(panel.queryByText(t("board.songFrozen"))).toBeNull();
    // Only this order's layer: no button reaches every project, and nothing to go back to yet.
    expect(panel.queryByRole("button", { name: t("songs.editGlobal") })).toBeNull();
    expect(panel.queryByRole("button", { name: t("songs.inherit.order") })).toBeNull();
  });

  it("changes the text for this order alone", async () => {
    library();
    const own = orderSong({}, true);
    const write = vi.spyOn(api, "songVersion").mockImplementation(async (_id, _at, body) =>
      keep({ ...own, body, lines: own.lines.map((l) => (l.layer === "order" ? { ...l, versions: [ver("order", 1, body, 3000)] } : l)) }),
    );
    mountSheet();
    const panel = await openSong("Accesibilidad web");
    fireEvent.click(await panel.findByRole("button", { name: new RegExp(t("songs.editOrder")) }));
    const form = panel.getByRole("form", { name: t("songs.newOrder") });
    expect(within(form).getByText(t("songs.orderHint"))).toBeTruthy();
    fireEvent.change(within(form).getByLabelText(t("songs.text")), { target: { value: "  Only here. " } });
    fireEvent.click(within(form).getByRole("button", { name: t("songs.saveOrder") }));
    await waitFor(() => expect(write).toHaveBeenCalledWith(5, { project: 1, task: 12 }, "Only here.", ""));
    expect(await panel.findByText("Only here.")).toBeTruthy();
  });

  it("takes an order with a text of its own back to the project's", async () => {
    library(orderSong({}, true));
    const back = vi.spyOn(api, "inheritSong").mockImplementation(async () => keep(orderSong()));
    mountSheet();
    const panel = await openSong("Accesibilidad web");
    expect(await panel.findByText("Order text.")).toBeTruthy();
    fireEvent.click(panel.getByRole("button", { name: t("songs.inherit.order") }));
    await waitFor(() => expect(back).toHaveBeenCalledWith(5, { project: 1, task: 12 }));
    expect(await panel.findByText("Project text.")).toBeTruthy();
  });

  it("vetoes a song for this order, and lifts that veto", async () => {
    library();
    const veto = vi.spyOn(api, "vetoSong").mockImplementation(async (_id: number, _at: SongAt, vetoed: boolean) =>
      keep(orderSong({ vetoed: vetoed ? "order" : null })),
    );
    mountSheet();
    const panel = await openSong("Accesibilidad web");
    fireEvent.click(await panel.findByRole("button", { name: t("songs.veto.order") }));
    await waitFor(() => expect(veto).toHaveBeenCalledWith(5, { project: 1, task: 12 }, true));
    expect(await panel.findByText(t("songs.vetoedHint.order"))).toBeTruthy();
    // The chip says it in its name, apart from the song's name.
    const chip = screen.getByRole("button", { name: `Accesibilidad web, ${t("board.songVetoed")}` });
    expect(chip.textContent).toContain(t("board.songVetoed"));
    // Focus comes back to the button that acted, now the one that lifts the veto.
    const lift = panel.getByRole("button", { name: t("songs.lift") });
    await waitFor(() => expect(document.activeElement).toBe(lift));
    fireEvent.click(lift);
    await waitFor(() => expect(veto).toHaveBeenCalledWith(5, { project: 1, task: 12 }, false));
    await waitFor(() => expect(chip.textContent).not.toContain(t("board.songVetoed")));
  });

  it("cannot lift from the order a veto the project made", async () => {
    library(orderSong({ vetoed: "project" }));
    mountSheet();
    const chip = await screen.findByRole("button", { name: new RegExp(`^Accesibilidad web`) });
    fireEvent.click(chip);
    const panel = within(document.getElementById(chip.getAttribute("aria-controls") ?? "") as HTMLElement);
    expect(await panel.findByText(t("songs.vetoedHint.fromProject"))).toBeTruthy();
    expect(panel.queryByRole("button", { name: t("songs.lift") })).toBeNull();
    expect(panel.queryByRole("button", { name: t("songs.veto.order") })).toBeNull();
    expect(chip.textContent).toContain(t("board.songVetoed"));
  });

  it("says so when the core refuses because the order has just started", async () => {
    library();
    vi.spyOn(api, "vetoSong").mockRejectedValue(new ApiFailure(409, "started", "task"));
    mountSheet();
    const panel = await openSong("Accesibilidad web");
    fireEvent.click(await panel.findByRole("button", { name: t("songs.veto.order") }));
    expect(await panel.findByText(t("songs.err.started"))).toBeTruthy();
  });
});

describe("a started work order's songs", () => {
  /** Opens the song on an order that started, and checks it offers nothing to change. */
  async function frozen(props: Partial<Parameters<typeof OrderSheet>[0]>) {
    mountSheet(props);
    const panel = await openSong("Accesibilidad web");
    expect(panel.getByText(t("board.songFrozen"))).toBeTruthy();
    await panel.findByText(/text\.$/);
    for (const k of ["songs.editOrder", "songs.inherit.order", "songs.veto.order", "songs.lift"] as const) {
      expect(panel.queryByRole("button", { name: new RegExp(t(k)) })).toBeNull();
    }
    expect(panel.queryByRole("form")).toBeNull();
    return panel;
  }

  for (const state of ["working", "todo"] as const) {
    it(`reads the version its latest run got, and offers nothing to change (${state}, with runs)`, async () => {
      // The order got its own text at 3000, between its runs at 2500 and 6000: the latest run had it.
      library(orderSong({}, true));
      const panel = await frozen({ state, runs: [run(2500), run(6000)] });
      expect(panel.getByText("Order text.")).toBeTruthy();
      expect(panel.queryByText("Project text.")).toBeNull();
      expect(panel.getByText(new RegExp(fmt("songs.current.order", { n: 1 })))).toBeTruthy();
      // The history still reads, and marks the version that applied.
      fireEvent.click(panel.getByRole("button", { name: new RegExp(t("songs.versions")) }));
      const used = panel.getByText(t("songs.inUse")).closest("section") as HTMLElement;
      expect(within(used).getByRole("heading").textContent).toBe(tx("songs.layer.order"));
    });
  }

  it("reads the project's text when the order's own came after its only run", async () => {
    library(orderSong({}, true));
    const panel = await frozen({ state: "working", runs: [run(2500)] });
    expect(panel.getByText("Project text.")).toBeTruthy();
    expect(panel.queryByText("Order text.")).toBeNull();
    expect(panel.getByText(new RegExp(fmt("songs.current.project", { n: 1 })))).toBeTruthy();
  });

  it("words a veto as it stands: the order's own from before it started, the project's as it is now", async () => {
    library(orderSong({ vetoed: "order" }));
    let panel = await frozen({ state: "working", runs: [run(6000)] });
    expect(panel.getByText(t("songs.vetoedHint.orderStarted"))).toBeTruthy();
    expect(panel.queryByText(t("songs.vetoedHint.order"))).toBeNull();
    cleanup();
    library(orderSong({ vetoed: "project" }));
    panel = await frozen({ state: "working", runs: [run(6000)] });
    expect(panel.getByText(t("songs.vetoedHint.fromProjectNow"))).toBeTruthy();
    expect(panel.queryByText(t("songs.vetoedHint.fromProject"))).toBeNull();
  });

  it("speaks both languages for the board's songs", () => {
    for (const k of [
      "board.songFrozen",
      "board.songLoading",
      "board.songVetoed",
      "board.songMissing",
      "songs.editOrder",
      "songs.inherit.order",
      "songs.veto.order",
      "songs.err.started",
      "songs.vetoedHint.orderStarted",
      "songs.vetoedHint.fromProjectNow",
    ]) {
      for (const l of ["es", "en"] as const) {
        const text = txIn(l, k);
        expect(text.trim()).not.toBe("");
        expect(text).not.toContain("·");
      }
    }
    expect(txIn("es", "board.songLookout")).toBe("board.songLookout");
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
