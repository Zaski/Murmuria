import { describe, expect, it } from "vitest";
import { capText, parseCap } from "./caps";

describe("usage caps", () => {
  it("reads a task's pause reason and a notice the same way", () => {
    const at = Date.now() + 3_600_000;
    expect(parseCap(`cap|weekly|83|60|${at}`)).toEqual({ window: "weekly", used: 83, cap: 60, resumesAt: at });
    expect(parseCap("task_cap|five_hour|50|50|0")).toEqual({ window: "five_hour", used: 50, cap: 50, resumesAt: null });
  });
  it("ignores other reasons and broken ones", () => {
    expect(parseCap("limit")).toBeNull();
    expect(parseCap("")).toBeNull();
    expect(parseCap("cap|weekly|x|60|0")).toBeNull();
  });
  it("says the window, the usage and the cap", () => {
    const text = capText({ window: "weekly", used: 83, cap: 60, resumesAt: null });
    expect(text).toMatch(/83/);
    expect(text).toMatch(/60/);
  });
});
