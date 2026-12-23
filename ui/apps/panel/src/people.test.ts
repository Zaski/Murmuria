import { describe, expect, it } from "vitest";
import { modelName } from "./Board";
import { lane, stageRole, switches } from "./people";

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
    const off = switches([
      { key: "architect.enabled", value: false },
      { key: "briefer.enabled", value: true },
      { key: "final_reviewer.enabled", value: false },
      { key: "product_head.enabled", value: false },
    ]);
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
    expect(lane({ size: "small", domain: "product" })).toEqual(["product_head", "builder", "lookout"]);
    expect(lane({ size: "small", domain: "product" }, { product_head: false })).toEqual(["builder", "lookout"]);
  });
  it("knows who works at the new stages", () => {
    expect(stageRole("briefing")).toBe("briefer");
    expect(stageRole("reviewing_product")).toBe("product_head");
    expect(stageRole("final_review")).toBe("final_reviewer");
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
