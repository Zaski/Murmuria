// The usage version: the id of a project's latest run. The core pushes it with every recorded run; the panel also
// polls it, as a cheap safety net for a missed push or a dropped socket. Push and poll share one record of the last
// version seen per project, so a version already seen, from either path, refetches nothing.

import { type QueryClient, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { api } from "./api";

export const USAGE_VERSION_POLL_MS = 4_000;

const seen = new Map<number, number>();

/**
 * Record a project's usage version; true only when it is newer than the one seen before. The first sighting is not
 * news, and an older one (a poll answered just before a push) is ignored: a project's version only goes up.
 */
export function sawUsageVersion(project: number, version: number): boolean {
  const before = seen.get(project);
  if (before !== undefined && version <= before) return false;
  seen.set(project, version);
  return before !== undefined;
}

/** Forget every version seen, for tests. */
export function forgetUsageVersions() {
  seen.clear();
}

/** Refetch what shows a project's spending: its summary, its tasks' costs and its windows. */
export function refetchUsage(client: QueryClient, project: number) {
  client.invalidateQueries({ queryKey: ["usage-summary", project] });
  client.invalidateQueries({ queryKey: ["tasks", project] });
  client.invalidateQueries({ queryKey: ["usage", project] });
  client.invalidateQueries({ queryKey: ["usage-now"] });
}

/** Poll the project's usage version and refetch its usage only when the version moved. */
export function useUsageVersion(id: number) {
  const client = useQueryClient();
  const { data } = useQuery({
    queryKey: ["usage-version", id],
    queryFn: () => api.usageVersion(id),
    refetchInterval: USAGE_VERSION_POLL_MS,
  });
  const version = data?.version;
  useEffect(() => {
    if (version !== undefined && sawUsageVersion(id, version)) refetchUsage(client, id);
  }, [client, id, version]);
}
