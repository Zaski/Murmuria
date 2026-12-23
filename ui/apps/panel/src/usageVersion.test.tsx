import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { api } = vi.hoisted(() => ({ api: { tasks: vi.fn(), usageSummary: vi.fn(), usageVersion: vi.fn() } }));
vi.mock("./api", () => ({ api }));

import { forgetUsageVersions, sawUsageVersion, useUsageVersion } from "./usageVersion";

/** What a project tab has mounted: its tasks, its usage summary and the version poll in the header. */
function Harness({ id }: { id: number }) {
  useQuery({ queryKey: ["tasks", id], queryFn: () => api.tasks(id) });
  useQuery({ queryKey: ["usage-summary", id, undefined], queryFn: () => api.usageSummary(id) });
  useUsageVersion(id);
  return null;
}

let version = 0;
let client: QueryClient;

const mount = async (id = 1) => {
  const view = render(
    <QueryClientProvider client={client}>
      <Harness id={id} />
    </QueryClientProvider>,
  );
  await waitFor(() => expect(client.getQueryData(["usage-version", id])).toEqual({ version }));
  await waitFor(() => expect(client.isFetching()).toBe(0));
  return view;
};

/** One poll of the version, and whatever it sets off. */
const poll = async (id = 1) => {
  await client.refetchQueries({ queryKey: ["usage-version", id] });
  await waitFor(() => expect(client.isFetching()).toBe(0));
};

const calls = () => [api.tasks.mock.calls.length, api.usageSummary.mock.calls.length];

describe("the usage version poll", () => {
  beforeEach(() => {
    forgetUsageVersions();
    version = 7;
    client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 30_000 } } });
    api.tasks.mockReset().mockResolvedValue([]);
    api.usageSummary.mockReset().mockResolvedValue({});
    api.usageVersion.mockReset().mockImplementation(async () => ({ version }));
  });
  afterEach(cleanup);

  it("refetches nothing while the version stays", async () => {
    await mount();
    const before = calls();
    await poll();
    await poll();
    expect(api.usageVersion.mock.calls.length).toBeGreaterThanOrEqual(3);
    expect(calls()).toEqual(before);
  });

  it("refetches the tasks and the summary once when the version moves", async () => {
    await mount();
    const [tasks, summary] = calls();
    version = 8;
    await poll();
    await waitFor(() => expect(calls()).toEqual([tasks + 1, summary + 1]));
    await poll();
    expect(calls()).toEqual([tasks + 1, summary + 1]);
  });

  it("refetches nothing for a version the push already delivered", async () => {
    await mount();
    const before = calls();
    version = 8;
    expect(sawUsageVersion(1, 8)).toBe(true);
    await poll();
    expect(calls()).toEqual(before);
  });

  it("refetches nothing when another project opens", async () => {
    const view = await mount(1);
    const before = calls();
    version = 3;
    view.rerender(
      <QueryClientProvider client={client}>
        <Harness id={2} />
      </QueryClientProvider>,
    );
    await waitFor(() => expect(client.getQueryData(["usage-version", 2])).toEqual({ version: 3 }));
    await waitFor(() => expect(client.isFetching()).toBe(0));
    // Project 2's own first fetches are its first load; nothing of project 1 is fetched again.
    expect(api.tasks.mock.calls.filter(([p]) => p === 1).length).toBe(before[0]);
    expect(api.usageSummary.mock.calls.filter(([p]) => p === 1).length).toBe(before[1]);
    const opened = calls();
    await poll(2);
    expect(calls()).toEqual(opened);
  });
});
