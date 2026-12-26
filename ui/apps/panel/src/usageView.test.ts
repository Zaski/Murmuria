import { describe, expect, it } from "vitest";
import type { UsageBucket, UsageSummary, UsageTotals } from "./api";
import { fmt, t } from "./i18n";
import { direction, hasUsage, meter, rangeFrom, shares, showCost, trendBars, usageError } from "./usageView";

const zero: UsageTotals = { runs: 0, tokens_in: 0, tokens_out: 0, tokens_cache: 0, cost_usd: 0, paid_usd: 0, duration_ms: 0 };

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
    const s = (runs: number): UsageSummary => ({
      from: null,
      to: null,
      totals: { ...zero, runs },
      by_role: [],
      by_task: [],
      step: "day",
      series: [],
      previous: null,
    });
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

const bucket = (i: number, over: Partial<UsageTotals> = {}): UsageBucket => ({
  start: i * 3_600_000,
  end: (i + 1) * 3_600_000,
  ...zero,
  ...over,
});

describe("the usage trend", () => {
  it("scales the bars to the costliest bucket", () => {
    const bars = trendBars([bucket(0, { runs: 1, cost_usd: 2 }), bucket(1), bucket(2, { runs: 1, cost_usd: 1 })]);
    expect(bars).toEqual({ heights: [100, 0, 50], by: "cost" });
  });

  it("measures tokens when nothing cost anything, and draws all zeros flat", () => {
    const bars = trendBars([bucket(0, { runs: 1, tokens_in: 300, tokens_out: 100 }), bucket(1, { runs: 1, tokens_cache: 200 })]);
    expect(bars).toEqual({ heights: [100, 50], by: "tokens" });
    expect(trendBars([bucket(0), bucket(1)])).toEqual({ heights: [0, 0], by: "tokens" });
    expect(trendBars([])).toEqual({ heights: [], by: "tokens" });
  });

  it("keeps a tiny bucket visible at a height of 2", () => {
    const bars = trendBars([bucket(0, { runs: 1, cost_usd: 100 }), bucket(1, { runs: 1, cost_usd: 0.1 })]);
    expect(bars.heights).toEqual([100, 2]);
  });

  const run = (cost_usd: number, over: Partial<UsageTotals> = {}): UsageTotals => ({ ...zero, runs: 1, cost_usd, ...over });

  it("gives no direction without both periods having runs, or with nothing to compare", () => {
    expect(direction(run(1), null)).toBeNull();
    expect(direction(run(1), zero)).toBeNull();
    expect(direction({ ...zero }, run(1))).toBeNull();
    expect(direction(run(1), { ...zero, runs: 2 })).toBeNull();
  });

  it("rises, holds steady within 10 % and falls, by cost", () => {
    expect(direction(run(3.5), run(2))).toEqual({ dir: "rising", pct: 75, by: "cost" });
    expect(direction(run(2.1), run(2))).toEqual({ dir: "steady", pct: 5, by: "cost" });
    expect(direction(run(1.82), run(2))).toEqual({ dir: "steady", pct: 9, by: "cost" });
    expect(direction(run(1.4), run(2))).toEqual({ dir: "falling", pct: 30, by: "cost" });
  });

  it("does not call exactly 10 % steady", () => {
    expect(direction(run(2.2), run(2))).toEqual({ dir: "rising", pct: 10, by: "cost" });
    expect(direction(run(1.8), run(2))).toEqual({ dir: "falling", pct: 10, by: "cost" });
  });

  it("compares tokens when the earlier period cost nothing", () => {
    expect(direction(run(0, { tokens_in: 150 }), run(0, { tokens_in: 100 }))).toEqual({ dir: "rising", pct: 50, by: "tokens" });
  });
});
