import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// In development the panel runs on Vite and talks to the core through this proxy. The core announces its port in
// core.json, in Murmuria's data folder.
function dataDir(): string {
  if (process.env.MURMURIA_DATA) return process.env.MURMURIA_DATA;
  if (process.platform === "win32") return join(process.env.APPDATA ?? homedir(), "Murmuria");
  if (process.platform === "darwin") return join(homedir(), "Library", "Application Support", "Murmuria");
  return join(process.env.XDG_DATA_HOME ?? join(homedir(), ".local", "share"), "murmuria");
}

function corePort(): number {
  try {
    return JSON.parse(readFileSync(join(dataDir(), "core.json"), "utf8")).port;
  } catch {
    return Number(process.env.MURMURIA_PORT ?? 0) || 8000;
  }
}

export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      "/api": { target: `http://127.0.0.1:${corePort()}`, ws: true },
    },
  },
  test: { environment: "jsdom" },
});
