import { afterEach, describe, expect, it, vi } from "vitest";
import type { UsageEvent } from "./api";
import { capText, parseCap } from "./caps";

const HOUR = 3_600_000;
const event = (name: string, window: string, ago: number, source = "detected", evidence = "utilization 80.0% -> 1.0%"): UsageEvent => ({
  name,
  at: Date.now() - ago,
  provider: "claude",
  window,
  source,
  evidence,
});

/** The caps module and the words as the panel loads them for one language. */
async function load(lang: "es" | "en") {
  localStorage.setItem("murmuria.lang", lang);
  vi.resetModules();
  const [caps, i18n] = await Promise.all([import("./caps"), import("./i18n")]);
  expect(i18n.lang).toBe(lang);
  return { caps, i18n };
}

afterEach(() => localStorage.removeItem("murmuria.lang"));

describe("usage caps", () => {
  it("reads a task's pause reason and a notice the same way", () => {
    const at = Date.now() + 3_600_000;
    expect(parseCap(`cap|weekly|83|60|${at}`)).toEqual({ window: "weekly", used: 83, cap: 60, resumesAt: at });
    expect(parseCap("task_cap|five_hour|50|50|0")).toEqual({ window: "five_hour", used: 50, cap: 50, resumesAt: null });
  });
  it("ignores other reasons and broken ones", () => {
    expect(parseCap("limit")).toBeNull();
    expect(parseCap("")).toBeNull();
    expect(parseCap("cap|weekly|x|60|0")).toBeNull();
  });
  it("says the window, the usage and the cap", () => {
    const text = capText({ window: "weekly", used: 83, cap: 60, resumesAt: null });
    expect(text).toMatch(/83/);
    expect(text).toMatch(/60/);
  });
});

describe("the last detected event of each window", () => {
  it("maps the provider's window names, the caps' own and unknown ones", async () => {
    const { caps } = await load("es");
    expect(caps.usageWindow("five_hour")).toBe("five_hour");
    expect(caps.usageWindow("seven_day")).toBe("weekly");
    expect(caps.usageWindow("seven_day_opus")).toBe("weekly");
    expect(caps.usageWindow("weekly")).toBe("weekly");
    expect(caps.usageWindow("limit")).toBeNull();
    expect(caps.usageWindow("")).toBeNull();
  });

  it("keeps the latest reset or promotion per window", async () => {
    const { caps } = await load("es");
    const old = event("reset_used", "five_hour", 9 * HOUR);
    const recent = event("usage_promotion", "five_hour", HOUR);
    const week = event("reset_used", "seven_day", 2 * HOUR);
    const last = caps.lastEvents([old, recent, week, event("plan_change", "five_hour", 1)]);
    expect(last.five_hour).toBe(recent);
    expect(last.weekly).toBe(week);
  });

  it("counts an event with no window, or an unknown one, for both windows unless a window has a later one of its own", async () => {
    const { caps } = await load("es");
    const manual = event("reset_used", "", 3 * HOUR, "manual", "");
    const lifted = event("reset_used", "limit", 2 * HOUR);
    const week = event("reset_used", "seven_day", HOUR);
    expect(caps.lastEvents([manual])).toEqual({ five_hour: manual, weekly: manual });
    expect(caps.lastEvents([manual, lifted])).toEqual({ five_hour: lifted, weekly: lifted });
    expect(caps.lastEvents([manual, lifted, week])).toEqual({ five_hour: lifted, weekly: week });
    expect(caps.lastEvents([])).toEqual({ five_hour: null, weekly: null });
  });

  for (const lang of ["es", "en"] as const) {
    it(`words a detected and a manual event in ${lang}`, async () => {
      const { caps, i18n } = await load(lang);
      const detected = event("reset_used", "five_hour", HOUR);
      const manual = event("reset_used", "", HOUR, "manual", "");
      const promotion = event("usage_promotion", "seven_day", 30 * HOUR);
      expect(caps.eventText(detected)).toBe(i18n.fmt("usage.event.reset_used.detected", { when: i18n.whenShort(detected.at) }));
      expect(caps.eventText(manual)).toBe(i18n.fmt("usage.event.reset_used.manual", { when: i18n.whenShort(manual.at) }));
      expect(caps.eventText(promotion)).toBe(i18n.fmt("usage.event.usage_promotion.detected", { when: i18n.whenShort(promotion.at) }));
      expect(caps.eventText(manual)).toMatch(lang === "es" ? /anotado a mano/ : /noted by hand/);
      for (const e of [detected, manual, promotion]) expect(caps.eventText(e)).not.toMatch(/[{}|]|usage\.event|[A-ZÁÉÍÓÚ]{3,}/);
    });
  }

  it("reads 'Reset detectado a las 14:02' for a reset seen today", async () => {
    const { caps } = await load("es");
    const noon = new Date();
    noon.setHours(14, 2, 0, 0);
    const e = { ...event("reset_used", "five_hour", 0), at: noon.getTime() };
    expect(caps.eventText(e)).toMatch(/^Reset detectado a las 14[:.]02$/);
  });
});
