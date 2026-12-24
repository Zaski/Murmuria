import { describe, expect, it } from "vitest";
import { brief } from "./Objective";

describe("a task's objective on its card", () => {
  it("is shown whole when it is short", () => {
    expect(brief("Show the prices.")).toEqual({ short: "Show the prices.", more: false });
  });
  it("leaves what Project direction told the department behind the disclosure", () => {
    const text = "Show the prices.\n\nFrom Project direction (R-3, engineering):\nAssignment: everything else";
    expect(brief(text)).toEqual({ short: "Show the prices.", more: true });
  });
  it("ends at a sentence, or at a word when there is none", () => {
    const sentences = brief(`${"One sentence of some length here. ".repeat(20)}`);
    expect(sentences.more).toBe(true);
    expect(sentences.short.endsWith("here.")).toBe(true);
    expect(sentences.short.length).toBeLessThanOrEqual(240);
    const words = brief("word ".repeat(100));
    expect(words.short.endsWith("word…")).toBe(true);
  });
});
