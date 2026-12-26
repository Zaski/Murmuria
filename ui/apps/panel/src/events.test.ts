import { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("./api", () => ({ api: {} }));

import { connect, useLive } from "./events";
import { forgetUsageVersions, sawUsageVersion } from "./usageVersion";

/** A socket the test drives by hand. */
class FakeSocket {
  static last: FakeSocket;
  onopen: (() => void) | null = null;
  onmessage: ((m: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  constructor() {
    FakeSocket.last = this;
  }
  close() {}
}

describe("live updates", () => {
  let stop = () => {};
  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal("WebSocket", FakeSocket);
    useLive.setState({ connected: false, resyncAt: 0 });
    forgetUsageVersions();
  });
  afterEach(() => {
    stop();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("marks a fresh start when the socket opens, drops and comes back", () => {
    stop = connect(new QueryClient());
    vi.setSystemTime(500);
    FakeSocket.last.onopen?.();
    expect(useLive.getState()).toMatchObject({ connected: true, resyncAt: 500 });
    vi.setSystemTime(1_000);
    FakeSocket.last.onclose?.();
    expect(useLive.getState()).toMatchObject({ connected: false, resyncAt: 1_000 });
    vi.runOnlyPendingTimers();
    vi.setSystemTime(5_000);
    FakeSocket.last.onopen?.();
    expect(useLive.getState()).toMatchObject({ connected: true, resyncAt: 5_000 });
  });

  it("refetches the department board when a post is added", () => {
    const client = new QueryClient();
    const refetch = vi.spyOn(client, "invalidateQueries");
    stop = connect(client);
    FakeSocket.last.onopen?.();
    refetch.mockClear();
    FakeSocket.last.onmessage?.({ data: JSON.stringify({ kind: "board", project_id: 3 }) });
    expect(refetch).toHaveBeenCalledWith({ queryKey: ["board", 3] });
  });

  it("records the version a usage push carries, so the next poll of it is not news", () => {
    const client = new QueryClient();
    const refetch = vi.spyOn(client, "invalidateQueries");
    stop = connect(client);
    FakeSocket.last.onopen?.();
    expect(sawUsageVersion(1, 4)).toBe(false);
    FakeSocket.last.onmessage?.({ data: JSON.stringify({ kind: "usage", project_id: 1, version: 5, task_id: 2 }) });
    expect(refetch).toHaveBeenCalledWith({ queryKey: ["tasks", 1] });
    expect(sawUsageVersion(1, 5)).toBe(false);
  });
});
