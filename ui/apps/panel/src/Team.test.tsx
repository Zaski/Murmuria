import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Department, DepartmentList, Specialty } from "./api";
import { fmt, t, tx } from "./i18n";

const { api } = vi.hoisted(() => ({
  api: {
    departments: vi.fn(),
    setDepartment: vi.fn(),
    addDepartment: vi.fn(),
    deleteDepartment: vi.fn(),
    getBoard: vi.fn(),
    projectSongs: vi.fn(),
    cards: vi.fn(),
    lessons: vi.fn(),
    setLesson: vi.fn(),
    improvement: vi.fn(),
  },
}));
vi.mock("./api", () => ({
  api,
  AREAS: ["coordinate", "create", "care", "operate"],
  ApiFailure: class ApiFailure extends Error {
    constructor(
      public status: number,
      public code: string,
      public field: string | null,
    ) {
      super(code);
    }
  },
}));

vi.mock("@tanstack/react-router", () => ({
  Link: (p: { to: string; params: Record<string, string>; search?: { task?: number }; className?: string; children: ReactNode }) => (
    <a
      href={
        p.to
          .replace("$projectId", p.params.projectId)
          .replace("$decisionId", p.params.decisionId)
          .replace("$tab", p.params.tab) + (p.search?.task ? `?task=${p.search.task}` : "")
      }
      className={p.className}
    >
      {p.children}
    </a>
  ),
  useNavigate: () => () => {},
}));

import { Team } from "./Team";

const house1 = (key: string): Specialty => ({ key, name: key, state: "permanent", kind: "starling", description: "", decision_id: null, task_id: null });

/** The house's organisation as the core seeds it: key, area, head, portrait, activation, specialties. */
const SEED: [string, Department["area"], string, string, Department["activation"], string[]][] = [
  ["service", "coordinate", "Trina", "trina", "always", ["intake", "presentation", "translation"]],
  ["direction", "coordinate", "Rumbo", "rumbo", "always", ["classification", "planning", "usage_allocation"]],
  ["product", "create", "Diana", "", "on_demand", ["vision", "priorities", "acceptance", "ux"]],
  ["engineering", "create", "Bit", "bit", "on_demand", ["architecture", "networking", "frontend", "backend", "data", "implementation", "optimisation"]],
  ["uiux", "create", "Clic", "clic", "on_demand", ["flows", "usability"]],
  ["research", "create", "Lupe", "lupe", "on_demand", ["web", "comparisons", "state_of_the_art", "scraping"]],
  ["art", "create", "Paleta", "paleta", "on_demand", ["illustration", "iconography", "brand", "modeling_3d"]],
  ["audiovisual", "create", "Toma", "", "on_demand", ["video_editing", "audio_voice", "animation"]],
  ["gamedesign", "create", "Dado", "dado", "on_demand", ["mechanics", "levels", "balance"]],
  ["content", "create", "Pluma", "pluma", "on_demand", ["writing", "translation", "marketing"]],
  ["docs", "create", "Folio", "folio", "per_project", ["for_agents", "technical", "for_people"]],
  ["quality", "care", "Visto", "visto", "per_project", ["tests", "fresh_eyes", "chorus_lenses"]],
  ["security", "care", "Vigía", "vigia", "exposed", ["secrets", "licences", "privacy", "vetoes"]],
  ["improvement", "care", "Silbo", "silbo", "per_project", ["retrospective", "rules", "model_routes", "new_songs"]],
  ["operations", "operate", "Tictac", "tictac", "scheduled", ["deployment", "scheduled_tasks", "backups", "monitoring"]],
  ["analytics", "operate", "Cifra", "cifra", "per_project", ["usage_costs", "metrics", "experiments", "dashboards", "context_read"]],
];

const house = (): Department[] =>
  SEED.map(([key, area, head, portrait, activation, specs], i) => ({
    key,
    area,
    position: i,
    custom: false,
    name: key,
    head,
    portrait: portrait || null,
    provisional: !portrait,
    activation,
    specialties: specs.map(house1),
    active: true,
    locked: activation === "always",
    source: activation === "always" ? "fixed" : "default",
    changed_at: null,
    owner: null,
    rumbo: null,
  }));

const legal: Department = {
  key: "legal",
  area: "care",
  position: 4,
  custom: true,
  name: "Legal",
  head: "Ley",
  portrait: null,
  provisional: false,
  activation: "on_demand",
  specialties: [house1("contratos")],
  active: true,
  locked: false,
  source: "default",
  changed_at: null,
  owner: null,
  rumbo: null,
};

let list: DepartmentList;

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <Team id={1} />
    </QueryClientProvider>,
  );
}

/** The tabs of the list, without the two of the whole team. */
const rows = (c: HTMLElement) => [...c.querySelectorAll<HTMLElement>(".vtab")].map((r) => r.dataset.part).slice(2);
const row = (c: HTMLElement, key: string) => c.querySelector<HTMLElement>(`.vtab[data-part="${key}"]`)!;
/** Opens a department and gives its page. */
const open = (c: HTMLElement, key: string) => {
  fireEvent.click(row(c, key));
  return c.querySelector<HTMLElement>(`.dept-page[data-dept="${key}"]`)!;
};
const label = (d: Department) => `${d.head} (${d.custom ? d.name : tx(`dept.${d.key}`)})`;

beforeEach(() => {
  const all = house();
  // The owner switched Quality off over Rumbo's wish to keep it.
  const quality = all.find((d) => d.key === "quality")!;
  Object.assign(quality, { active: false, source: "owner", owner: false, rumbo: true, changed_at: Date.now() - 60_000 });
  list = { exposed: false, request: 0, departments: [...all.slice(0, 14), legal, ...all.slice(14)] };
  api.departments.mockImplementation(async () => list);
  window.location.hash = "";
  api.getBoard.mockResolvedValue({ posts: [] });
  api.cards.mockResolvedValue({ cards: [] });
  api.lessons.mockResolvedValue([]);
  api.improvement.mockReturnValue(new Promise(() => {}));
  api.projectSongs.mockResolvedValue([]);
  api.setDepartment.mockImplementation(async (_p: number, key: string, active: boolean | null) => {
    const d = list.departments.find((x) => x.key === key)!;
    return { ...d, active: active ?? true, owner: active, source: active === null ? "rumbo" : "owner" };
  });
  api.addDepartment.mockResolvedValue({ ...legal, key: "ventas", name: "Ventas" });
  api.deleteDepartment.mockResolvedValue(undefined);
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.setAttribute("open", "");
  };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.removeAttribute("open");
    this.dispatchEvent(new Event("close"));
  };
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("the Team view", () => {
  it("lists the house's departments by area, in order, named after their heads", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const areas = [...container.querySelectorAll(".side-title")].map((h) => h.textContent).slice(1);
    expect(areas).toEqual(["coordinate", "create", "care", "operate"].map((a) => tx(`area.${a}`)));
    expect(rows(container)).toEqual([...SEED.slice(0, 14).map((s) => s[0]), "legal", ...SEED.slice(14).map((s) => s[0])]);
    for (const d of list.departments) expect(row(container, d.key).textContent).toContain(d.head);
    expect(tx("dept.art")).not.toBe("dept.art");
    expect(row(container, "art").textContent).toContain(tx("dept.art"));
    // One that does not work here says so, and stays in its place.
    expect(row(container, "quality").textContent).toContain(fmt("org.offIn", { name: tx("dept.quality") }));
  });

  it("shows portraits where there is art and initials where there is none", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    expect(row(container, "art").querySelector("img")?.getAttribute("src")).toBe("/guides/paleta.jpg");
    for (const [key, initial] of [
      ["product", "D"],
      ["audiovisual", "T"],
      ["legal", "L"],
    ]) {
      expect(row(container, key).querySelector("img")).toBeNull();
      expect(row(container, key).firstElementChild?.textContent).toBe(initial);
    }
  });

  it("has no switch on the departments that always work, and a switch on the rest", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    for (const key of ["service", "direction"]) {
      const page = open(container, key);
      expect(page.querySelector(".side-head input[type=checkbox]")).toBeNull();
      expect(page.textContent).toContain(tx("activation.always"));
    }
    expect(open(container, "art").querySelector(".side-head input[type=checkbox]")).not.toBeNull();
  });

  it("switches a department off for the project without moving any tab", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const before = rows(container);
    const art = list.departments.find((d) => d.key === "art")!;
    open(container, "art");
    const sw = screen.getByRole("checkbox", { name: fmt("org.switch", { name: label(art) }) });
    expect((sw as HTMLInputElement).checked).toBe(true);
    fireEvent.click(sw);
    await waitFor(() => expect(api.setDepartment).toHaveBeenCalledWith(1, "art", false));
    expect(rows(container)).toEqual(before);
    expect(row(container, "art").getAttribute("aria-current")).toBe("page");
  });

  it("shows a department's specialties, all of them starlings", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const chips = (key: string) => [...open(container, key).querySelectorAll<HTMLElement>(".orgchart-specs > li")];
    const eng = chips("engineering");
    expect(eng).toHaveLength(7);
    expect(eng.at(-1)?.textContent).toContain(tx("spec.engineering.optimisation"));
    // Songs live in the songs library: no specialty is marked as one.
    expect(container.querySelectorAll(".orgchart-specs svg, .orgchart-specs [data-kind]")).toHaveLength(0);
    expect(chips("uiux").map((c) => c.textContent)).toEqual([tx("spec.uiux.flows"), tx("spec.uiux.usability")]);
  });

  it("shows the open department's songs, read for this project", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    expect(api.projectSongs).not.toHaveBeenCalled();
    const songs = within(open(container, "engineering")).getByRole("region", { name: t("songs.title") });
    await waitFor(() => expect(songs.textContent).toContain(t("songs.empty")));
    expect(api.projectSongs).toHaveBeenCalledWith(1);
  });

  it("shows what the department has in its hands, the nearest first, without what is done", async () => {
    const card = (id: number, state: string, department: string) => ({ id, title: `Piece ${id}`, state, department, starlings: state === "running" ? 2 : 0 });
    api.cards.mockResolvedValue({ cards: [card(1, "waiting", "engineering"), card(2, "done", "engineering"), card(3, "running", "engineering"), card(4, "next", "art")] });
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    await waitFor(() => expect(row(container, "engineering").querySelector(".badge")?.textContent).toBe("2"));
    expect(row(container, "art").querySelector(".badge")).toBeNull();
    expect([...open(container, "engineering").querySelectorAll("a > span:nth-of-type(2)")].map((x) => x.textContent)).toEqual(["Piece 3", "Piece 1"]);
  });

  it("shows only the open department's lessons, and switches one off", async () => {
    const lesson = (id: number, department: string) => ({ id, project_id: 1, department, text: `Lesson ${id}`, source_task: null, created_at: id, active: true });
    api.lessons.mockResolvedValue([lesson(1, "engineering"), lesson(2, "art"), lesson(3, "engineering")]);
    api.setLesson.mockResolvedValue(undefined);
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const page = open(container, "engineering");
    await waitFor(() => expect([...page.querySelectorAll(".lesson > span:nth-of-type(2)")].map((x) => x.textContent)).toEqual(["Lesson 3", "Lesson 1"]));
    fireEvent.click(within(page).getAllByRole("checkbox", { name: t("lessons.on") })[0]);
    await waitFor(() => expect(api.setLesson).toHaveBeenCalledWith(3, false));
  });

  it("gives a department the owner switched back to Rumbo", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const quality = open(container, "quality");
    expect(quality.textContent).toContain(t("org.rumboWas.on"));
    fireEvent.click(within(quality).getByRole("button", { name: t("org.letRumbo") }));
    await waitFor(() => expect(api.setDepartment).toHaveBeenCalledWith(1, "quality", null));
    // A department nobody chose has nothing to hand back.
    expect(within(open(container, "docs")).queryByRole("button", { name: t("org.letRumbo") })).toBeNull();
  });

  it("adds a department of the project's own with its head, area and specialties", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    fireEvent.click(screen.getByRole("button", { name: t("org.add") }));
    const sheet = container.querySelector("dialog")!;
    fireEvent.change(within(sheet).getByLabelText(t("org.add.name")), { target: { value: " Ventas " } });
    fireEvent.change(within(sheet).getByLabelText(t("org.add.head")), { target: { value: "Cobre" } });
    fireEvent.change(within(sheet).getByLabelText(t("org.add.area")), { target: { value: "operate" } });
    fireEvent.change(within(sheet).getByLabelText(fmt("org.add.specialty", { n: 1 })), { target: { value: "Ofertas" } });
    fireEvent.click(within(sheet).getByRole("button", { name: t("org.add.more") }));
    fireEvent.change(within(sheet).getByLabelText(fmt("org.add.specialty", { n: 2 })), { target: { value: "Tono comercial" } });
    expect(within(sheet).queryAllByRole("checkbox")).toHaveLength(0);
    fireEvent.click(within(sheet).getByRole("button", { name: fmt("org.add.remove", { n: 1 }) }));
    fireEvent.click(within(sheet).getByRole("button", { name: t("org.add.send") }));
    await waitFor(() =>
      expect(api.addDepartment).toHaveBeenCalledWith(1, {
        name: "Ventas",
        head: "Cobre",
        area: "operate",
        specialties: [{ name: "Tono comercial" }],
      }),
    );
  });

  it("says why a department could not be added, in the owner's words", async () => {
    const { ApiFailure } = await import("./api");
    api.addDepartment.mockRejectedValue(new ApiFailure(409, "exists", "name"));
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    fireEvent.click(screen.getByRole("button", { name: t("org.add") }));
    const sheet = container.querySelector("dialog")!;
    fireEvent.change(within(sheet).getByLabelText(t("org.add.name")), { target: { value: "Legal" } });
    fireEvent.change(within(sheet).getByLabelText(t("org.add.head")), { target: { value: "Otra" } });
    fireEvent.click(within(sheet).getByRole("button", { name: t("org.add.send") }));
    await waitFor(() => expect(sheet.textContent).toContain(t("org.err.exists")));
  });

  it("offers to remove only the project's own departments", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    expect(within(open(container, "art")).queryByRole("button", { name: t("org.delete") })).toBeNull();
    const page = open(container, "legal");
    fireEvent.click(within(page).getByRole("button", { name: t("org.delete") }));
    fireEvent.click(within(page).getByRole("button", { name: fmt("org.deleteConfirm", { name: "Legal" }) }));
    await waitFor(() => expect(api.deleteDepartment).toHaveBeenCalledWith(1, "legal"));
  });

  it("has a tab of the whole team for what the departments ask of each other", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    expect(api.getBoard).not.toHaveBeenCalled();
    fireEvent.click(row(container, "asks"));
    const section = container.querySelector("section.deptboard")!;
    expect(within(section as HTMLElement).getByRole("heading", { name: t("deptboard.title") })).toBeTruthy();
    await waitFor(() => expect(section.textContent).toContain(t("deptboard.empty")));
    expect(api.getBoard).toHaveBeenCalledWith(1);
  });

  it("shows the made-to-measure specialties below the house's, with their state, kind and links", async () => {
    const eng = list.departments.find((d) => d.key === "engineering")!;
    eng.specialties = [
      ...eng.specialties,
      { key: "rust-fmt", name: "Formato Rust", state: "temporary", kind: "starling", description: "Pone orden al código Rust.", decision_id: null, task_id: 12 },
      { key: "tono", name: "Tono de marca", state: "kept", kind: "song", description: "Cómo suena el producto.", decision_id: 34, task_id: 9 },
    ];
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const page = open(container, "engineering");
    const made = within(page).getByRole("region", { name: t("org.made") });
    // The house's chips are unchanged and the made ones are not among them.
    expect(page.querySelectorAll(".orgchart-specs > li")).toHaveLength(7);
    const items = [...made.querySelectorAll<HTMLElement>("details")];
    expect(items).toHaveLength(2);
    const [temp, kept] = items;
    expect(temp.querySelector("summary")?.textContent).toContain("Formato Rust");
    expect(temp.querySelector("summary")?.textContent).toContain(t("org.made.temporary"));
    expect(temp.querySelector("summary")?.textContent).not.toContain(t("org.made.song"));
    expect(temp.textContent).toContain("Pone orden al código Rust.");
    expect(temp.textContent).toContain(t("org.made.temporaryNote"));
    expect(within(temp).getByRole("link", { name: fmt("org.made.piece", { id: 12 }) }).getAttribute("href")).toBe("/p/1/board?task=12");
    expect(within(temp).queryByRole("link", { name: t("org.made.decision") })).toBeNull();
    expect(kept.querySelector("summary")?.textContent).toContain("Tono de marca");
    expect(kept.querySelector("summary")?.textContent).toContain(t("org.made.kept"));
    expect(kept.querySelector("summary")?.textContent).toContain(t("org.made.song"));
    expect(kept.textContent).toContain(t("org.made.keptNote"));
    expect(within(kept).getByRole("link", { name: fmt("org.made.piece", { id: 9 }) }).getAttribute("href")).toBe("/p/1/board?task=9");
    expect(within(kept).getByRole("link", { name: t("org.made.decision") }).getAttribute("href")).toBe("/p/1/decisions/34");
  });

  it("shows no made-to-measure group when a department has only the house's specialties", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const page = open(container, "engineering");
    expect(within(page).queryByRole("region", { name: t("org.made") })).toBeNull();
    expect(page.textContent).not.toContain(t("org.made"));
  });

  it("leaves out the house list, and says nothing is missing, when a department has only made-to-measure specialties", async () => {
    const made = { key: "nda", name: "Acuerdos de confidencialidad", state: "temporary", kind: "starling", description: "", decision_id: null, task_id: 5 } as const;
    list.departments = list.departments.map((d) => (d.key === "legal" ? { ...legal, specialties: [made] } : d));
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const page = open(container, "legal");
    expect(within(page).getByRole("region", { name: t("org.made") }).textContent).toContain("Acuerdos de confidencialidad");
    expect(page.querySelector(".orgchart-specs")).toBeNull();
    expect(page.textContent).not.toContain(t("org.noSpecialties"));
  });
});
