// Live updates: the core pushes what changed over a WebSocket and the panel refetches only that. It reconnects on
// its own, and reloads everything after a gap.

import type { QueryClient } from "@tanstack/react-query";
import { create } from "zustand";

type Live = { connected: boolean; set: (connected: boolean) => void };
export const useLive = create<Live>((set) => ({ connected: false, set: (connected) => set({ connected }) }));

type Event = { kind: string; project_id?: number; busy?: boolean };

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
      if (wasDown) client.invalidateQueries();
    };
    socket.onmessage = (m) => {
      const e: Event = JSON.parse(m.data);
      const p = e.project_id;
      switch (e.kind) {
        case "resync":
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
          client.invalidateQueries({ queryKey: ["graph", p] });
          client.invalidateQueries({ queryKey: ["projects"] });
          client.invalidateQueries({ queryKey: ["usage-now"] });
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
          client.invalidateQueries({ queryKey: ["projects"] });
          break;
        case "usage":
          client.invalidateQueries({ queryKey: ["usage-now"] });
          client.invalidateQueries({ queryKey: ["usage", p] });
          client.invalidateQueries({ queryKey: ["usage-summary", p] });
          client.invalidateQueries({ queryKey: ["tasks", p] });
          break;
        case "settings":
          client.invalidateQueries({ queryKey: ["settings"] });
          break;
      }
    };
    socket.onclose = () => {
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
