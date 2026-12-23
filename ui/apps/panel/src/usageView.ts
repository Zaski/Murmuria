// What the usage view shows, worked out without the DOM: ranges, meters and the bars of the breakdowns.

import type { Task, UsageSummary, UsageTotals } from "./api";
import { fmt, t, tx } from "./i18n";

export type Range = "day" | "week" | "month" | "all";
export const RANGES: Range[] = ["day", "week", "month", "all"];

const DAY = 86_400_000;
const SPAN: Record<Exclude<Range, "all">, number> = { day: DAY, week: 7 * DAY, month: 30 * DAY };

/** Where a range starts, in milliseconds; undefined means since the beginning. */
export function rangeFrom(range: Range, now: number): number | undefined {
  return range === "all" ? undefined : now - SPAN[range];
}

const clamp = (v: number) => Math.min(100, Math.max(0, v));

/** A window against its cap: the bar's width and the cap's mark, both 0–100; no budget means nothing to measure. */
export function meter(usedPct: number | null, capPct: number): { measured: boolean; width: number; cap: number; tone: "" | "warn" | "bad" } {
  const cap = clamp(capPct);
  if (usedPct === null) return { measured: false, width: 0, cap, tone: "" };
  const width = clamp(usedPct);
  const tone = usedPct >= cap ? "bad" : usedPct >= cap * 0.8 ? "warn" : "";
  return { measured: true, width, cap, tone };
}

/** Each row's bar as a share of the costliest row (0–100). */
export function shares<T extends Pick<UsageTotals, "cost_usd">>(rows: T[]): number[] {
  const top = Math.max(0, ...rows.map((r) => r.cost_usd));
  return rows.map((r) => (top > 0 ? clamp((r.cost_usd / top) * 100) : 0));
}

/** Whether anything ran in the range: no runs is the empty state. */
export function hasUsage(s: UsageSummary | undefined): boolean {
  return (s?.totals.runs ?? 0) > 0;
}

/** Why the summary failed, by the core's code; its English sentence only for a code the panel does not know. */
export function usageError(err: unknown): string {
  const e = (err ?? {}) as { code?: unknown; field?: unknown; body?: { error?: unknown } };
  if (e.code === "not_found") return t("usage.err.not_found");
  if (e.code === "invalid") return fmt("usage.err.invalid", { field: typeof e.field === "string" ? e.field : "" });
  const key = `usage.err.${String(e.code)}`;
  if (tx(key) !== key) return tx(key);
  const said = e.body?.error;
  return typeof said === "string" && said.trim() ? said : t("usage.err.other");
}

/** A board card shows its cost only when there is one: never a zero. */
export function showCost(task: Pick<Task, "usage">): boolean {
  return (task.usage?.cost_usd ?? 0) > 0;
}
