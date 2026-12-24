import { t } from "./i18n";

/** Longest text a card shows without opening anything. */
const SHORT = 240;

/** What a card says of a task at a glance: its first sentences, up to `SHORT` characters, and whether there is more.
 *  What Project direction told the department (the core appends it to the objective) is never part of it. */
export function brief(objective: string): { short: string; more: boolean } {
  const own = (objective.split("\n\nFrom Project direction (")[0] ?? "").trim();
  const more = own !== objective.trim();
  if (own.length <= SHORT) return { short: own, more };
  const cut = own.slice(0, SHORT);
  const stop = Math.max(...[". ", ".\n", "? ", "! ", "\n\n"].map((s) => cut.lastIndexOf(s)));
  if (stop > 60) return { short: cut.slice(0, stop + 1).trim(), more: true };
  return { short: `${cut.slice(0, Math.max(cut.lastIndexOf(" "), 1)).trim()}…`, more: true };
}

/** A task's objective on its card: short, with the whole of it behind a disclosure. */
export function Objective({ text }: { text: string }) {
  const { short, more } = brief(text);
  return (
    <>
      <p className="pre">{short}</p>
      {more && (
        <details className="plan">
          <summary>{t("task.fullBrief")}</summary>
          <p className="pre">{text}</p>
        </details>
      )}
    </>
  );
}
