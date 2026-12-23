import { api } from "./api";

export type Theme = "system" | "light" | "dark";
export const THEMES: Theme[] = ["system", "light", "dark"];

export function storedTheme(): Theme {
  const t = localStorage.getItem("murmuria.theme");
  return t === "light" || t === "dark" ? t : "system";
}

/** Light, dark or the system's, on this window now; the core keeps the choice for the other windows. */
export function applyTheme(t: Theme, tellCore = true) {
  if (t === "system") {
    localStorage.removeItem("murmuria.theme");
    delete document.documentElement.dataset.theme;
  } else {
    localStorage.setItem("murmuria.theme", t);
    document.documentElement.dataset.theme = t;
  }
  if (tellCore) void api.putSetting("ui.theme", t).catch(() => {});
}
