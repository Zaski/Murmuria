// Live updates: the core pushes what changed over a WebSocket and the panel refetches only that. It reconnects on
// its own, and reloads everything after a gap. Usage also has a fallback: the panel polls the open project's usage
// version (usageVersion.ts), so a missed push or a dropped socket still shows new costs within seconds.

import type { QueryClient } from "@tanstack/react-query";
import { create } from "zustand";
import { sawUsageVersion } from "./usageVersion";

/**
 * `resyncAt`: when live updates last broke or everything was reloaded (a dropped socket, a reconnect or a resync), 0
 * before; the next answer after it is a fresh start, not news.
 */
type Live = { connected: boolean; set: (connected: boolean) => void; resyncAt: number; resynced: () => void };
export const useLive = create<Live>((set) => ({
  connected: false,
  set: (connected) => set({ connected }),
  resyncAt: 0,
  resynced: () => set({ resyncAt: Date.now() }),
}));

type Event = { kind: string; project_id?: number; busy?: boolean; version?: number };

export function connect(client: QueryClient): () => void {
  let socket: WebSocket | null = null;
  let stopped = false;
  let delay = 500;
  const open = () => {
    const url = `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/api/events`;
    socket = new WebSocket(url);
    socket.onopen = () => {
      const wasDown = !useLive.getState().connected;
      useLive.getState().set(true);
      delay = 500;
      if (wasDown) {
        useLive.getState().resynced();
        client.invalidateQueries();
      }
    };
    socket.onmessage = (m) => {
      const e: Event = JSON.parse(m.data);
      const p = e.project_id;
      switch (e.kind) {
        case "resync":
          useLive.getState().resynced();
          client.invalidateQueries();
          break;
        case "projects":
          client.invalidateQueries({ queryKey: ["projects"] });
          break;
        case "lead":
        case "messages":
          client.invalidateQueries({ queryKey: ["messages", p] });
          client.invalidateQueries({ queryKey: ["projects"] });
          client.invalidateQueries({ queryKey: ["usage-now"] });
          break;
        case "tasks":
          client.invalidateQueries({ queryKey: ["tasks", p] });
          client.invalidateQueries({ queryKey: ["cards", p] });
          client.invalidateQueries({ queryKey: ["said"] });
          client.invalidateQueries({ queryKey: ["graph", p] });
          client.invalidateQueries({ queryKey: ["projects"] });
          client.invalidateQueries({ queryKey: ["usage-now"] });
          client.invalidateQueries({ queryKey: ["plan", p] });
          client.invalidateQueries({ queryKey: ["requests", p] });
          break;
        case "improvement":
          client.invalidateQueries({ queryKey: ["improvement", p] });
          client.invalidateQueries({ queryKey: ["settings"] });
          break;
        case "lessons":
          client.invalidateQueries({ queryKey: ["lessons", p] });
          client.invalidateQueries({ queryKey: ["graph", p] });
          break;
        case "docs":
          client.invalidateQueries({ queryKey: ["docs", p] });
          break;
        case "backlog":
          client.invalidateQueries({ queryKey: ["backlog", p] });
          client.invalidateQueries({ queryKey: ["backlog-comments"] });
          client.invalidateQueries({ queryKey: ["projects"] });
          break;
        case "decisions":
          client.invalidateQueries({ queryKey: [e.kind, p] });
          client.invalidateQueries({ queryKey: ["cards", p] });
          // A plan shows its tasks' states and its decisions.
          client.invalidateQueries({ queryKey: ["plan", p] });
          client.invalidateQueries({ queryKey: ["projects"] });
          break;
        case "usage":
          if (p !== undefined && typeof e.version === "number") sawUsageVersion(p, e.version);
          client.invalidateQueries({ queryKey: ["usage-now"] });
          client.invalidateQueries({ queryKey: ["usage", p] });
          client.invalidateQueries({ queryKey: ["usage-summary", p] });
          client.invalidateQueries({ queryKey: ["dossier", p] });
          client.invalidateQueries({ queryKey: ["tasks", p] });
          client.invalidateQueries({ queryKey: ["cards", p] });
          break;
        case "settings":
          client.invalidateQueries({ queryKey: ["settings"] });
          break;
        case "departments":
          client.invalidateQueries({ queryKey: ["departments", p] });
          client.invalidateQueries({ queryKey: ["tasks", p] });
          client.invalidateQueries({ queryKey: ["cards", p] });
          break;
        case "requests":
        case "plan":
          client.invalidateQueries({ queryKey: ["requests", p] });
          client.invalidateQueries({ queryKey: ["request", p] });
          client.invalidateQueries({ queryKey: ["plan", p] });
          break;
        case "songs":
          // Project 0 is a change to the house's layer, which every project sees.
          client.invalidateQueries({ queryKey: p ? ["songs", p] : ["songs"] });
          break;
        case "board":
          client.invalidateQueries({ queryKey: ["board", p] });
          break;
        case "glossary":
          client.invalidateQueries({ queryKey: ["glossary", p] });
          break;
        case "providers":
          client.invalidateQueries({ queryKey: ["providers"] });
          break;
      }
    };
    socket.onclose = () => {
      // A gap starts: what is fetched during it (the usage version poll keeps going) is not live news either.
      if (useLive.getState().connected) useLive.getState().resynced();
      useLive.getState().set(false);
      if (!stopped) setTimeout(open, (delay = Math.min(delay * 2, 8000)));
    };
  };
  open();
  return () => {
    stopped = true;
    socket?.close();
  };
}
