// Who is who in the panel: Trina, the roles that work on a task and the departments. Names, colours and marks are
// placeholders until the art is done; every view takes them from here so the art can replace them in one place.

import { type Task } from "./api";
import { tx } from "./i18n";

export type Role = "lead" | "architect" | "builder" | "reviewer" | "lookout" | "user";

/** A role's colour (a hue for oklch) and the mark shown in its avatar. */
export const ROLES: Record<Role, { hue: number; mark: string }> = {
  lead: { hue: 48, mark: "T" },
  architect: { hue: 280, mark: "A" },
  builder: { hue: 200, mark: "C" },
  reviewer: { hue: 150, mark: "R" },
  lookout: { hue: 330, mark: "V" },
  user: { hue: 265, mark: "" },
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

export function deptHue(d: string): number | null {
  return (DEPT_HUE as Record<string, number>)[d] ?? null;
}

export function deptName(d: string): string {
  return d ? tx(`dept.${d}`) : tx("dept.none");
}

export function roleName(r: string): string {
  return r in ROLES ? tx(`role.${r}`) : r;
}

/** Who works on a task at each stage. */
export function stageRole(stage: string): Role | null {
  switch (stage) {
    case "planning":
      return "architect";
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

/** The path a task follows: small ones skip the architect and the reviewer (record 0003). */
export function lane(task: Pick<Task, "size">, architect: boolean): Role[] {
  if (task.size === "small") return ["builder", "lookout"];
  return architect ? ["architect", "builder", "lookout", "reviewer"] : ["builder", "lookout", "reviewer"];
}

export function hueStyle(hue: number | null): React.CSSProperties {
  return hue === null ? {} : ({ "--hue": hue } as React.CSSProperties);
}
