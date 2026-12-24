import { cleanup, render, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { Department, Lesson, WorkOrder } from "./api";
import { brain, lessonGroups, OrderSheet, songName } from "./Board";
import { count, fmt, t, tx } from "./i18n";

afterEach(cleanup);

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
