import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Department, DepartmentList } from "./api";
import { fmt, t, tx } from "./i18n";

const { api } = vi.hoisted(() => ({
  api: { departments: vi.fn(), setDepartment: vi.fn(), addDepartment: vi.fn(), deleteDepartment: vi.fn(), getBoard: vi.fn() },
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

import { Team } from "./Team";

/** The house's organisation as the core seeds it: key, area, head, portrait, activation, specialties. */
const SEED: [string, Department["area"], string, string, Department["activation"], [string, Department["specialties"][0]["kind"]][]][] = [
  ["service", "coordinate", "Trina", "trina", "always", [["intake", "starling"], ["presentation", "starling"], ["translation", "starling"]]],
  ["direction", "coordinate", "Rumbo", "rumbo", "always", [["classification", "starling"], ["planning", "starling"], ["usage_allocation", "starling"]]],
  ["product", "create", "Diana", "", "on_demand", [["vision", "starling"], ["priorities", "starling"], ["acceptance", "starling"], ["ux", "starling"]]],
  [
    "engineering",
    "create",
    "Bit",
    "bit",
    "on_demand",
    [
      ["architecture", "starling"],
      ["networking", "starling"],
      ["frontend", "starling"],
      ["backend", "starling"],
      ["data", "starling"],
      ["implementation", "starling"],
      ["optimisation", "both"],
      ["clean_code", "song"],
    ],
  ],
  ["uiux", "create", "Clic", "clic", "on_demand", [["flows", "starling"], ["usability", "starling"], ["accessibility", "song"]]],
  ["research", "create", "Lupe", "lupe", "on_demand", [["web", "starling"], ["comparisons", "starling"], ["state_of_the_art", "starling"], ["scraping", "starling"]]],
  ["art", "create", "Paleta", "paleta", "on_demand", [["illustration", "starling"], ["iconography", "starling"], ["brand", "starling"], ["modeling_3d", "starling"]]],
  ["audiovisual", "create", "Toma", "", "on_demand", [["video_editing", "starling"], ["audio_voice", "starling"], ["animation", "starling"]]],
  ["gamedesign", "create", "Dado", "dado", "on_demand", [["mechanics", "starling"], ["levels", "starling"], ["balance", "starling"]]],
  ["content", "create", "Pluma", "pluma", "on_demand", [["writing", "starling"], ["translation", "starling"], ["marketing", "starling"]]],
  ["docs", "create", "Folio", "folio", "per_project", [["for_agents", "starling"], ["technical", "starling"], ["for_people", "starling"]]],
  ["quality", "care", "Visto", "visto", "per_project", [["tests", "starling"], ["fresh_eyes", "starling"], ["chorus_lenses", "starling"]]],
  ["security", "care", "Vigía", "vigia", "exposed", [["secrets", "starling"], ["licences", "starling"], ["privacy", "starling"], ["vetoes", "starling"]]],
  ["improvement", "care", "Silbo", "silbo", "per_project", [["retrospective", "starling"], ["rules", "starling"], ["model_routes", "starling"], ["new_songs", "starling"]]],
  ["operations", "operate", "Tictac", "tictac", "scheduled", [["deployment", "starling"], ["scheduled_tasks", "starling"], ["backups", "starling"], ["monitoring", "starling"]]],
  ["analytics", "operate", "Cifra", "cifra", "per_project", [["usage_costs", "starling"], ["metrics", "starling"], ["experiments", "starling"], ["dashboards", "starling"], ["context_read", "starling"]]],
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
    specialties: specs.map(([k, kind]) => ({ key: k, name: k, kind })),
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
  specialties: [{ key: "contratos", name: "Contratos", kind: "starling" }],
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

const rows = (c: HTMLElement) => [...c.querySelectorAll<HTMLElement>("li.orgchart-dept")].map((r) => r.dataset.dept);
const row = (c: HTMLElement, key: string) => c.querySelector<HTMLElement>(`li.orgchart-dept[data-dept="${key}"]`)!;
const label = (d: Department) => `${d.head} (${d.custom ? d.name : tx(`dept.${d.key}`)})`;

beforeEach(() => {
  const all = house();
  // The owner switched Quality off over Rumbo's wish to keep it.
  const quality = all.find((d) => d.key === "quality")!;
  Object.assign(quality, { active: false, source: "owner", owner: false, rumbo: true, changed_at: Date.now() - 60_000 });
  list = { exposed: false, request: 0, departments: [...all.slice(0, 14), legal, ...all.slice(14)] };
  api.departments.mockImplementation(async () => list);
  api.getBoard.mockResolvedValue({ posts: [] });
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
  it("draws the house's departments by area, in order, named after their heads", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const areas = [...container.querySelectorAll("section.card h3")].map((h) => h.textContent);
    expect(areas).toEqual(["coordinate", "create", "care", "operate"].map((a) => tx(`area.${a}`)));
    expect(rows(container)).toEqual([...SEED.slice(0, 14).map((s) => s[0]), "legal", ...SEED.slice(14).map((s) => s[0])]);
    for (const d of list.departments) {
      const open = within(row(container, d.key)).getByRole("button", { name: fmt("org.open", { name: label(d) }) });
      expect(open.textContent).toContain(d.head);
    }
    expect(tx("dept.art")).not.toBe("dept.art");
    expect(row(container, "art").textContent).toContain(`Paleta (${tx("dept.art")})`);
    expect(container.querySelector(".orgchart-foot")?.textContent).toContain(t("org.starlings"));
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
      const face = row(container, key).querySelector(".orgchart-face")!;
      expect(face.querySelector("img")).toBeNull();
      expect(face.textContent).toBe(initial);
    }
  });

  it("has no switch on the departments that always work, and a switch on the rest", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    for (const key of ["service", "direction"]) {
      expect(row(container, key).querySelector("input[type=checkbox]")).toBeNull();
      expect(row(container, key).textContent).toContain(t("org.always"));
    }
    expect(row(container, "art").querySelector("input[type=checkbox]")).not.toBeNull();
  });

  it("switches a department off for the project without moving any row", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const before = rows(container);
    const art = list.departments.find((d) => d.key === "art")!;
    const sw = screen.getByRole("checkbox", { name: fmt("org.switch", { name: label(art) }) });
    expect((sw as HTMLInputElement).checked).toBe(true);
    fireEvent.click(sw);
    await waitFor(() => expect(api.setDepartment).toHaveBeenCalledWith(1, "art", false));
    expect(rows(container)).toEqual(before);
    // The switch does not open the row.
    expect(within(row(container, "art")).getByRole("button", { name: fmt("org.open", { name: label(art) }) })).toHaveProperty(
      "ariaExpanded",
      "false",
    );
  });

  it("opens a row to show its specialties, songs marked", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    for (const key of ["engineering", "uiux"]) {
      const d = list.departments.find((x) => x.key === key)!;
      fireEvent.click(within(row(container, key)).getByRole("button", { name: fmt("org.open", { name: label(d) }) }));
    }
    const kinds = (key: string) =>
      Object.fromEntries(
        [...row(container, key).querySelectorAll<HTMLElement>(".orgchart-specs .chip")].map((c) => [
          c.textContent?.replace(/\s+/g, " ").trim().split(" ")[0],
          c.dataset.kind,
        ]),
      );
    const eng = row(container, "engineering");
    expect(eng.querySelectorAll(".orgchart-specs .chip")).toHaveLength(8);
    expect(eng.querySelector('.chip[data-kind="song"]')?.textContent).toContain(tx("spec.engineering.clean_code"));
    expect(eng.querySelector('.chip[data-kind="both"]')?.textContent).toContain(tx("spec.engineering.optimisation"));
    expect(eng.querySelectorAll('.chip[data-kind="song"] svg, .chip[data-kind="both"] svg')).toHaveLength(2);
    expect(row(container, "uiux").querySelector('.chip[data-kind="song"]')?.textContent).toContain(tx("spec.uiux.accessibility"));
    expect(Object.values(kinds("uiux"))).toEqual(["starling", "starling", "song"]);
  });

  it("gives a department the owner switched back to Rumbo", async () => {
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const quality = list.departments.find((d) => d.key === "quality")!;
    fireEvent.click(within(row(container, "quality")).getByRole("button", { name: fmt("org.open", { name: label(quality) }) }));
    expect(row(container, "quality").textContent).toContain(t("org.rumboWas.on"));
    fireEvent.click(within(row(container, "quality")).getByRole("button", { name: t("org.letRumbo") }));
    await waitFor(() => expect(api.setDepartment).toHaveBeenCalledWith(1, "quality", null));
    // A department nobody chose has nothing to hand back.
    const docs = list.departments.find((d) => d.key === "docs")!;
    fireEvent.click(within(row(container, "docs")).getByRole("button", { name: fmt("org.open", { name: label(docs) }) }));
    expect(within(row(container, "docs")).queryByRole("button", { name: t("org.letRumbo") })).toBeNull();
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
    fireEvent.click(within(sheet).getAllByLabelText(t("org.add.song"))[1]);
    fireEvent.click(within(sheet).getByRole("button", { name: fmt("org.add.remove", { n: 1 }) }));
    fireEvent.click(within(sheet).getByRole("button", { name: t("org.add.send") }));
    await waitFor(() =>
      expect(api.addDepartment).toHaveBeenCalledWith(1, {
        name: "Ventas",
        head: "Cobre",
        area: "operate",
        specialties: [{ name: "Tono comercial", kind: "song" }],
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
    for (const d of [legal, list.departments.find((x) => x.key === "art")!]) {
      fireEvent.click(within(row(container, d.key)).getByRole("button", { name: fmt("org.open", { name: label(d) }) }));
    }
    expect(within(row(container, "art")).queryByRole("button", { name: t("org.delete") })).toBeNull();
    fireEvent.click(within(row(container, "legal")).getByRole("button", { name: t("org.delete") }));
    fireEvent.click(within(row(container, "legal")).getByRole("button", { name: fmt("org.deleteConfirm", { name: "Legal" }) }));
    await waitFor(() => expect(api.deleteDepartment).toHaveBeenCalledWith(1, "legal"));
  });

  it("shows what the departments ask of each other below the org chart", async () => {
    api.getBoard.mockResolvedValue({ posts: [] });
    const { container } = show();
    await waitFor(() => expect(rows(container)).toHaveLength(17));
    const section = container.querySelector("section.deptboard")!;
    expect(within(section as HTMLElement).getByRole("heading", { name: t("deptboard.title") })).toBeTruthy();
    await waitFor(() => expect(section.textContent).toContain(t("deptboard.empty")));
    expect(api.getBoard).toHaveBeenCalledWith(1);
    // It comes after the last area, and the areas' count is not changed by it.
    expect(container.querySelectorAll("section.card h3")).toHaveLength(4);
    expect(section.compareDocumentPosition(container.querySelector(".orgchart-foot")!) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
  });
});
