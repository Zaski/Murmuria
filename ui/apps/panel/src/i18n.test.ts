import { describe, expect, it } from "vitest";
import { ago, t, tx } from "./i18n";
import { ROLES } from "./people";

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
  it("has texts for every role, and for the briefer's, final reviewer's and coach's stages and settings", () => {
    for (const r of Object.keys(ROLES)) expect(tx(`role.${r}`)).not.toBe(`role.${r}`);
    for (const k of [
      "stage.briefing",
      "stage.final_review",
      "task.brief",
      "task.unreviewed",
      "lessons.title",
      "settings.briefer.enabled",
      "settings.briefer.model",
      "settings.final_reviewer.enabled",
      "settings.final_reviewer.model",
      "settings.coach.enabled",
      "settings.coach.model",
    ]) {
      expect(tx(k)).not.toBe(k);
    }
  });
});
