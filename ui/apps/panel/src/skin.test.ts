import { describe, expect, it } from "vitest";
import { allSkins, BRAND, contrast, css, type Mode, parseSkin, SKINS, skinOf, tokens } from "./skin";

const MODES: Mode[] = ["light", "dark"];

describe("the built-in skins", () => {
  it.each(SKINS.flatMap((s) => MODES.map((m) => [s.name, m, s] as const)))("%s reads well in %s", (_n, mode, skin) => {
    const c = tokens(skin, mode);
    const pairs: [string, string][] = [
      ["text", "bg"], ["text", "surface"], ["text", "surface-3"], ["text-2", "surface-2"], ["text-2", "bg"], ["text-2", "surface-3"],
      ["text-3", "surface"], ["text-3", "surface-2"], ["text-3", "bg"], ["on-frame", "frame"], ["on-frame-2", "frame"], ["on-accent", "accent"],
      ["on-sun", "sun"], ["on-ok", "ok"], ["ok", "surface"], ["warn", "surface"], ["bad", "surface"], ["warn", "warn-soft"], ["bad", "bad-soft"],
      ["ok", "ok-soft"], ["accent-text", "surface"], ["accent-text", "surface-2"], ["accent-text", "surface-3"],
      ...["ok", "warn", "bad", "busy"].flatMap((k): [string, string][] => [[`frame-${k}`, "frame"], [`frame-${k}`, `frame-${k}-soft`]]),
    ];
    for (const [a, b] of pairs) expect(contrast(c[a]!, c[b]!), `${a} on ${b}`).toBeGreaterThanOrEqual(4.5);
    for (const end of skin.live) expect(contrast("#ffffff", end), `white on ${end}`).toBeGreaterThanOrEqual(4.5);
  });
  it("share one orange", () => {
    for (const s of SKINS) for (const m of MODES) expect(tokens(s, m).sun).toBe(BRAND[m]);
  });
});

describe("a skin of the owner's", () => {
  const mine = { ...SKINS[1], id: "mine", name: "Mía" };
  it("joins the built-in ones and may not take their place", () => {
    expect(allSkins([mine]).at(-1)?.id).toBe("mine");
    expect(parseSkin(SKINS[0])).toEqual({ wrong: "id" });
    expect(allSkins("nothing")).toHaveLength(SKINS.length);
  });
  it("says which part does not fit", () => {
    expect(parseSkin({ ...mine, dark: { ...mine.dark, ink: "white" } })).toEqual({ wrong: "dark.ink" });
    expect(parseSkin({ ...mine, sky: ["#ffffff"] })).toEqual({ wrong: "sky" });
    expect(parseSkin({ ...mine, sun: "url(x)" })).toEqual({ wrong: "sun" });
    expect(parseSkin({ ...mine, landscape: "sea" })).toEqual({ wrong: "landscape" });
  });
  it("falls back to the default one when it is gone", () => {
    expect(skinOf("gone").id).toBe("plumage");
    expect(css(skinOf("mine", allSkins([mine])))).toContain("--frame:light-dark(#451a47,#5c2460)");
  });
});
