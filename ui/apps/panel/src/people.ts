// Who is who in the panel: Trina, the roles that work on a task and the departments. Names, colours and marks are
// placeholders until the art is done; every view takes them from here so the art can replace them in one place.

import { type Task } from "./api";
import { tx } from "./i18n";

export type Role =
  | "lead"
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

export const DEPARTMENTS = [
  "direction",
  "product",
  "architecture",
  "frontend",
  "backend",
  "data",
  "security",
  "quality",
  "operations",
  "art",
] as const;
export type Department = (typeof DEPARTMENTS)[number];

const DEPT_HUE: Record<Department, number> = {
  direction: 48,
  product: 20,
  architecture: 280,
  frontend: 200,
  backend: 235,
  data: 175,
  security: 330,
  quality: 150,
  operations: 100,
  art: 0,
};

/** The guide at the head of each department. */
export const DEPT_GUIDE: Record<Department, Guide> = {
  direction: "rumbo",
  product: "diana",
  architecture: "bit",
  frontend: "bit",
  backend: "bit",
  data: "bit",
  security: "vigia",
  quality: "visto",
  operations: "tictac",
  art: "paleta",
};

export function deptHue(d: string): number | null {
  return (DEPT_HUE as Record<string, number>)[d] ?? null;
}

/** A department as the panel shows it: its guide, then the department, as in "Paleta (Art)". */
export function deptName(d: string): string {
  if (!d) return tx("dept.none");
  const g = (DEPT_GUIDE as Record<string, Guide>)[d];
  return g ? `${GUIDES[g].name} (${tx(`dept.${d}`)})` : tx(`dept.${d}`);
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

/** Which switchable roles are on (settings `<role>.enabled`); a missing one counts as on. */
export type Switches = Partial<Record<"product_head" | "architect" | "briefer" | "final_reviewer", boolean>>;

/** The roles that can be switched off, read from the effective settings. */
export function switches(settings: { key: string; value: unknown }[] | undefined): Switches {
  const on = (r: string) => settings?.find((s) => s.key === `${r}.enabled`)?.value !== false;
  return {
    product_head: on("product_head"),
    architect: on("architect"),
    briefer: on("briefer"),
    final_reviewer: on("final_reviewer"),
  };
}

/**
 * The path a task follows: small ones skip the architect, the briefer and both reviews (record 0003). The product
 * head sees every task that is not small, and every product task even when small.
 */
export function lane(task: Pick<Task, "size"> & { domain?: string }, on: Switches = {}): Role[] {
  const product = on.product_head !== false && (task.size !== "small" || task.domain === "product");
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
