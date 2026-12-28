// What the usage view shows, worked out without the DOM: ranges, meters and the bars of the breakdowns.

import type { Department, ModelUsage, RequestUsage, Task, UsageBucket, UsageSummary, UsageTotals, UsedModel } from "./api";
import { fmt, lang, t, tx } from "./i18n";
import { deptName } from "./people";
import { modelName } from "./registry";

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

/** All the tokens a set of runs moved. */
export function tokensOf(t: Pick<UsageTotals, "tokens_in" | "tokens_out" | "tokens_cache">): number {
  return t.tokens_in + t.tokens_out + t.tokens_cache;
}

/**
 * The trend's bars, 0–100 against the highest bucket. They measure cost, or tokens when nothing in the series cost
 * anything. A bucket with anything in it is at least 2, so it never disappears.
 */
export function trendBars(series: UsageBucket[]): { heights: number[]; by: "cost" | "tokens" } {
  const by = series.some((b) => b.cost_usd > 0) ? "cost" : "tokens";
  const values = series.map((b) => (by === "cost" ? b.cost_usd : tokensOf(b)));
  const top = Math.max(0, ...values);
  const heights = values.map((v) => (top > 0 && v > 0 ? Math.max(2, clamp((v / top) * 100)) : 0));
  return { heights, by };
}

export type Direction = { dir: "rising" | "steady" | "falling"; pct: number; by: "cost" | "tokens" };

/**
 * This period against the one of the same length before it, by cost (or by tokens when the earlier one cost
 * nothing). Nothing when either period had no runs, or the earlier one has nothing to compare with. A change under
 * 10 % is steady.
 */
export function direction(now: UsageTotals, previous: UsageTotals | null): Direction | null {
  if (!previous || previous.runs === 0 || now.runs === 0) return null;
  let by: "cost" | "tokens";
  let was: number;
  let is: number;
  if (previous.cost_usd > 0) {
    [by, was, is] = ["cost", previous.cost_usd, now.cost_usd];
  } else if (tokensOf(previous) > 0) {
    [by, was, is] = ["tokens", tokensOf(previous), tokensOf(now)];
  } else {
    return null;
  }
  const change = (is - was) / was;
  const pct = Math.round(Math.abs(change) * 100);
  // The margin keeps float noise (1.8 against 2 is -0.0999…) from making exactly 10 % read as steady.
  if (Math.abs(change) < 0.1 - 1e-9) return { dir: "steady", pct, by };
  return { dir: change > 0 ? "rising" : "falling", pct, by };
}

const pad = (n: number) => String(n).padStart(2, "0");
const clock = (d: Date) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;
const isMidnight = (ms: number) => {
  const d = new Date(ms);
  return d.getHours() === 0 && d.getMinutes() === 0 && d.getSeconds() === 0 && d.getMilliseconds() === 0;
};

/** A bucket's span in words: the day and the hours for an hour; the date for a day, with the hours when clipped. */
export function bucketLabel(b: Pick<UsageBucket, "start" | "end">, step: "hour" | "day"): string {
  const start = new Date(b.start);
  const end = new Date(b.end);
  if (step === "hour") {
    const day = new Intl.DateTimeFormat(lang, { weekday: "short", day: "numeric", month: "short" }).format(start);
    return `${day}, ${clock(start)}–${clock(end)}`;
  }
  const year = start.getFullYear() === new Date().getFullYear() ? undefined : "numeric";
  const day = new Intl.DateTimeFormat(lang, { weekday: "short", day: "numeric", month: "short", year }).format(start);
  return isMidnight(b.start) && isMidnight(b.end) ? day : `${day}, ${clock(start)}–${clock(end)}`;
}

/** A label under the chart's ends: the time for hours, the day and month for days. */
export function axisLabel(ms: number, step: "hour" | "day"): string {
  const d = new Date(ms);
  return step === "hour" ? clock(d) : new Intl.DateTimeFormat(lang, { day: "numeric", month: "short" }).format(d);
}

/** A board card shows its cost only when there is one: never a zero. */
export function showCost(task: Pick<Task, "usage">): boolean {
  return (task.usage?.cost_usd ?? 0) > 0;
}

/** A department's name for the usage rows: the project's own as the owner wrote it, the house's by key; none for the
 *  lead's and the project's calls. A department the list no longer has keeps its key. */
export function departmentTitle(key: string, departments: Pick<Department, "key" | "name" | "custom">[] | undefined): string {
  if (!key) return tx("dept.none");
  const d = departments?.find((x) => x.key === key);
  return d ? deptName(d) : tx(`dept.${key}`);
}

/** «Request R-14: Title» for a request's row. */
export function requestTitle(r: Pick<RequestUsage, "number" | "title">): string {
  const name = fmt("usage.requestCode", { code: `R-${r.number}` });
  return r.title ? `${name}: ${r.title}` : name;
}

/** A model as a row names it: its name and, when it is not Claude's, its provider. */
export function modelTitle(m: Pick<ModelUsage, "provider" | "model">): string {
  return m.provider && m.provider !== "claude" ? `${modelName(m.model)} (${m.provider})` : modelName(m.model);
}

/** What the heads chose for a group of orders: its models and, when one effort was chosen, that effort. */
export function chosenText(models: string[], effort?: string): string {
  const names = models.map(modelName).join(", ") || "-";
  return effort && effort !== "auto" ? fmt("usage.chosen.with", { models: names, effort: tx(`effort.word.${effort}`) }) : names;
}

/** What the runs used, with how many of the group's runs each model took: «Sonnet 5.5, 3 of 4». */
export function usedText(used: UsedModel[], runs: number): string {
  return used.map((u) => fmt("usage.chosen.took", { model: modelName(u.model), n: u.runs, total: runs })).join(", ");
}

/** Which runs were moved off the model chosen, with the sample size; empty when none was. */
export function movedText(g: { runs: number; escalated: number; rerouted: number }): string {
  const parts: string[] = [];
  if (g.escalated > 0) parts.push(fmt("usage.chosen.escalated", { n: g.escalated, total: g.runs }));
  if (g.rerouted > 0) parts.push(fmt("usage.chosen.rerouted", { n: g.rerouted, total: g.runs }));
  return parts.join(", ") || t("usage.chosen.kept");
}
