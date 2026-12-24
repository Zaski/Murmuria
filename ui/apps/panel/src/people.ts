// Who is who in the panel: Trina, the roles that work on a task and the departments. Names, colours and marks are
// placeholders until the art is done; every view takes them from here so the art can replace them in one place.

import { useQuery } from "@tanstack/react-query";
import { api, type Department, type Specialty, type Task } from "./api";
import { tx } from "./i18n";

export type Role =
  | "lead"
  | "direction"
  | "head"
  | "specialist"
  | "product_head"
  | "architect"
  | "briefer"
  | "builder"
  | "reviewer"
  | "final_reviewer"
  | "lookout"
  | "coach"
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
  product_head: { hue: 20, mark: "D", guide: "diana" },
  architect: { hue: 280, mark: "B", guide: "bit" },
  briefer: { hue: 240, mark: "E" },
  builder: { hue: 200, mark: "C" },
  reviewer: { hue: 150, mark: "R" },
  final_reviewer: { hue: 120, mark: "V", guide: "visto" },
  lookout: { hue: 330, mark: "V", guide: "vigia" },
  coach: { hue: 80, mark: "S", guide: "silbo" },
  user: { hue: 265, mark: "" },
  claude: { hue: 35, mark: "" },
};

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

/** A specialty's name in the owner's language: the house's by key, a project's own as written. */
export function specialtyName(d: Pick<Department, "key" | "custom">, s: Specialty): string {
  return d.custom ? s.name : tx(`spec.${d.key}.${s.key}`);
}

/** The project's departments with their state, refreshed when the core says they changed. */
export function useDepartments(project: number) {
  return useQuery({ queryKey: ["departments", project], queryFn: () => api.departments(project) });
}

export function roleName(r: string): string {
  return r in ROLES ? tx(`role.${r}`) : r;
}

/** Who works on a task at each stage. */
export function stageRole(stage: string): Role | null {
  switch (stage) {
    case "reviewing_product":
      return "product_head";
    case "planning":
      return "architect";
    case "briefing":
      return "briefer";
    case "final_review":
      return "final_reviewer";
    case "preparing":
    case "building":
    case "fixing":
    case "committing":
      return "builder";
    case "checking":
      return "lookout";
    case "reviewing":
      return "reviewer";
    default:
      return null;
  }
}

/** Which switchable roles are on; a missing one counts as on. */
export type Switches = Partial<Record<"product_head" | "architect" | "briefer" | "final_reviewer", boolean>>;

/**
 * The roles that can be switched off: the architect and the briefer by their settings (`<role>.enabled`), the
 * product head and the final reviewer by their departments (Product and Quality).
 */
export function switches(
  settings: { key: string; value: unknown }[] | undefined,
  departments?: Pick<Department, "key" | "active">[],
): Switches {
  const on = (r: string) => settings?.find((s) => s.key === `${r}.enabled`)?.value !== false;
  const dept = (k: string) => departments?.find((d) => d.key === k)?.active !== false;
  return {
    product_head: dept("product"),
    architect: on("architect"),
    briefer: on("briefer"),
    final_reviewer: dept("quality"),
  };
}

/**
 * The path a task follows: small ones skip the architect, the briefer and both reviews (record 0003). The product
 * head sees every task that is not small, and every product task even when small.
 */
export function lane(task: Pick<Task, "size"> & { department?: string }, on: Switches = {}): Role[] {
  const product = on.product_head !== false && (task.size !== "small" || task.department === "product");
  if (task.size === "small") return product ? ["product_head", "builder", "lookout"] : ["builder", "lookout"];
  const roles: Role[] = product ? ["product_head"] : [];
  if (on.architect !== false) roles.push("architect");
  if (on.briefer !== false) roles.push("briefer");
  roles.push("builder", "lookout", "reviewer");
  if (on.final_reviewer !== false) roles.push("final_reviewer");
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
