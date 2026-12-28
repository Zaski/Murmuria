// Skins: a handful of colours from which every colour of the panel is worked out. A skin changes colours and the
// landscape; the letter, the corners and the orange that marks what is happening now are Murmuria's own.

export type Mode = "light" | "dark";
export type Shade = { frame: string; back: string; sheet: string; ink: string; accent: string };
export type Landscape = "peaks" | "hills" | "forest";
export type Skin = {
  id: string;
  name: string;
  light: Shade;
  dark: Shade;
  /** What is going on now is painted with these two. */
  live: [string, string];
  sky: [string, string, string];
  sun: string;
  hills: [string, string, string];
  landscape: Landscape;
};

/** Murmuria's mark: the same in every built-in skin. */
export const BRAND: Record<Mode, string> = { light: "#f2854f", dark: "#ff9b68" };

const shade = (frame: string, back: string, sheet: string, ink: string, accent: string): Shade => ({ frame, back, sheet, ink, accent });

export const SKINS: Skin[] = [
  {
    id: "plumage",
    name: "Plumaje",
    light: shade("#1e1b3d", "#e3e0ed", "#fffefc", "#17142b", "#40359a"),
    dark: shade("#2d2859", "#0b0a16", "#191730", "#f3f1fb", "#b3abff"),
    live: ["#2c2670", "#17626f"],
    sky: ["#3f4f9e", "#8f78bb", "#f6b8a4"],
    sun: "#fff0a8",
    hills: ["#7d5fa6", "#3c3b7a", "#191b45"],
    landscape: "peaks",
  },
  {
    id: "peaks",
    name: "Cumbres",
    light: shade("#451a47", "#f8e1d0", "#fffcf8", "#2c1030", "#a3194e"),
    dark: shade("#5c2460", "#150915", "#2a1229", "#fdf0ea", "#ff9db4"),
    live: ["#5a1d5c", "#b52a50"],
    sky: ["#fbd3b8", "#fde0b4", "#fff0c4"],
    sun: "#fffbe6",
    hills: ["#ee7b3c", "#b02056", "#451a47"],
    landscape: "peaks",
  },
  {
    id: "lavender",
    name: "Lavanda",
    light: shade("#3a2a55", "#ebe0ef", "#fffdfe", "#21162f", "#7a3a92"),
    dark: shade("#4b3770", "#0e0a16", "#1f1830", "#f7f1fb", "#dcaef5"),
    live: ["#4a2f7a", "#a13d78"],
    sky: ["#7a5ab6", "#cf87bd", "#ffc49c"],
    sun: "#fff3d6",
    hills: ["#8a6aa8", "#57437f", "#2a2148"],
    landscape: "hills",
  },
  {
    id: "autumn",
    name: "Otoño",
    light: shade("#33222a", "#f2e4cf", "#fffdf8", "#24171a", "#8f3f12"),
    dark: shade("#4a323a", "#100b0c", "#231a1c", "#fbf3e6", "#ffb27a"),
    live: ["#4b2b3a", "#a34a1c"],
    sky: ["#fbd58c", "#f8bd55", "#fde7bb"],
    sun: "#fff8e2",
    hills: ["#94707a", "#b4561f", "#33222a"],
    landscape: "peaks",
  },
  {
    id: "mist",
    name: "Niebla",
    light: shade("#0c2f3c", "#d8e8ec", "#ffffff", "#0b1f28", "#0b6480"),
    dark: shade("#17475a", "#060f14", "#0f222b", "#edf8fb", "#86dcf2"),
    live: ["#0d4a63", "#17766f"],
    sky: ["#93d2e1", "#b5e4ec", "#e2f6f4"],
    sun: "#ffffff",
    hills: ["#4f9db4", "#1f6a80", "#0a2d3a"],
    landscape: "peaks",
  },
  {
    id: "forest",
    name: "Bosque",
    light: shade("#16352a", "#dfe9dd", "#fefffb", "#10231b", "#1f6b43"),
    dark: shade("#235040", "#08110d", "#13251d", "#f0f8f1", "#93e0b0"),
    live: ["#17503a", "#476c1f"],
    sky: ["#b5dcbc", "#e0ebb6", "#fff2c2"],
    sun: "#fffce8",
    hills: ["#6fa780", "#2f7050", "#123326"],
    landscape: "forest",
  },
];

/* Mixing happens in OKLab, so a tint keeps its hue on the way. */
type Three = [number, number, number];
const toLinear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const toByte = (c: number) => Math.round(255 * Math.min(1, Math.max(0, c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055)));
const linear = (hex: string): Three => [1, 3, 5].map((i) => toLinear(parseInt(hex.slice(i, i + 2), 16) / 255)) as Three;

function lab(hex: string): Three {
  const [r, g, b] = linear(hex);
  const l = Math.cbrt(0.4122 * r + 0.5363 * g + 0.0515 * b);
  const m = Math.cbrt(0.2119 * r + 0.6807 * g + 0.1074 * b);
  const s = Math.cbrt(0.0883 * r + 0.2817 * g + 0.63 * b);
  return [0.2105 * l + 0.7936 * m - 0.0041 * s, 1.978 * l - 2.4286 * m + 0.4506 * s, 0.0259 * l + 0.7828 * m - 0.8087 * s];
}

function hexOf([L, A, B]: Three): string {
  const l = (L + 0.3963 * A + 0.2158 * B) ** 3;
  const m = (L - 0.1056 * A - 0.0639 * B) ** 3;
  const s = (L - 0.0895 * A - 1.2915 * B) ** 3;
  const parts = [4.0767 * l - 3.3077 * m + 0.231 * s, -1.2685 * l + 2.6098 * m - 0.3413 * s, -0.0042 * l - 0.7034 * m + 1.7076 * s];
  return `#${parts.map((c) => toByte(c).toString(16).padStart(2, "0")).join("")}`;
}

/** `a` with `t` (0 to 1) of `b` in it. */
export function mix(a: string, b: string, t: number): string {
  const [p, q] = [lab(a), lab(b)];
  return hexOf([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t, p[2] + (q[2] - p[2]) * t]);
}

function luminance(hex: string): number {
  const [r, g, b] = linear(hex);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** The WCAG contrast between two colours, 1 to 21. */
export function contrast(a: string, b: string): number {
  const [p, q] = [luminance(a) + 0.05, luminance(b) + 0.05];
  return p > q ? p / q : q / p;
}

/** What reads best on a colour: white or the darkest ink. */
export const onColour = (c: string) => (contrast(c, "#ffffff") >= contrast(c, "#17142b") ? "#ffffff" : "#17142b");

/** A text colour as soft as asked that still reads on every surface it may stand on. */
function readable(ink: string, sheet: string, soft: number, on: string[]): string {
  for (let t = soft; t > 0; t -= 0.03) {
    const c = mix(ink, sheet, t);
    if (on.every((s) => contrast(c, s) >= 4.6)) return c;
  }
  return ink;
}

/** A colour pushed towards the ink only as far as it takes to read on every surface. */
function inked(c: string, ink: string, on: string[]): string {
  for (let t = 0; t < 1; t += 0.05) {
    const x = t ? mix(c, ink, t) : c;
    if (on.every((s) => contrast(x, s) >= 4.6)) return x;
  }
  return ink;
}

/** Every colour the style sheet uses, worked out from a skin. */
export function tokens(skin: Skin, mode: Mode): Record<string, string> {
  const c = skin[mode];
  const dark = mode === "dark";
  const sun = BRAND[mode];
  const s2 = mix(c.sheet, c.accent, dark ? 0.09 : 0.075);
  const s3 = mix(c.sheet, c.accent, dark ? 0.22 : 0.18);
  const onFrame = mix(onColour(c.frame), c.frame, 0.04);
  const branch = mix(c.accent, c.sheet, 0.55);
  const state = dark ? { ok: "#5fd6b4", warn: "#ffc278", bad: "#ff9a8b" } : { ok: "#1b7a60", warn: "#8a4a00", bad: "#b3392f" };
  const tint = (x: string) => mix(c.sheet, x, dark ? 0.2 : 0.09);
  const grounds = [c.sheet, s2, c.back];
  // The states on the frame, which is dark in both modes, each with a tint of its own to stand on.
  const onDark = Object.entries({ ok: "#5fd6b4", warn: "#ffc278", bad: "#ff9a8b", busy: sun }).flatMap(([k, x]) => {
    const soft = mix(c.frame, x, 0.16);
    return [[`frame-${k}`, inked(x, onFrame, [c.frame, soft])], [`frame-${k}-soft`, soft]];
  });
  return {
    ...(Object.fromEntries(onDark) as Record<string, string>),
    frame: c.frame,
    "on-frame": onFrame,
    "on-frame-2": mix(onFrame, c.frame, 0.26),
    bg: c.back,
    // The sheet's own colours under names the frame does not take for itself.
    back: c.back,
    ink: c.ink,
    "sheet-3": s3,
    surface: c.sheet,
    "surface-2": s2,
    "surface-3": s3,
    head: mix(c.sheet, c.accent, dark ? 0.24 : 0.2),
    border: mix(c.sheet, c.accent, dark ? 0.26 : 0.2),
    "border-strong": branch,
    text: c.ink,
    "text-2": readable(c.ink, c.sheet, 0.2, [...grounds, s3]),
    "text-3": readable(c.ink, c.sheet, dark ? 0.3 : 0.34, grounds),
    brand: c.accent,
    accent: c.accent,
    "accent-hover": mix(c.accent, c.ink, 0.25),
    "on-accent": onColour(c.accent),
    "accent-soft": s3,
    "accent-text": inked(c.accent, c.ink, [...grounds, s3]),
    sun,
    "on-sun": onColour(sun),
    ok: state.ok,
    "on-ok": dark ? "#0b1f1a" : "#ffffff",
    "ok-soft": tint(state.ok),
    warn: state.warn,
    "warn-soft": tint(state.warn),
    bad: state.bad,
    "bad-soft": tint(state.bad),
    busy: c.accent,
    "busy-soft": s3,
    info: c.accent,
    "info-soft": s3,
    branch,
    "live-1": skin.live[0],
    "live-2": skin.live[1],
    "live-branch": mix("#ffffff", mix(skin.live[0], skin.live[1], 0.2), 0.5),
    "sky-1": skin.sky[0],
    "sky-2": skin.sky[1],
    "sky-3": skin.sky[2],
    "sky-ink": onColour(skin.sky[0]),
    night: mix(skin.sky[0], "#080818", 0.55),
    orb: skin.sun,
    "hill-1": skin.hills[0],
    "hill-2": skin.hills[1],
    "hill-3": skin.hills[2],
    bird: mix(skin.hills[2], "#000000", 0.35),
  };
}

/** The skin as CSS: each colour carries its light and its dark side, so the theme alone chooses. */
export function css(skin: Skin): string {
  const [light, dark] = [tokens(skin, "light"), tokens(skin, "dark")];
  return `:root{${Object.keys(light)
    .map((k) => `--${k}:light-dark(${light[k]},${dark[k]})`)
    .join(";")}}`;
}

const HEX = /^#[0-9a-f]{6}$/i;
const LANDSCAPES: Landscape[] = ["peaks", "hills", "forest"];

/** A skin written by the owner, or why it is not one: the first part that does not fit. */
export function parseSkin(x: unknown): { skin: Skin } | { wrong: string } {
  const o = x as Record<string, unknown>;
  if (typeof x !== "object" || !x) return { wrong: "{}" };
  for (const k of ["id", "name"]) if (typeof o[k] !== "string" || !(o[k] as string).trim()) return { wrong: k };
  if (SKINS.some((s) => s.id === o.id)) return { wrong: "id" };
  for (const m of ["light", "dark"]) {
    const s = (o[m] ?? {}) as Record<string, unknown>;
    for (const k of ["frame", "back", "sheet", "ink", "accent"]) if (!HEX.test(String(s[k]))) return { wrong: `${m}.${k}` };
  }
  for (const [k, n] of [["live", 2], ["sky", 3], ["hills", 3]] as const) {
    const l = o[k];
    if (!Array.isArray(l) || l.length !== n || !l.every((c) => HEX.test(String(c)))) return { wrong: k };
  }
  if (!HEX.test(String(o.sun))) return { wrong: "sun" };
  if (!LANDSCAPES.includes(o.landscape as Landscape)) return { wrong: "landscape" };
  return { skin: x as Skin };
}

/** Where a skin reads badly: a mode's text on its sheet or back, or white on what is under way. */
export function faint(s: Skin): ("light" | "dark" | "live")[] {
  const weak = (m: Mode) => contrast(s[m].ink, s[m].sheet) < 4.5 || contrast(s[m].ink, s[m].back) < 4.5;
  return [...(["light", "dark"] as const).filter(weak), ...(s.live.some((c) => contrast("#ffffff", c) < 4.5) ? (["live"] as const) : [])];
}

/** The built-in skins and the owner's own. */
export function allSkins(own: unknown): Skin[] {
  const mine = Array.isArray(own) ? own.flatMap((x) => ((p) => ("skin" in p ? [p.skin] : []))(parseSkin(x))) : [];
  return [...SKINS, ...mine];
}

export const skinOf = (id: unknown, all: Skin[] = SKINS): Skin => all.find((s) => s.id === id) ?? SKINS[0]!;

/** Paint the window with a skin. The colours are kept for the next first paint (see index.html). */
export function applySkin(skin: Skin) {
  const text = css(skin);
  let tag = document.getElementById("skin") as HTMLStyleElement | null;
  if (!tag) {
    tag = document.createElement("style");
    tag.id = "skin";
    document.head.append(tag);
  }
  if (tag.textContent !== text) tag.textContent = text;
  try {
    localStorage.setItem("murmuria.skin.css", text);
  } catch {
    // Without storage the page paints the default first.
  }
}
