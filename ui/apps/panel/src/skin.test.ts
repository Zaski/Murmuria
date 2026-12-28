import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync } from "node:fs";
import { allSkins, BRAND, contrast, css, faint, type Mode, parseSkin, SKINS, skinOf, tokens } from "./skin";

const MODES: Mode[] = ["light", "dark"];

describe("the built-in skins", () => {
  it.each(SKINS.flatMap((s) => MODES.map((m) => [s.name, m, s] as const)))("%s reads well in %s", (_n, mode, skin) => {
    const c = tokens(skin, mode);
    const pairs: [string, string][] = [
      ["text", "bg"], ["text", "surface"], ["text", "surface-3"], ["text-2", "surface-2"], ["text-2", "bg"], ["text-2", "surface-3"],
      ["text", "band"], ["text-2", "band"], ["text", "band-2"], ["ink-2", "band"], ["text-3", "surface"], ["text-3", "surface-2"], ["text-3", "bg"], ["on-frame", "frame"], ["on-frame-2", "frame"], ["on-accent", "accent"],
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
  it("says where it would read badly", () => {
    for (const s of SKINS) expect(faint(s), s.name).toEqual([]);
    expect(faint({ ...mine, light: { ...mine.light, ink: "#cccccc" }, live: ["#ffff00", mine.live[1]] })).toEqual(["light", "live"]);
  });
  it("falls back to the default one when it is gone", () => {
    expect(skinOf("gone").id).toBe("plumage");
    expect(css(skinOf("mine", allSkins([mine])))).toContain("--frame:light-dark(#7a1f52,#40143a)");
  });
});

describe("the panel's own files", () => {
  // Black and white only lighten or darken what the skin gives; the landscape mixes the skin's colours with its own night.
  const NEUTRAL = /^#(f{3}|f{6}|0{3}|0{6}|f{6}[0-9a-f]{2}|0{3}[0-9a-f])$/i;
  const files = readdirSync(__dirname).filter((f) => /\.(tsx?|css)$/.test(f) && !/\.test\.|^(skin|scene|i18n)\.ts$/.test(f));
  it.each(files)("%s writes no colour of its own", (f) => {
    const found = readFileSync(`${__dirname}/${f}`, "utf8")
      .split("\n")
      .filter((l) => !/--scene-/.test(l))
      .flatMap((l) => l.match(/#[0-9a-f]{3,8}\b|\brgba?\([^)]*\)|\bhsla?\([^)]*\)/gi) ?? [])
      .filter((c) => c.startsWith("#") ? !NEUTRAL.test(c) && !/^#\d+$/.test(c) : true);
    expect(found).toEqual([]);
  });
});
