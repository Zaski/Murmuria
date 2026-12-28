// What a card says without opening it. A mark shows only when it has something to say, and each one carries its
// meaning in words: a tooltip for the pointer and a name for a screen reader.

import { Fragment } from "react";
import type { CardState, Leg, OwnerCard, Way } from "./api";
import { count, est, fmt, t, tx } from "./i18n";
import { FLY } from "./scene";

const PATHS = {
  plan: "M5 6h2M5 12h2M5 18h2M11 6h8M11 12h8M11 18h8",
  build: "M14.5 5.5a4.5 4.5 0 0 0-5.8 5.8L3.5 16.500l4 4 5.200-5.200a4.500 4.500 0 0 0 5.800-5.800l-3 3-3-.9-.9-3z",
  quality: "M2.5 12s3.500-6.500 9.500-6.500 9.500 6.500 9.500 6.500-3.500 6.500-9.500 6.500S2.500 12 2.500 12zM12 14.800a2.800 2.800 0 1 0 0-5.600 2.800 2.800 0 0 0 0 5.600z",
  security: "M12 3l7.5 2.800v5.400c0 4.700-3.100 8.200-7.500 9.800-4.400-1.600-7.500-5.100-7.500-9.800V5.800z",
  told: "M4 10v4h3l7 4.500v-13L7 10zM17.500 9.500a4 4 0 0 1 0 5",
  again: "M20 11a8 8 0 1 0-2.300 6.300M20 5v6h-6",
  after: "M5 4v7a4 4 0 0 0 4 4h10M15 11l4 4-4 4",
  opens: "M5 20v-6a4 4 0 0 1 4-4h10M15 6l4 4-4 4M5 14V4",
  time: "M12 20.500a8.500 8.500 0 1 0 0-17 8.500 8.500 0 0 0 0 17zM12 7.500V12l3 2",
  cost: "M12 9.500c4.140 0 7.500-1.340 7.500-3s-3.360-3-7.500-3-7.500 1.340-7.500 3 3.360 3 7.500 3zM4.500 6.500v11c0 1.700 3.400 3 7.500 3s7.500-1.300 7.500-3v-11M4.500 12c0 1.700 3.400 3 7.500 3s7.500-1.300 7.500-3",
  small: "M13 3L5 13.500h6L10 21l9-11.500h-6z",
  running: "M8 5l10 7-10 7z",
  needs_you: "M4 5h16v11H11l-4.500 4V16H4z",
  next: "M5 6l6 6-6 6M13 6l6 6-6 6",
  waiting: "M7 4h10M7 20h10M8 4c0 5 8 6 8 8s-8 3-8 8M16 4c0 5-8 6-8 8s8 3 8 8",
  paused: "M9 6v12M15 6v12",
  done: "M5 12.500l4.500 4.500L19 7.500",
  dropped: "M6 6l12 12M18 6L6 18",
  house: "M4 20V8l8-4 8 4v12M9 20v-6h6v6",
  compass: "M12 20.500a8.500 8.500 0 1 0 0-17 8.500 8.500 0 0 0 0 17zM15.500 8.500l-2 5-5 2 2-5z",
  sliders: "M5 8h8M17 8h2M5 16h2M11 16h8M15 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM9 18a2 2 0 1 0 0-4 2 2 0 0 0 0 4z",
  star: "M12 3.500l2.600 5.400 5.900.8-4.300 4.100 1 5.900-5.200-2.800-5.200 2.800 1-5.900-4.300-4.100 5.900-.8z",
  shield: "M12 3l7.500 2.800v5.400c0 4.700-3.100 8.200-7.500 9.800-4.400-1.600-7.500-5.100-7.500-9.800V5.800z",
  bolt: "M13 3L5 13.500h6L10 21l9-11.500h-6z",
  open: "M14 4h6v6M20 4l-7 7M10 20H4v-6M4 20l7-7",
} as const;
export type GlyphName = keyof typeof PATHS;

export function Glyph({ name, size = 16 }: { name: GlyphName; size?: number }) {
  return (
    <svg className="glyph" viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      <path d={PATHS[name]} />
    </svg>
  );
}

/** The flying starling, one colour: whatever the text around it has. */
export function Bird({ size = 18 }: { size?: number }) {
  return (
    <svg className="bird" viewBox="-110 -160 240 300" width={size} height={size} aria-hidden="true">
      <path transform="rotate(-20)" d={FLY} fill="currentColor" />
    </svg>
  );
}

/** One fact as an icon with, at most, a figure. */
export function Mark({ icon, value, says, tone = "" }: { icon: GlyphName | "bird"; value?: string | number; says: string; tone?: "" | "on" | "warn" }) {
  return (
    <span className={`mark ${tone}`} title={says}>
      {icon === "bird" ? <Bird /> : <Glyph name={icon} />}
      {value !== undefined && <b aria-hidden="true">{value}</b>}
      <span className="sr-only">{says}</span>
    </span>
  );
}

export const LEGS = ["plan", "build", "quality", "security", "told"] as const satisfies (keyof Way)[];

/** The way of a feature through the company: shared out, built, checked, secured and told to the owner. */
export function WayMarks({ way }: { way: Way }) {
  const says = (k: (typeof LEGS)[number], leg: Leg) => `${tx(`way.${k}`)}: ${tx(`leg.${leg}`)}`;
  return (
    <span className="way" role="img" aria-label={LEGS.map((k) => says(k, way[k])).join(". ")}>
      {LEGS.map((k) => (
        <i key={k} className={way[k]} title={says(k, way[k])}>
          <Glyph name={k} size={15} />
        </i>
      ))}
    </span>
  );
}

/** How many of its orders are done, as a ring that closes. */
export function Ring({ done, total }: { done: number; total: number }) {
  if (total === 0) return null;
  const round = 2 * Math.PI * 15;
  const says = fmt("card.orders", { done, total });
  return (
    <span className={total > 9 ? "ring wide" : "ring"} role="img" aria-label={says} title={says}>
      <svg viewBox="0 0 36 36" aria-hidden="true">
        <circle cx="18" cy="18" r="15" />
        {done > 0 && <circle className="v" cx="18" cy="18" r="15" strokeDasharray={`${((round * done) / total).toFixed(1)} ${round.toFixed(1)}`} />}
      </svg>
      <b aria-hidden="true">
        {done}/{total}
      </b>
    </span>
  );
}

/** Minutes as the shortest honest figure. */
export const span = (minutes: number) => (minutes < 60 ? fmt("card.minutes", { n: minutes }) : fmt("card.hours", { n: Math.round(minutes / 60) }));

/** The facts of a card that say something: nothing shows for a zero. */
export function Marks({ card: c, title }: { card: OwnerCard; title: (id: number) => string }) {
  const names = (ids: number[]) => ids.map(title).join(", ");
  const open = !["done", "dropped"].includes(c.state);
  const marks = [
    c.starlings > 0 && <Mark icon="bird" value={c.starlings} says={count("card.starlings", c.starlings)} tone="on" />,
    open && c.waits_for.length > 0 && <Mark icon="after" value={c.waits_for.length} says={fmt("card.waitsFor", { names: names(c.waits_for) })} tone="warn" />,
    open && c.unlocks.length > 0 && <Mark icon="opens" value={c.unlocks.length} says={fmt("card.unlocks", { names: names(c.unlocks) })} />,
    c.small && <Mark icon="small" says={t("card.small")} />,
    c.redone > 0 && <Mark icon="again" value={c.redone} says={count("card.redone", c.redone)} tone={c.redone > 4 ? "warn" : ""} />,
    c.minutes > 0 && <Mark icon="time" value={span(c.minutes)} says={fmt("card.time", { time: span(c.minutes) })} />,
    c.cost_usd >= 0.5 && <Mark icon="cost" value={est(c.cost_usd)} says={fmt("card.cost", { usd: est(c.cost_usd), paid: est(c.paid_usd) })} />,
  ];
  return marks.map((m, i) => m && <Fragment key={i}>{m}</Fragment>);
}

export function StateMark({ state }: { state: CardState }) {
  return (
    <span className={`state-mark ${state}`} aria-hidden="true">
      <Glyph name={state} size={19} />
    </span>
  );
}
