import { describe, expect, it } from "vitest";
import { modelName } from "./registry";
import { deptHue, deptLabel, lane, specialtyName, stageRole, switches } from "./people";
import { tx } from "./i18n";

const order = (delivers: "change" | "report") => ({ delivers });

describe("lane", () => {
  it("shows a piece as its head's, who splits it into work orders", () => {
    expect(lane({ size: "normal", order: null })).toEqual(["head"]);
    expect(lane({ size: "normal" })).toEqual(["head"]);
  });
  it("runs a change order from its starling through its head's review and Visto, and the lookout last", () => {
    expect(lane({ size: "normal", order: order("change") })).toEqual(["starling", "head_review", "visto", "lookout"]);
  });
  it("leaves out Visto when its department is off", () => {
    const off = switches([
      { key: "quality", active: false },
      { key: "engineering", active: true },
    ]);
    expect(lane({ size: "large", order: order("change") }, off)).toEqual(["starling", "head_review", "lookout"]);
    expect(lane({ size: "normal", order: order("change") }, { visto: false })).toEqual(["starling", "head_review", "lookout"]);
    expect(lane({ size: "normal", order: order("report") }, off)).toEqual(["starling", "head_review"]);
    expect(switches([{ key: "quality", active: true }])).toEqual({ visto: true });
    expect(switches([])).toEqual({ visto: true });
  });
  it("sends small orders straight from the starling to the lookout, whatever the switches", () => {
    expect(lane({ size: "small", order: order("change") }, switches([]))).toEqual(["starling", "lookout"]);
  });
  it("has a report order written by its starling and reviewed by its head and Visto, unless it is small", () => {
    expect(lane({ size: "normal", order: order("report") })).toEqual(["starling", "head_review", "visto"]);
    expect(lane({ size: "small", order: order("report") })).toEqual(["starling"]);
  });
  it("knows who works at each stage", () => {
    expect(stageRole("ordering")).toBe("head");
    expect(stageRole("building")).toBe("starling");
    expect(stageRole("reporting")).toBe("starling");
    expect(stageRole("checking")).toBe("lookout");
    expect(stageRole("vigia")).toBe("lookout");
    expect(stageRole("head_review")).toBe("head_review");
    expect(stageRole("visto")).toBe("visto");
    expect(stageRole("integrating")).toBe("integrator");
    expect(stageRole("ordered")).toBeNull();
    for (const gone of ["briefing", "planning", "reviewing_product", "reviewing", "final_review"]) expect(stageRole(gone)).toBeNull();
  });
});

describe("departments", () => {
  it("are named after their head, in the owner's language", () => {
    const art = { key: "art", name: "Visual art", head: "Paleta", custom: false };
    expect(deptLabel(art)).toBe(`Paleta (${tx("dept.art")})`);
    expect(tx("dept.art")).not.toBe("dept.art");
    expect(deptLabel({ key: "legal", name: "Legal", head: "Ley", custom: true })).toBe("Ley (Legal)");
    expect(deptLabel(null)).toBe(tx("dept.none"));
    const base = { state: "permanent", kind: "starling", description: "", decision_id: null, task_id: null } as const;
    const brand = specialtyName(art, { ...base, key: "brand", name: "Brand and corporate image" });
    expect(brand).toBe(tx("spec.art.brand"));
    expect(brand).not.toBe("spec.art.brand");
    expect(specialtyName({ key: "legal", custom: true }, { ...base, key: "x", name: "Contratos" })).toBe("Contratos");
  });
  it("have a steady colour, the house's own or one from the key", () => {
    expect(deptHue("art")).toBe(0);
    expect(deptHue({ key: "legal" })).toBe(deptHue("legal"));
  });
});

describe("model names", () => {
  it("reads as people say them", () => {
    expect(modelName("claude-sonnet-5-5")).toBe("Sonnet 5.5");
    expect(modelName("claude-opus-5-5")).toBe("Opus 5.5");
    expect(modelName("opus")).toBe("Opus");
    expect(modelName("gpt-4o-mini")).toBe("gpt-4o-mini");
  });
});
