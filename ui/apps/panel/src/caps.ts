import { ago, fmt, tx } from "./i18n";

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
