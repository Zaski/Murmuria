import { describe, expect, it } from "vitest";
import { isTab } from "./Project";

describe("the tab an address names", () => {
  it("is one of the project's, or none", () => {
    for (const tab of ["today", "chat", "decisions", "board", "backlog", "team", "docs", "usage", "settings"]) expect(isTab(tab)).toBe(true);
    for (const gone of ["tasks", "trina", "", "toString"]) expect(isTab(gone)).toBe(false);
  });
});
