import { describe, expect, it } from "vitest";
import { modelName } from "./Board";
import { deptHue, deptLabel, lane, specialtyName, stageRole, switches } from "./people";
import { tx } from "./i18n";

describe("lane", () => {
  it("runs every role in order for a task that is not small", () => {
    expect(lane({ size: "normal" })).toEqual([
      "product_head",
      "architect",
      "briefer",
      "builder",
      "lookout",
      "reviewer",
      "final_reviewer",
    ]);
  });
  it("leaves out the roles that are switched off", () => {
    // The architect and the briefer by their settings; the product head and the final review by their departments.
    const off = switches(
      [
        { key: "architect.enabled", value: false },
        { key: "briefer.enabled", value: true },
      ],
      [
        { key: "product", active: false },
        { key: "quality", active: false },
        { key: "engineering", active: true },
      ],
    );
    expect(lane({ size: "large" }, off)).toEqual(["briefer", "builder", "lookout", "reviewer"]);
    expect(lane({ size: "normal" }, { briefer: false })).toEqual([
      "product_head",
      "architect",
      "builder",
      "lookout",
      "reviewer",
      "final_reviewer",
    ]);
  });
  it("sends small tasks straight to the builder, whatever the switches", () => {
    expect(lane({ size: "small" }, switches([]))).toEqual(["builder", "lookout"]);
  });
  it("sends a small product task past the product head first", () => {
    expect(lane({ size: "small", department: "product" })).toEqual(["product_head", "builder", "lookout"]);
    expect(lane({ size: "small", department: "product" }, { product_head: false })).toEqual(["builder", "lookout"]);
  });
  it("knows who works at the new stages", () => {
    expect(stageRole("briefing")).toBe("briefer");
    expect(stageRole("reviewing_product")).toBe("product_head");
    expect(stageRole("final_review")).toBe("final_reviewer");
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
