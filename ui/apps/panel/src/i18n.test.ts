import { describe, expect, it } from "vitest";
import { ago, t } from "./i18n";

describe("i18n", () => {
  it("says now for the last seconds and a relative time within the week", () => {
    expect(ago(Date.now())).toBe(t("time.now"));
    expect(ago(Date.now() - 5 * 60_000)).toMatch(/5/);
  });
  it("switches to a date after a week", () => {
    expect(ago(Date.now() - 9 * 86_400_000)).not.toMatch(/hace|ago/);
  });
});
