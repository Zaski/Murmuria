import { describe, expect, it } from "vitest";
import { lane, stageRole, switches } from "./people";

describe("lane", () => {
  it("runs every role in order for a task that is not small", () => {
    expect(lane({ size: "normal" })).toEqual(["architect", "briefer", "builder", "lookout", "reviewer", "final_reviewer"]);
  });
  it("leaves out the roles that are switched off", () => {
    const off = switches([
      { key: "architect.enabled", value: false },
      { key: "briefer.enabled", value: true },
      { key: "final_reviewer.enabled", value: false },
    ]);
    expect(lane({ size: "large" }, off)).toEqual(["briefer", "builder", "lookout", "reviewer"]);
    expect(lane({ size: "normal" }, { briefer: false })).toEqual([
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
  it("knows who works at the new stages", () => {
    expect(stageRole("briefing")).toBe("briefer");
    expect(stageRole("final_review")).toBe("final_reviewer");
  });
});
