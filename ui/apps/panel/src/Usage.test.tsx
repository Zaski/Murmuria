import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageSummary, UsageTotals, WindowUse } from "./api";
import { fmt, lang, t, tx, txIn, est, usd } from "./i18n";

const { api } = vi.hoisted(() => ({ api: { usageSummary: vi.fn(), usage: vi.fn(), caps: vi.fn() } }));
vi.mock("./api", () => ({ api }));
vi.mock("@tanstack/react-router", () => ({
  Link: (p: { params: Record<string, string>; search?: { task?: number }; className: string; children: ReactNode }) => (
    <a href={`/p/${p.params.projectId}/${p.params.tab}${p.search?.task ? `?task=${p.search.task}` : ""}`} className={p.className}>
      {p.children}
    </a>
  ),
}));

import { Usage } from "./Usage";

const totals = (over: Partial<UsageTotals> = {}): UsageTotals => ({
  runs: 0,
  tokens_in: 0,
  tokens_out: 0,
  tokens_cache: 0,
  cost_usd: 0,
  paid_usd: 0,
  duration_ms: 0,
  ...over,
});

const DAY = 86_400_000;
const DAY0 = new Date(2026, 11, 20).getTime();

const seeded: UsageSummary = {
  from: null,
  to: null,
  totals: totals({ runs: 5, cost_usd: 3.5, tokens_in: 12_000, tokens_out: 3_000, tokens_cache: 40_000 }),
  by_role: [
    { role: "starling", ...totals({ runs: 3, cost_usd: 2.5 }) },
    { role: "head_review", ...totals({ runs: 2, cost_usd: 1 }) },
  ],
  by_task: [
    { task_id: 7, title: "Usage view", ...totals({ runs: 4, cost_usd: 3 }) },
    { task_id: 9, title: "", ...totals({ runs: 1, cost_usd: 0.5 }) },
  ],
  step: "day",
  series: [
    { start: DAY0, end: DAY0 + DAY, ...totals({ runs: 2, cost_usd: 1, tokens_in: 1_000 }) },
    { start: DAY0 + DAY, end: DAY0 + 2 * DAY, ...totals() },
    { start: DAY0 + 2 * DAY, end: DAY0 + 3 * DAY, ...totals({ runs: 3, cost_usd: 2.5, tokens_in: 11_000, tokens_out: 3_000, tokens_cache: 40_000 }) },
  ],
  previous: totals({ runs: 2, cost_usd: 2 }),
};

const empty: UsageSummary = {
  from: null,
  to: null,
  totals: totals(),
  by_role: [],
  by_task: [],
  step: "day",
  series: [],
  previous: null,
};

const window = (w: string, used: number, cap: number, over = false): WindowUse => ({
  window: w,
  budget_usd: 100,
  used_usd: used,
  used_pct: used,
  cap_pct: cap,
  over: over ? { window: w, used_pct: used, cap_pct: cap, resumes_at: null } : null,
  resets_at: null,
  project_usd: used / 2,
  project_paid_usd: 0,
});

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <Usage id={1} />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  api.usage.mockResolvedValue({ five_hour: window("five_hour", 30, 60), weekly: window("weekly", 88, 80, true) });
  api.caps.mockResolvedValue({
    five_hour: { pct: 60, source: { kind: "product_default" }, above_global: false, clamped: false },
    weekly: { pct: 80, source: { kind: "product_default" }, above_global: false, clamped: false },
  });
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("the usage view", () => {
  it("keeps the money really charged apart from what the plan saved", async () => {
    api.usageSummary.mockResolvedValue({ ...seeded, totals: totals({ runs: 5, cost_usd: 3.5, paid_usd: 1.25 }) });
    show();
    const card = (label: string) => screen.getByText(label).closest(".usage-stat")!;
    await screen.findByText(t("usage.paid"));
    expect(within(card(t("usage.paid")) as HTMLElement).getByText(usd(1.25))).toBeTruthy();
    expect(within(card(t("usage.saved")) as HTMLElement).getByText(est(2.25))).toBeTruthy();
    expect(screen.getByText(t("money.estimated.legend"))).toBeTruthy();
    expect(screen.getByText(fmt("usage.project", { paid: usd(0), saved: est(15) }))).toBeTruthy();
  });

  it("shows the totals, both windows against their caps, and the breakdowns with each task row linking to its task", async () => {
    api.usageSummary.mockResolvedValue(seeded);
    show();
    expect(await screen.findByText(est(3.5))).toBeTruthy();
    expect(screen.getByText("5")).toBeTruthy();
    expect(screen.getByText(fmt("usage.of", { used: 30, cap: 60 }))).toBeTruthy();
    expect(screen.getByText(fmt("usage.of", { used: 88, cap: 80 }))).toBeTruthy();
    expect(screen.getAllByRole("meter")).toHaveLength(2);
    expect(screen.getByText(t("caps.reached"))).toBeTruthy();

    const byRole = screen.getByText(t("usage.byRole")).closest("details")!;
    expect(within(byRole).getAllByRole("listitem")).toHaveLength(2);
    expect(within(byRole).getByText(est(2.5))).toBeTruthy();

    const byTask = screen.getByText(t("usage.byTask")).closest("details")!;
    const links = within(byTask).getAllByRole("link");
    expect(links.map((a) => a.getAttribute("href"))).toEqual(["/p/1/board?task=7", "/p/1/board?task=9"]);
    expect(within(links[0]).getByText("Usage view")).toBeTruthy();
    // A deleted task has no title: its number stands in.
    expect(within(links[1]).getAllByText("#9")).toHaveLength(2);
    expect(screen.queryByText(t("usage.empty"))).toBeNull();
  });

  it("says nothing ran when the range has no runs, and still shows the windows", async () => {
    api.usageSummary.mockResolvedValue(empty);
    show();
    expect(await screen.findByText(t("usage.empty"))).toBeTruthy();
    expect(screen.queryByText(t("usage.byRole"))).toBeNull();
    expect(screen.queryByText(t("usage.saved"))).toBeNull();
    await waitFor(() => expect(screen.getAllByRole("meter")).toHaveLength(2));
  });

  it("asks again from the new range's start, keeps what it showed while that loads, and never scrolls", async () => {
    const scrollTo = vi.fn();
    const scrollIntoView = vi.fn();
    globalThis.window.scrollTo = scrollTo as unknown as typeof globalThis.window.scrollTo;
    Element.prototype.scrollIntoView = scrollIntoView;
    api.usageSummary.mockResolvedValueOnce(seeded);
    let land: (s: UsageSummary) => void = () => {};
    api.usageSummary.mockImplementationOnce(() => new Promise<UsageSummary>((r) => (land = r)));
    show();
    await screen.findByText(est(3.5));
    const weekFrom = api.usageSummary.mock.calls[0][1] as number;
    expect(Date.now() - weekFrom).toBeGreaterThanOrEqual(7 * 86_400_000);

    const before = Date.now();
    fireEvent.click(screen.getByRole("radio", { name: t("usage.range.month") }));
    await waitFor(() => expect(api.usageSummary).toHaveBeenCalledTimes(2));
    const monthFrom = api.usageSummary.mock.calls[1][1] as number;
    expect(monthFrom).toBeLessThanOrEqual(before - 30 * 86_400_000 + 1000);
    expect(monthFrom).toBeLessThan(weekFrom);
    // The old numbers stay on screen while the new range loads.
    expect(screen.getByText(est(3.5))).toBeTruthy();
    expect(screen.getByRole("radio", { name: t("usage.range.month") }).getAttribute("aria-checked")).toBe("true");

    land({ ...seeded, totals: totals({ runs: 9, cost_usd: 8 }) });
    expect(await screen.findByText(est(8))).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: t("usage.range.all") }));
    await waitFor(() => expect(api.usageSummary).toHaveBeenCalledTimes(3));
    expect(api.usageSummary.mock.calls[2][1]).toBeUndefined();
    expect(scrollTo).not.toHaveBeenCalled();
    expect(scrollIntoView).not.toHaveBeenCalled();
  });
});

describe("the usage trend", () => {
  const tokens = (n: string) => fmt("usage.trend.tokens", { n });

  it("draws one target per bucket and reads a bucket out on hover, tap and the arrow keys", async () => {
    api.usageSummary.mockResolvedValue(seeded);
    show();
    const plot = await screen.findByRole("group", { name: tx("usage.trend.chart.day") });
    const targets = plot.querySelectorAll("[data-bucket]");
    expect(targets).toHaveLength(3);
    const readout = screen.getByRole("status");
    expect(readout.textContent).toBe("");

    // Focus with nothing picked reads the latest bucket; the arrow goes one back.
    fireEvent.focus(plot);
    expect(within(readout).getByText(est(2.5))).toBeTruthy();
    fireEvent.keyDown(plot, { key: "ArrowLeft" });
    expect(within(readout).getByText(est(0))).toBeTruthy();
    fireEvent.keyDown(plot, { key: "Home" });
    expect(within(readout).getByText(est(1))).toBeTruthy();
    fireEvent.blur(plot);
    expect(readout.textContent).toBe("");

    fireEvent.pointerEnter(targets[2]);
    expect(within(readout).getByText(est(2.5))).toBeTruthy();
    expect(within(readout).getByText(tokens(new Intl.NumberFormat(lang, { notation: "compact", maximumFractionDigits: 1 }).format(54_000)))).toBeTruthy();
    fireEvent.click(targets[0]);
    expect(within(readout).getByText(est(1))).toBeTruthy();
  });

  it("draws no chart when nothing ran, or when there is no series to draw", async () => {
    api.usageSummary.mockResolvedValue(empty);
    show();
    expect(await screen.findByText(t("usage.empty"))).toBeTruthy();
    expect(screen.queryByRole("group", { name: tx("usage.trend.chart.day") })).toBeNull();
    cleanup();

    api.usageSummary.mockResolvedValue({ ...seeded, series: [] });
    show();
    expect(await screen.findByText(est(3.5))).toBeTruthy();
    expect(screen.queryByRole("group", { name: tx("usage.trend.chart.day") })).toBeNull();
  });

  it("says which way the cost went against the period before", async () => {
    api.usageSummary.mockResolvedValue(seeded);
    show();
    const line = fmt("usage.trend.rising", { pct: 75, before: tx("usage.trend.before.week"), was: est(2) });
    expect(await screen.findByText(line)).toBeTruthy();
  });

  it.each([
    ["the whole history", null],
    ["an empty period before", totals()],
  ])("leaves the line empty with %s", async (_, previous) => {
    api.usageSummary.mockResolvedValue({ ...seeded, previous });
    show();
    await screen.findByRole("group", { name: tx("usage.trend.chart.day") });
    expect(document.querySelector(".usage-trend-line")!.textContent).toBe("");
  });
});

describe("the usage view's words", () => {
  it("exist in Spanish and in English, without capitals or dots as separators", () => {
    const keys = [
      "tab.usage",
      "usage.windows",
      "usage.window.five_hour",
      "usage.window.weekly",
      "usage.of",
      "usage.noBudget",
      "usage.project",
      "usage.range.day",
      "usage.range.week",
      "usage.range.month",
      "usage.range.all",
      "usage.paid",
      "usage.paid.none",
      "usage.paid.some",
      "usage.saved",
      "usage.saved.hint",
      "usage.resets",
      "usage.runs",
      "usage.tokens",
      "usage.byRole",
      "usage.byTask",
      "usage.empty",
      "usage.err.not_found",
      "usage.err.invalid",
      "usage.err.other",
      "usage.trend",
      "usage.trend.chart.hour",
      "usage.trend.chart.day",
      "usage.trend.tokens",
      "usage.trend.now",
      "usage.trend.rising",
      "usage.trend.steady",
      "usage.trend.falling",
      "usage.trend.before.day",
      "usage.trend.before.week",
      "usage.trend.before.month",
      "task.runs.one",
      "task.runs.other",
      "task.cost",
    ];
    for (const k of keys)
      for (const l of ["es", "en"] as const) {
        expect(txIn(l, k)).not.toBe(k);
        expect(txIn(l, k)).not.toContain("·");
        expect(txIn(l, k)).not.toMatch(/\b[A-ZÁÉÍÓÚÑ]{3,}\b/);
      }
  });
});
