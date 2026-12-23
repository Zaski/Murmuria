// Which board cards just cost more: between two answers of the tasks query in one sitting, a task whose cost went
// up keeps a quiet mark for a few seconds. A first view, a project switch, a fetch already running when the board
// opened and a reconnect or resync are fresh starts, never news.

import { useEffect, useMemo, useRef, useState } from "react";
import type { Task } from "./api";
import { useLive } from "./events";

export const MARK_MS = 4_000;

/** What the board last compared against. `settle`: the answer after this one is a fresh start too. */
export type Seen = { project: number; at: number; costs: Map<number, number>; settle: boolean };

/** One answer of the tasks query: when it came (`dataUpdatedAt`), whether a fetch was running, the last resync. */
export type Next = { project: number; at: number; tasks: Task[]; fetching: boolean; resyncAt: number };

const costsOf = (tasks: Task[]) => new Map(tasks.map((x) => [x.id, x.usage.cost_usd]));

/** Compare an answer with the last one: the new state, and the tasks whose cost went up. */
export function look(prev: Seen | undefined, next: Next): { seen: Seen; risen: number[] } {
  const start = (settle: boolean) => ({
    seen: { project: next.project, at: next.at, costs: costsOf(next.tasks), settle },
    risen: [],
  });
  if (!prev || prev.project !== next.project) return start(next.fetching);
  if (next.at === prev.at) return { seen: prev, risen: [] };
  if (prev.settle || next.resyncAt > prev.at) return start(false);
  const { seen } = start(false);
  const risen = [...seen.costs].filter(([id, cost]) => {
    const before = prev.costs.get(id);
    return before !== undefined && cost > before;
  });
  return { seen, risen: risen.map(([id]) => id) };
}

/** The ids of the cards to mark now, from the board's tasks query. */
export function useCostMarks(project: number, q: { data?: Task[]; dataUpdatedAt: number; isFetching: boolean }): Set<number> {
  const resyncAt = useLive((s) => s.resyncAt);
  const seen = useRef<Seen | undefined>(undefined);
  // Each marked task and when its mark ends; a second rise in the meantime starts its time again.
  const [marks, setMarks] = useState<Map<number, number>>(() => new Map());
  const timers = useRef(new Set<ReturnType<typeof setTimeout>>());
  const stop = () => {
    for (const timer of timers.current) clearTimeout(timer);
    timers.current.clear();
  };
  useEffect(() => stop, []);
  useEffect(() => {
    stop();
    setMarks((m) => (m.size ? new Map() : m));
  }, [project]);
  const { data, dataUpdatedAt: at, isFetching: fetching } = q;
  useEffect(() => {
    if (!data) return;
    const out = look(seen.current, { project, at, tasks: data, fetching, resyncAt });
    seen.current = out.seen;
    if (out.risen.length === 0) return;
    const until = Date.now() + MARK_MS;
    setMarks((m) => new Map([...m, ...out.risen.map((id) => [id, until] as const)]));
    const timer = setTimeout(() => {
      timers.current.delete(timer);
      setMarks((m) => new Map([...m].filter(([, end]) => end !== until)));
    }, MARK_MS);
    timers.current.add(timer);
    // Only a new answer, a switch or a resync is worth a look; `data` and `fetching` are read as they are then.
  }, [project, at, resyncAt]);
  return useMemo(() => new Set(marks.keys()), [marks]);
}
