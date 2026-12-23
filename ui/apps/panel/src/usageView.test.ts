import { describe, expect, it } from "vitest";
import type { UsageSummary, UsageTotals } from "./api";
import { fmt, t } from "./i18n";
import { hasUsage, meter, rangeFrom, shares, showCost, usageError } from "./usageView";

const zero: UsageTotals = { runs: 0, tokens_in: 0, tokens_out: 0, tokens_cache: 0, cost_usd: 0, duration_ms: 0 };

describe("the usage view's sums", () => {
  it("starts each range that far back, and all of it has no start", () => {
    const now = 1_000_000_000_000;
    expect(rangeFrom("day", now)).toBe(now - 86_400_000);
    expect(rangeFrom("week", now)).toBe(now - 7 * 86_400_000);
    expect(rangeFrom("month", now)).toBe(now - 30 * 86_400_000);
    expect(rangeFrom("all", now)).toBeUndefined();
  });

  it("keeps a meter within 0 to 100, tones it near and past the cap, and measures nothing without a budget", () => {
    expect(meter(40, 80)).toEqual({ measured: true, width: 40, cap: 80, tone: "" });
    expect(meter(70, 80).tone).toBe("warn");
    expect(meter(130, 80)).toEqual({ measured: true, width: 100, cap: 80, tone: "bad" });
    expect(meter(null, 80)).toEqual({ measured: false, width: 0, cap: 80, tone: "" });
  });

  it("draws each row's bar against the costliest one", () => {
    expect(shares([{ cost_usd: 2 }, { cost_usd: 1 }, { cost_usd: 0 }])).toEqual([100, 50, 0]);
    expect(shares([{ cost_usd: 0 }])).toEqual([0]);
    expect(shares([])).toEqual([]);
  });

  it("is empty only when nothing ran", () => {
    const s = (runs: number): UsageSummary => ({ from: null, to: null, totals: { ...zero, runs }, by_role: [], by_task: [] });
    expect(hasUsage(undefined)).toBe(false);
    expect(hasUsage(s(0))).toBe(false);
    expect(hasUsage(s(2))).toBe(true);
  });

  it("shows a card's cost only when it is above zero, whatever ran", () => {
    expect(showCost({ usage: zero })).toBe(false);
    expect(showCost({ usage: { ...zero, runs: 3, tokens_in: 900 } })).toBe(false);
    expect(showCost({ usage: { ...zero, runs: 3, cost_usd: 0.42 } })).toBe(true);
  });

  it("says why the summary failed by its code, and the core's sentence only for unknown codes", () => {
    expect(usageError({ code: "not_found", field: null, body: {} })).toBe(t("usage.err.not_found"));
    expect(usageError({ code: "invalid", field: "from", body: {} })).toBe(fmt("usage.err.invalid", { field: "from" }));
    expect(usageError({ code: "odd", field: null, body: { error: "Something odd" } })).toBe("Something odd");
    expect(usageError(new Error("offline"))).toBe(t("usage.err.other"));
  });
});
