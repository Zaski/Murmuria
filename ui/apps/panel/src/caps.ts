import type { UsageEvent } from "./api";
import { ago, fmt, tx, whenShort } from "./i18n";

export type UsageWindowName = "five_hour" | "weekly";

/**
 * The window a provider's name for it stands for: `five_hour`, `seven_day` and its model variants (`seven_day_opus`)
 * or the caps' own `weekly`. Anything else (`limit`, empty, unknown) names none.
 */
export function usageWindow(name: string): UsageWindowName | null {
  if (name === "five_hour") return "five_hour";
  return name === "weekly" || name.startsWith("seven_day") ? "weekly" : null;
}

const EVENT_NAMES = ["reset_used", "usage_promotion"];

/**
 * The last reset or promotion of each window. An event that names no window, or one the panel does not know (the
 * owner's note, a limit lifted early), was about every window, so it counts for both. A later event wins.
 */
export function lastEvents(events: UsageEvent[]): Record<UsageWindowName, UsageEvent | null> {
  const last: Record<UsageWindowName, UsageEvent | null> = { five_hour: null, weekly: null };
  for (const e of events) {
    if (!EVENT_NAMES.includes(e.name)) continue;
    const own = usageWindow(e.window);
    for (const w of own ? [own] : (["five_hour", "weekly"] as const)) {
      const kept = last[w];
      if (!kept || e.at >= kept.at) last[w] = e;
    }
  }
  return last;
}

/** The quiet line for an event: "Reset detectado a las 14:02", or "anotado a mano" when the owner said it. */
export function eventText(e: UsageEvent): string {
  const how = e.source === "manual" ? "manual" : "detected";
  return fmt(`usage.event.${e.name}.${how}`, { when: whenShort(e.at) });
}

/** Why a usage cap holds work back: `cap|window|used|cap|resumes_at` (resumes_at 0 = only a change of the cap does). */
export type CapHold = { window: string; used: number; cap: number; resumesAt: number | null };

/** Read the pieces after the `cap` marker, as a task's pause reason or a notice carries them. */
export function parseCap(code: string): CapHold | null {
  const [head, window, used, cap, resumes] = code.split("|");
  if (head !== "cap" && head !== "task_cap" && head !== "lead_cap") return null;
  if (!window || [used, cap, resumes].some((n) => n === undefined || Number.isNaN(Number(n)))) return null;
  const at = Number(resumes);
  return { window, used: Number(used), cap: Number(cap), resumesAt: at > 0 ? at : null };
}

/** The sentence for a hold: the window, the usage and the cap, and when work goes on. */
export function capText(hold: CapHold): string {
  const vars = {
    window: tx(`caps.window.${hold.window}`),
    used: hold.used,
    cap: hold.cap,
    when: hold.resumesAt ? ago(hold.resumesAt) : "",
  };
  return fmt(hold.resumesAt ? "caps.hold.until" : "caps.hold.raise", vars);
}
