import { describe, expect, it } from "vitest";
import { modelName } from "./Board";
import { deptHue, deptLabel, lane, specialtyName, stageRole, switches } from "./people";
import { tx } from "./i18n";

const order = (delivers: "change" | "report") => ({ delivers });

describe("lane", () => {
  it("shows a piece as its head's, who splits it into work orders", () => {
    expect(lane({ size: "normal", order: null })).toEqual(["head"]);
    expect(lane({ size: "normal" })).toEqual(["head"]);
  });
  it("runs a change order from its starling through the lookout, the reviewer and the final reviewer", () => {
    expect(lane({ size: "normal", order: order("change") })).toEqual(["starling", "lookout", "reviewer", "final_reviewer"]);
  });
  it("leaves out the final reviewer when its department is off", () => {
    const off = switches([
      { key: "quality", active: false },
      { key: "engineering", active: true },
    ]);
    expect(lane({ size: "large", order: order("change") }, off)).toEqual(["starling", "lookout", "reviewer"]);
    expect(lane({ size: "normal", order: order("change") }, { final_reviewer: false })).toEqual(["starling", "lookout", "reviewer"]);
    expect(switches([{ key: "quality", active: true }])).toEqual({ final_reviewer: true });
    expect(switches([])).toEqual({ final_reviewer: true });
  });
  it("sends small orders straight from the starling to the lookout, whatever the switches", () => {
    expect(lane({ size: "small", order: order("change") }, switches([]))).toEqual(["starling", "lookout"]);
  });
  it("gives a report order only its starling, for it changes nothing to look at", () => {
    expect(lane({ size: "normal", order: order("report") })).toEqual(["starling"]);
  });
  it("knows who works at each stage", () => {
    expect(stageRole("ordering")).toBe("head");
    expect(stageRole("building")).toBe("starling");
    expect(stageRole("reporting")).toBe("starling");
    expect(stageRole("checking")).toBe("lookout");
    expect(stageRole("reviewing")).toBe("reviewer");
    expect(stageRole("final_review")).toBe("final_reviewer");
    expect(stageRole("integrating")).toBe("integrator");
    expect(stageRole("ordered")).toBeNull();
    for (const gone of ["briefing", "planning", "reviewing_product"]) expect(stageRole(gone)).toBeNull();
  });
});

describe("departments", () => {
  it("are named after their head, in the owner's language", () => {
    const art = { key: "art", name: "Visual art", head: "Paleta", custom: false };
    expect(deptLabel(art)).toBe(`Paleta (${tx("dept.art")})`);
    expect(tx("dept.art")).not.toBe("dept.art");
    expect(deptLabel({ key: "legal", name: "Legal", head: "Ley", custom: true })).toBe("Ley (Legal)");
    expect(deptLabel(null)).toBe(tx("dept.none"));
    const brand = specialtyName(art, { key: "brand", name: "Brand and corporate image", kind: "starling" });
    expect(brand).toBe(tx("spec.art.brand"));
    expect(brand).not.toBe("spec.art.brand");
    expect(specialtyName({ key: "legal", custom: true }, { key: "x", name: "Contratos", kind: "song" })).toBe("Contratos");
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
