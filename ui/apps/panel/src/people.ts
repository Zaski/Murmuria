// Who is who in the panel: Trina, the roles that work on a task and the departments. Names, colours and marks are
// placeholders until the art is done; every view takes them from here so the art can replace them in one place.

import { useQuery } from "@tanstack/react-query";
import { api, type Department, type Specialty, type Task, type WorkOrder } from "./api";
import { tx } from "./i18n";

export type Role =
  | "lead"
  | "direction"
  | "head"
  | "specialist"
  | "starling"
  | "head_review"
  | "visto"
  | "integrator"
  | "lookout"
  | "coach"
  | "writer"
  | "improver"
  | "user"
  | "claude";

/**
 * The guides: each department's head has a name and a portrait (placeholders until the art is final). The
 * starlings that work under them stay anonymous.
 */
export const GUIDES = {
  trina: { name: "Trina", portrait: true },
  rumbo: { name: "Rumbo", portrait: true },
  diana: { name: "Diana", portrait: false },
  bit: { name: "Bit", portrait: true },
  paleta: { name: "Paleta", portrait: true },
  visto: { name: "Visto", portrait: true },
  vigia: { name: "Vigía", portrait: true },
  silbo: { name: "Silbo", portrait: true },
  tictac: { name: "Tictac", portrait: true },
} as const;
export type Guide = keyof typeof GUIDES;

/** Where a guide's portrait is served from, when there is one. */
export function portrait(g: Guide | undefined): string | null {
  return g && GUIDES[g].portrait ? `/guides/${g}.jpg` : null;
}

/** A role's colour (a hue for oklch), the mark shown in its avatar, and its guide when a department head plays it. */
export const ROLES: Record<Role, { hue: number; mark: string; guide?: Guide }> = {
  lead: { hue: 48, mark: "T", guide: "trina" },
  direction: { hue: 60, mark: "R", guide: "rumbo" },
  head: { hue: 170, mark: "J" },
  specialist: { hue: 215, mark: "E" },
  starling: { hue: 200, mark: "E" },
  head_review: { hue: 170, mark: "J" },
  visto: { hue: 120, mark: "V", guide: "visto" },
  integrator: { hue: 185, mark: "I" },
  lookout: { hue: 330, mark: "V", guide: "vigia" },
  coach: { hue: 80, mark: "S", guide: "silbo" },
  writer: { hue: 20, mark: "C" },
  improver: { hue: 80, mark: "M" },
  user: { hue: 265, mark: "" },
  claude: { hue: 35, mark: "" },
};

/** How a role looks. One this panel does not know yet (the core is newer than the page) gets a plain disc. */
export function roleLook(r: string): { hue: number; mark: string; guide?: Guide } {
  return ROLES[r as Role] ?? { hue: 220, mark: r.charAt(0).toUpperCase() };
}

/** The house's department colours; a project's own departments take a steady one from their key. */
export const DEPT_HUE: Record<string, number> = {
  service: 48,
  direction: 60,
  product: 20,
  engineering: 280,
  uiux: 200,
  research: 175,
  art: 0,
  audiovisual: 310,
  gamedesign: 100,
  content: 35,
  docs: 230,
  quality: 150,
  security: 330,
  improvement: 80,
  operations: 120,
  analytics: 255,
};

/** A department's colour: the house's own, or a steady one from a project department's key. */
export function deptHue(d: Pick<Department, "key"> | string): number {
  const key = typeof d === "string" ? d : d.key;
  return DEPT_HUE[key] ?? projectHue(key);
}

/** A department's name in the owner's language: the house's by key, a project's own as the owner wrote it. */
export function deptName(d: Pick<Department, "key" | "name" | "custom">): string {
  return d.custom ? d.name : tx(`dept.${d.key}`);
}

/** A department as the panel shows it: its head, then the department, as in «Paleta (Arte visual)». */
export function deptLabel(d: Pick<Department, "key" | "name" | "custom" | "head"> | null | undefined): string {
  return d ? `${d.head} (${deptName(d)})` : tx("dept.none");
}

/** A specialty's name in the owner's language: the house's by key; a project's own or a head's made-to-measure one as written. */
export function specialtyName(d: Pick<Department, "key" | "custom">, s: Pick<Specialty, "key" | "name" | "state">): string {
  return d.custom || s.state !== "permanent" ? s.name : tx(`spec.${d.key}.${s.key}`);
}

/** The project's departments with their state, refreshed when the core says they changed. */
export function useDepartments(project: number) {
  return useQuery({ queryKey: ["departments", project], queryFn: () => api.departments(project) });
}

export function roleName(r: string): string {
  // Vigía's own runs carry its name; it is the lookout's guide.
  if (r === "vigia") return tx("role.vigia");
  return r in ROLES ? tx(`role.${r}`) : r;
}

/** Who works on a task at each stage: the head writes the work orders, a starling does each one. */
export function stageRole(stage: string): Role | null {
  switch (stage) {
    case "ordering":
      return "head";
    case "visto":
      return "visto";
    case "preparing":
    case "building":
    case "fixing":
    case "reporting":
    case "committing":
      return "starling";
    case "checking":
    case "vigia":
      return "lookout";
    case "head_review":
      return "head_review";
    case "integrating":
      return "integrator";
    default:
      return null;
  }
}

/** Which switchable roles are on; a missing one counts as on. */
export type Switches = Partial<Record<"visto", boolean>>;

/** The roles that can be switched off: Visto, by its department (Quality). */
export function switches(departments?: Pick<Department, "key" | "active">[]): Switches {
  return { visto: departments?.find((d) => d.key === "quality")?.active !== false };
}

/**
 * Who a task goes through. A piece is its head's, who splits it into work orders. A report order is one starling's
 * reading, which its head and then Visto review unless it is small. A change order goes from its starling, unless it
 * is small (record 0003), through its head's review and Visto, and last to the lookout (Vigía) before its commit.
 * Visto works while Quality is on.
 */
export function lane(task: Pick<Task, "size"> & { order?: Pick<WorkOrder, "delivers"> | null }, on: Switches = {}): Role[] {
  if (!task.order) return ["head"];
  if (task.size === "small") return task.order.delivers === "report" ? ["starling"] : ["starling", "lookout"];
  const roles: Role[] = ["starling", "head_review"];
  if (on.visto !== false) roles.push("visto");
  if (task.order.delivers !== "report") roles.push("lookout");
  return roles;
}

export function hueStyle(hue: number | null): React.CSSProperties {
  return hue === null ? {} : ({ "--hue": hue } as React.CSSProperties);
}

/** A steady colour for a project, from its name: the same project always gets the same mark. */
export function projectHue(name: string): number {
  let h = 0;
  for (const c of name) h = (h * 31 + c.codePointAt(0)!) % 360;
  return h;
}

/** A project's mark: its initials, at most two. */
export function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  const two = words.length > 1 ? words[0][0] + words[1][0] : (words[0] ?? "?").slice(0, 2);
  return two.toUpperCase();
}
