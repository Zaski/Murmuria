// Which of the owner's task controls a card offers, and how a refusal from the core reads.
import { ApiFailure, type Task } from "./api";
import { at, fmt, t, tx } from "./i18n";

export type Controls = { reject: boolean; retry: boolean; redo: boolean; delete: boolean; runNow: boolean };

/**
 * The controls valid for a task's state. Nothing on a running task; reject and retry never on a proposed task (it
 * waits for the go-ahead) nor on one waiting for a decision (that is answered in Decisions); run now only in the queue.
 * A done or cancelled task comes back only through redo (the core's retry, choosing how), never through a state change.
 */
export function taskControls(task: Task): Controls {
  const proposed = task.state === "todo" && task.stage === "proposed";
  const asking = task.state === "blocked" && task.blocked_by_decision !== null;
  const blocked = task.state === "blocked" && !asking;
  const reopenable = !proposed && task.state !== "working";
  return {
    reject: reopenable && (task.state === "done" || blocked),
    retry: reopenable && (blocked || task.state === "paused"),
    redo: task.state === "done" || task.state === "cancelled",
    delete: task.state !== "working",
    runNow: task.state === "todo" && !proposed,
  };
}

/** The tasks that waited for this one, whatever their state, by number and title. */
export function dependentsOf(
  task: Task,
  links: { unblocks: Map<number, number[]> },
  byId: Map<number, Task>,
): { id: number; title: string }[] {
  return (links.unblocks.get(task.id) ?? []).map((id) => ({ id, title: byId.get(id)?.title ?? "" }));
}

/** The core's own sentence for an error, when it sent one. */
function said(err: unknown): string | null {
  const text = err instanceof ApiFailure ? err.body.error : undefined;
  return typeof text === "string" && text.trim() ? text : null;
}

/** Why the core refused to start a task now, from the 409's code and the facts it sent. */
export function runRefusal(err: unknown): string {
  if (!(err instanceof ApiFailure)) return t("task.failed");
  const b = err.body;
  const when = (v: unknown) => (typeof v === "number" ? at(v) : "");
  switch (err.code) {
    case "dependencies": {
      const ids = Array.isArray(b.dependencies) ? b.dependencies.map((d) => `#${d}`).join(", ") : "";
      return fmt("run.why.dependencies", { ids });
    }
    case "provider_limit":
      return fmt("run.why.provider_limit", { when: when(b.until) });
    case "cap":
      return typeof b.resumes_at === "number" ? fmt("run.why.cap", { when: when(b.resumes_at) }) : t("run.why.capOpen");
    default: {
      const key = `run.why.${err.code}`;
      return tx(key) !== key ? tx(key) : (said(err) ?? t("task.failed"));
    }
  }
}

/**
 * Why a state change, reject, redo, retry or delete did not go through, in the owner's language, from the error's
 * `code` (read by shape, so any error carrying one works). An unknown code gets the generic text, never the core's
 * English sentence.
 */
export function actionError(err: unknown): string {
  const code = (err as { code?: unknown } | null | undefined)?.code;
  if (typeof code === "string") {
    const key = `run.why.${code}`;
    if (tx(key) !== key) return tx(key);
  }
  return t("task.failed");
}
