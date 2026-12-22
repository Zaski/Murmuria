import { describe, expect, it } from "vitest";
import { ago, t, tx } from "./i18n";

describe("i18n", () => {
  it("says now for the last seconds and a relative time within the week", () => {
    expect(ago(Date.now())).toBe(t("time.now"));
    expect(ago(Date.now() - 5 * 60_000)).toMatch(/5/);
  });
  it("switches to a date after a week", () => {
    expect(ago(Date.now() - 9 * 86_400_000)).not.toMatch(/hace|ago/);
  });
  it("has texts for the architect's stage, plan and settings", () => {
    for (const k of ["stage.planning", "task.plan", "settings.architect.enabled", "settings.architect.model"]) {
      expect(tx(k)).not.toBe(k);
    }
  });
});
