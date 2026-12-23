import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Task } from "./api";
import { look, MARK_MS, type Next, type Seen, useCostMarks } from "./costMarks";
import { useLive } from "./events";

const task = (id: number, cost: number): Task =>
  ({
    id,
    project_id: 1,
    title: `#${id}`,
    state: "todo",
    usage: { runs: 1, tokens_in: 0, tokens_out: 0, tokens_cache: 0, cost_usd: cost, duration_ms: 0 },
  }) as Task;

const next = (at: number, tasks: Task[], over: Partial<Next> = {}): Next => ({
  project: 1,
  at,
  tasks,
  fetching: false,
  resyncAt: 0,
  ...over,
});

/** Run a sequence of answers through `look` and give what each one marked. */
function marks(...answers: Next[]): number[][] {
  let seen: Seen | undefined;
  return answers.map((a) => {
    const out = look(seen, a);
    seen = out.seen;
    return out.risen;
  });
}

describe("which cards a new answer marks", () => {
  it("marks nothing on the first look", () => {
    expect(marks(next(1, [task(1, 0.5), task(2, 1)]))).toEqual([[]]);
  });

  it("marks only the task whose cost went up", () => {
    expect(marks(next(1, [task(1, 0.5), task(2, 1)]), next(2, [task(1, 0.75), task(2, 1)]))).toEqual([[], [1]]);
  });

  it("marks nothing when the costs stay, go down or the task is new", () => {
    expect(
      marks(
        next(1, [task(1, 0.5), task(2, 1)]),
        next(2, [task(1, 0.5), task(2, 1)]),
        next(3, [task(1, 0.25), task(2, 1), task(3, 2)]),
      ),
    ).toEqual([[], [], []]);
  });

  it("marks nothing for the same answer seen again", () => {
    expect(marks(next(1, [task(1, 0.5)]), next(1, [task(1, 0.9)]))).toEqual([[], []]);
  });

  it("starts afresh on another project", () => {
    expect(marks(next(1, [task(1, 0.5)]), next(2, [task(1, 0.9)], { project: 2 }))).toEqual([[], []]);
  });

  it("takes the answer of a fetch already running at the first look as a fresh start", () => {
    expect(
      marks(next(1, [task(1, 0.5)], { fetching: true }), next(2, [task(1, 0.9)]), next(3, [task(1, 1.2)])),
    ).toEqual([[], [], [1]]);
  });

  it("takes the first answer after a resync as a fresh start", () => {
    expect(
      marks(next(10, [task(1, 0.5)]), next(20, [task(1, 0.9)], { resyncAt: 15 }), next(30, [task(1, 1.2)], { resyncAt: 15 })),
    ).toEqual([[], [], [1]]);
  });
});

describe("the marks on the board", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    useLive.setState({ resyncAt: 0 });
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  type Q = { data?: Task[]; dataUpdatedAt: number; isFetching: boolean };
  const hook = (q: Q) =>
    renderHook(({ project, q }: { project: number; q: Q }) => useCostMarks(project, q), {
      initialProps: { project: 1, q },
    });

  it("marks a rise, then clears it after a while", () => {
    const h = hook({ data: [task(1, 0.5), task(2, 1)], dataUpdatedAt: 1, isFetching: false });
    expect([...h.result.current]).toEqual([]);
    h.rerender({ project: 1, q: { data: [task(1, 0.8), task(2, 1)], dataUpdatedAt: 2, isFetching: false } });
    expect([...h.result.current]).toEqual([1]);
    act(() => vi.advanceTimersByTime(MARK_MS - 1));
    expect([...h.result.current]).toEqual([1]);
    act(() => vi.advanceTimersByTime(1));
    expect([...h.result.current]).toEqual([]);
  });

  it("marks nothing in the first answer after a resync", () => {
    vi.setSystemTime(1_000);
    const h = hook({ data: [task(1, 0.5)], dataUpdatedAt: 500, isFetching: false });
    act(() => useLive.getState().resynced());
    h.rerender({ project: 1, q: { data: [task(1, 0.8)], dataUpdatedAt: 1_200, isFetching: false } });
    expect([...h.result.current]).toEqual([]);
    h.rerender({ project: 1, q: { data: [task(1, 1.1)], dataUpdatedAt: 1_400, isFetching: false } });
    expect([...h.result.current]).toEqual([1]);
  });

  it("drops the marks when the project changes", () => {
    const h = hook({ data: [task(1, 0.5)], dataUpdatedAt: 1, isFetching: false });
    h.rerender({ project: 1, q: { data: [task(1, 0.8)], dataUpdatedAt: 2, isFetching: false } });
    expect([...h.result.current]).toEqual([1]);
    h.rerender({ project: 2, q: { data: [task(1, 0.9)], dataUpdatedAt: 3, isFetching: false } });
    expect([...h.result.current]).toEqual([]);
  });
});
