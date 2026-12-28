// The starling and the landscapes. A starling is a silhouette of one colour; a landscape is drawn from the skin's own
// colours and says how the project is: flying (all well), night (paused), storm (something is wrong) or a letter (you
// are needed). Everything is decoration: the state is always written next to it.

import type { Landscape } from "./skin";

export type Mood = "well" | "paused" | "wrong" | "needs";

/** Facing right: long pointed bill, triangular wings, short square tail. */
export const FLY =
  "M112 1L83 -9C78 -17 67 -21 55 -18C49 -17 43 -14 38 -12C45 -25 47 -40 41 -55C28 -87 2 -117 -46 -146C-44 -118 -41 -96 -36 -74C-32 -52 -34 -32 -44 -14L-53 -10L-88 -14L-90 11L-53 11C-45 14 -37 16 -29 17C-18 33 -11 49 -8 67C-5 84 -4 101 1 124C31 101 49 78 54 53C57 39 54 27 47 18C59 17 73 14 83 7Z";
const SIT = "M151 47L117 33C111 25 101 20 89 22C76 24 67 34 60 48C50 66 37 86 31 108C27 123 23 136 18 149L5 182L22 187L40 155C49 157 60 158 72 156C94 152 110 136 116 114C121 97 119 80 116 66C115 59 117 55 121 51Z";
const DOZE = "M134 88L112 62C113 50 104 41 90 41C74 41 62 52 54 66C44 82 36 98 31 114C27 127 23 138 18 149L5 182L22 187L40 155C50 158 62 159 74 157C98 153 114 138 119 117C121 106 120 95 116 84Z";

const fly = (x: number, y: number, scale: number, turn: number, fill: string) =>
  `<path transform="translate(${x} ${y}) rotate(${turn}) scale(${scale})" d="${FLY}" fill="${fill}"/>`;

/** A starling standing with its feet at (x, y). A letter hangs from the bill by its corner, so it is drawn behind it. */
function perched(x: number, y: number, scale: number, left: boolean, fill: string, how: { asleep?: boolean; letter?: string } = {}) {
  const letter = how.letter
    ? `<g transform="translate(127 41) rotate(9)"><rect width="58" height="40" rx="4" fill="#fffaf0"/><path d="M4 5L29 24L54 5" fill="none" stroke="${how.letter}" stroke-width="3.6" stroke-linejoin="round" stroke-linecap="round"/></g>`
    : "";
  return `<g transform="translate(${x} ${y}) scale(${left ? -scale : scale} ${scale}) translate(-80 -172)"><path d="M72 150L70 170M88 148L90 170M61 171H78M82 171H99" stroke="${fill}" stroke-width="4.4" stroke-linecap="round" fill="none"/>${letter}<path d="${how.asleep ? DOZE : SIT}" fill="${fill}"/></g>`;
}

/** The same "random" number for the same seed: the landscape never jumps between two paints. */
function rnd(n: number) {
  const v = Math.sin(n * 127.1 + 311.7) * 43758.5453;
  return v - Math.floor(v);
}
const blend = (a: string, b: string, pct: number) => `color-mix(in oklab,var(--${a}),var(--${b}) ${pct}%)`;

type Curve = (x: number) => number;
type Point = [number, number];

function pine(x: number, y: number, h: number) {
  const tiers = 5;
  let left = "";
  let right = "";
  for (let i = 0; i < tiers; i++) {
    const t = (i + 1) / tiers;
    const w = h * 0.22 * t + h * 0.03;
    const yy = y - h + h * 0.93 * t;
    const notch = (side: number) => (i < tiers - 1 ? `L${(x + side * w * 0.42).toFixed(1)} ${(yy - h * 0.035).toFixed(1)}` : "");
    right += `L${(x + w).toFixed(1)} ${yy.toFixed(1)}${notch(1)}`;
    left = `${notch(-1)}L${(x - w).toFixed(1)} ${yy.toFixed(1)}${left}`;
  }
  const trunk = (y - h * 0.07).toFixed(1);
  return `M${x} ${(y - h).toFixed(1)}${right}L${(x + h * 0.025).toFixed(1)} ${trunk}V${y + 6}H${(x - h * 0.025).toFixed(1)}V${trunk}${left}Z`;
}

function forest(ground: Curve, h: number, gap: number, seed: number, fill: string) {
  if (!h) return "";
  let d = "";
  for (let x = 0, i = 0; x < 1200; i++) {
    d += pine(+x.toFixed(1), +(ground(x) + 4).toFixed(1), h * (0.62 + 0.6 * rnd(seed + i)));
    x += gap * (0.6 + 0.8 * rnd(seed + i * 3 + 9));
  }
  return `<path d="${d}" fill="${fill}"/>`;
}

/** Mountains under one light: every lit face looks to the same side. */
function ridge(p: Point[], fill: string, lit: string) {
  let faces = "";
  for (let i = 1; i < p.length - 1; i++) {
    const [[, before], [x, y], [u, v]] = [p[i - 1]!, p[i]!, p[i + 1]!];
    if (y >= before || y >= v) continue;
    const [w, h] = [u - x, v - y];
    faces += `M${x} ${y}L${u} ${v}H${(x + w * 0.42).toFixed(1)}L${(x + w * 0.24).toFixed(1)} ${(y + h * 0.6).toFixed(1)}L${(x + w * 0.06).toFixed(1)} ${(y + h * 0.42).toFixed(1)}Z`;
  }
  return `<path d="M${p.map((q) => q.join(" ")).join("L")}V340H0Z" fill="${fill}"/><path d="${faces}" fill="${lit}"/>`;
}

const disc = (x: number, y: number, r: number) => `M${x - r} ${y}A${r} ${r} 0 1 1 ${x + r} ${y}A${r} ${r} 0 1 1 ${x - r} ${y}Z`;

/** Round tops of different size on one flat base. */
const cloud = (x: number, y: number, k: number, fill: string, opacity = 1) =>
  `<path transform="translate(${x} ${y}) scale(${k})" d="M-46 0C-62 0 -64 -22 -47 -24C-48 -42 -24 -49 -15 -36C-6 -60 30 -58 34 -31C46 -41 63 -32 59 -18C74 -18 74 0 60 0Z" fill="${fill}" opacity="${opacity}"/>`;

const wave =
  (base: number, a1: number, w1: number, p1: number, a2 = 0, w2 = 1, p2 = 0): Curve =>
  (x) =>
    base + a1 * Math.sin(x / w1 + p1) + a2 * Math.sin(x / w2 + p2);

function land(f: Curve, fill: string) {
  let d = `M0 ${f(0).toFixed(1)}`;
  for (let x = 20; x <= 1200; x += 20) d += `L${x} ${f(x).toFixed(1)}`;
  return `<path d="${d}V340H0Z" fill="${fill}"/>`;
}

const LEAVES: [number, number, number, number][] = [
  [846, 262, 172, 0.95], [868, 257, 214, 0.8], [874, 262, 140, 0.78], [930, 226, 250, 0.85], [926, 230, 196, 0.85],
  [1018, 296, 100, 0.85], [1020, 294, 160, 0.9], [1146, 226, 262, 0.85], [1143, 232, 208, 0.8],
];

/** The branch comes in from the edge and thins out; leaves sprout from its twigs, all pointing outwards. */
const bough = (wood: string, leaf: string) =>
  `${LEAVES.map(([x, y, r, k]) => `<path transform="translate(${x} ${y}) rotate(${r}) scale(${k})" d="M0 0C9 -14 27 -14 40 0C27 9 9 9 0 0Z" fill="${leaf}"/>`).join("")}<path d="M1210 238C1140 247 1080 250 1010 249C950 248 900 251 842 261C900 257 950 258 1010 262C1080 266 1140 266 1210 262Z" fill="${wood}"/><path d="M968 251C952 246 938 238 928 226M1076 262C1056 270 1036 282 1018 296M1184 246C1166 243 1152 236 1144 226" stroke="${wood}" stroke-width="4.5" fill="none" stroke-linecap="round"/>`;

const PEAKS_FAR: Point[] = [[0, 214], [70, 186], [130, 208], [210, 160], [300, 206], [372, 176], [450, 214], [540, 168], [610, 200], [690, 132], [790, 192], [840, 166], [905, 204], [990, 124], [1085, 196], [1140, 164], [1200, 200]];
const PEAKS_NEAR: Point[] = [[0, 238], [90, 214], [190, 240], [330, 204], [450, 242], [590, 206], [720, 244], [850, 200], [960, 238], [1075, 190], [1200, 236]];
/** Where the starlings fly: the first one leads, larger and nearer. */
export const FLOCK: [number, number, number, number][] = [
  [934, 134, 0.62, -22], [752, 100, 0.34, -16], [1096, 124, 0.3, -20], [672, 146, 0.25, -12], [1030, 50, 0.24, -24], [826, 54, 0.22, -18], [1148, 152, 0.2, -14],
];
const STORM: [number, number, number, number][] = [[700, 34, 1.7, 16], [1150, 40, 2.1, 14], [930, 34, 2, 20], [600, 62, 1.15, 22], [1010, 74, 1.5, 30], [1178, 86, 1.2, 34], [836, 104, 1.75, 46]];

/** The landscape as an SVG; `birds` is how many starlings are at work. It reads the `--scene-*` colours of its frame. */
export function scene(mood: Mood, kind: Landscape, birds = 3): string {
  const [paused, wrong, needs, well] = [mood === "paused", mood === "wrong", mood === "needs", mood === "well"];
  const [far, mid, near, front, dark, bird] = [blend("scene-x", "scene-c", wrong ? 14 : 46), "var(--scene-x)", blend("scene-x", "scene-y", 62), "var(--scene-y)", "var(--scene-z)", "var(--scene-bird)"];
  const [f1, f2, f3] = [wave(250, 9, 120, 1, 5, 47), wave(278, 10, 170, 2.6, 4, 61), wave(306, 8, 210, 0.6, 3, 70)];
  const [sx, sy, sr] = needs ? [1034, 142, 82] : [884, 140, 54];
  const lit = (c: string, t: number) => `color-mix(in oklab,${c},#fff ${paused || wrong ? 9 : t}%)`;
  const glow = (k: number, o: number) => `<path d="${disc(sx, sy, sr * k)}" fill="var(--orb)" opacity="${o}"/>`;
  const stars = () =>
    Array.from({ length: 38 }, (_, i) => [430 + rnd(i) * 760, 10 + rnd(i + 50) * 120, 1 + rnd(i + 90) * 1.3, 0.35 + rnd(i + 7) * 0.6] as const)
      .filter(([x, y]) => Math.hypot(x - 862, y - 78) > 62)
      .map(([x, y, r, o]) => `<circle cx="${x.toFixed(0)}" cy="${y.toFixed(0)}" r="${r.toFixed(1)}" fill="#fff" opacity="${o.toFixed(2)}"/>`)
      .join("");
  const moon = `<path d="${disc(862, 78, 56)}" fill="#fff" opacity=".06"/><path d="M874 40A40 40 0 1 0 900 92A33 33 0 0 1 874 40Z" fill="#fdf3cf"/>`;
  const heaven = paused ? stars() + moon : wrong ? "" : glow(1.72, 0.16) + glow(1.34, 0.26) + glow(1, 1);
  const white = (list: [number, number, number, number][]) => list.map(([x, y, k, o]) => cloud(x, y, k, "#fff", o)).join("");
  const clouds = well
    ? white([[620, 96, 0.8, 0.36], [1120, 78, 0.95, 0.42], [748, 58, 0.5, 0.3]])
    : needs
      ? white([[640, 88, 0.86, 0.36], [806, 54, 0.5, 0.3]])
      : paused
        ? white([[650, 112, 0.8, 0.07], [1010, 60, 0.6, 0.08]])
        : "";
  const [hills, wood] = [kind === "hills", kind === "forest"];
  const veil = blend("scene-x", "scene-c", 18);
  const back = hills
    ? land(wave(196, 20, 150, 0.4, 8, 60), far) + land(wave(226, 16, 120, 2.2, 6, 52), mid)
    : wood
      ? land(wave(188, 14, 190, 1.4, 7, 70), far) + forest(wave(214, 10, 130, 0.6), 44, 15, 400, veil) + land(wave(214, 10, 130, 0.6), veil)
      : ridge(PEAKS_FAR, far, lit(far, 24)) + ridge(PEAKS_NEAR, mid, lit(mid, 15));
  // The bolt starts inside its cloud, which is painted later over its first stretch.
  const bolt = wrong ? `<path transform="translate(836 92) scale(1.12)" d="M4 -22L-24 48H2L-20 120L44 28H16L38 -22Z" fill="var(--sun)"/>` : "";
  const rain = Array.from({ length: 74 }, (_, i) => `M${(600 + rnd(i) * 600) | 0} ${(104 + rnd(i + 31) * 200) | 0}l-7 21`).join("");
  const storm = wrong
    ? `<path d="${rain}" stroke="#fff" stroke-width="1.8" opacity=".3" stroke-linecap="round"/>${STORM.map(([x, y, k, t]) => cloud(x, y, k, `color-mix(in oklab,var(--scene-a),#0b0b17 ${t}%)`)).join("")}`
    : "";
  const branch = well ? "" : bough(blend("scene-z", "scene-bird", 55), wrong || paused ? blend("scene-y", "scene-z", 45) : blend("scene-x", "scene-y", 45));
  const snore =
    '<g fill="none" stroke="#fff" stroke-linecap="round" stroke-linejoin="round" opacity=".85"><path d="M1082 118h14l-14 16h14" stroke-width="3.8"/><path d="M1108 92h10l-10 11.5h10" stroke-width="3.1"/><path d="M1129 72h7.5l-7.5 8.5h7.5" stroke-width="2.6"/></g>';
  const cast = well
    ? FLOCK.slice(0, birds)
        .map(([x, y, s, r]) => fly(x, y, s, r, bird))
        .join("")
    : paused
      ? perched(1030, 251, 1, false, bird, { asleep: true }) + snore
      : wrong
        ? perched(1060, 252, 1, true, bird)
        : perched(1050, 252, 1.1, true, bird, { letter: "var(--sun)" });
  return `<svg viewBox="0 0 1200 330" preserveAspectRatio="xMaxYMax slice" aria-hidden="true">${[
    heaven,
    clouds,
    back,
    forest(f1, hills ? 0 : 34, 13, 1, near) + land(f1, near),
    bolt,
    forest(f2, hills ? 40 : wood ? 78 : 56, hills ? 120 : wood ? 22 : 27, 200, front) + land(f2, front),
    storm,
    land(f3, dark) + forest((x) => f3(x) + 8, wood ? 120 : 86, hills ? 260 : 95, 700, dark),
    branch,
    cast,
  ].join("")}</svg>`;
}
