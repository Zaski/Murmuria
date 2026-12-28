// A page with several parts: upright tabs on the left, each fused to the block it opens. In a narrow window the list
// folds behind the name of the open part.
import { type ReactNode, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { t } from "./i18n";
import { Icon } from "./icons";

export type Part = {
  key: string;
  title: string;
  /** What there is inside, in a few words. */
  note?: ReactNode;
  icon?: ReactNode;
  /** A number or a mark at the end of the tab. */
  end?: ReactNode;
  /** Dimmed: it is there but it does not count now. */
  off?: boolean;
  /** Draws the tab as a link, for a part with its own address; without it, `onOpen` gets its key. */
  link?: (tab: TabLink) => ReactNode;
};
/** What a tab gives to its link: the page says which one is open, so the router marks none by itself. */
export type TabLink = { className: string; children: ReactNode } & typeof UNMARKED;
const UNMARKED = { activeProps: { className: "" }, activeOptions: { exact: true, includeHash: true } };
export type PartGroup = { key: string; title?: string; parts: Part[]; /** Starts closed unless its part is open. */ folded?: boolean };

const CHANGED = "murmuria:part";
const read = () => decodeURIComponent(window.location.hash.slice(1));
function watch(changed: () => void) {
  const on = ["popstate", "hashchange", CHANGED];
  for (const e of on) window.addEventListener(e, changed);
  return () => {
    for (const e of on) window.removeEventListener(e, changed);
  };
}
/** Tells every page with parts that the address changed (the router does it without an event of its own). */
export const partChanged = () => window.dispatchEvent(new Event(CHANGED));

/** The open part of a page, kept after the `#` of its address, so a link can name it and going back finds it. */
export function usePart(keys: string[], first: string): [string, (key: string) => void] {
  const named = useSyncExternalStore(watch, read);
  const go = (key: string) => {
    window.history.replaceState(window.history.state, "", `#${encodeURIComponent(key)}`);
    partChanged();
  };
  return [keys.includes(named) ? named : first, go];
}

export function Side(props: {
  label: string;
  groups: PartGroup[];
  open: string | null;
  onOpen?: (key: string) => void;
  /** Above the tabs: what makes a new part, or finds one. */
  top?: ReactNode;
  children: ReactNode;
  /** The list put away, so the open part takes the whole width. */
  wide?: boolean;
  className?: string;
}) {
  const { groups, open } = props;
  const [picking, setPicking] = useState(false);
  const list = useRef<HTMLElement>(null);
  const page = useRef<HTMLDivElement>(null);
  const shown = groups.flatMap((g) => g.parts).find((p) => p.key === open);
  // Another part starts at its top, and its tab is in sight.
  useEffect(() => {
    setPicking(false);
    page.current?.scrollTo?.({ top: 0 });
    list.current?.querySelector(".vtab.active")?.scrollIntoView?.({ block: "nearest" });
  }, [open]);
  return (
    <div className={`side ${props.wide ? "wide" : ""} ${picking ? "picking" : ""} ${props.className ?? ""}`}>
      <button className="side-pick" aria-expanded={picking} onClick={() => setPicking(!picking)}>
        <Icon name="menu" size={18} /> <span>{shown?.title ?? props.label}</span> <Icon name="down" size={16} />
      </button>
      <nav className="side-list" aria-label={props.label} ref={list}>
        {props.top && <div className="side-top">{props.top}</div>}
        {groups.map((g) => g.parts.length > 0 && <Group key={g.key} g={g} open={open} onOpen={props.onOpen} />)}
      </nav>
      <div className="side-page" ref={page}>
        {props.children}
      </div>
    </div>
  );
}

function Group({ g, open, onOpen }: { g: PartGroup; open: string | null; onOpen?: (key: string) => void }) {
  const [picked, setPicked] = useState<boolean | null>(null);
  const unfolded = picked ?? (!g.folded || g.parts.some((p) => p.key === open));
  return (
    <section className="side-group" aria-label={g.title}>
      {g.title &&
        (g.folded ? (
          <button className="side-title" aria-expanded={unfolded} onClick={() => setPicked(!unfolded)}>
            {g.title} <span className="count">{g.parts.length}</span> <Icon name={unfolded ? "down" : "right"} size={14} />
          </button>
        ) : (
          <h3 className="side-title">{g.title}</h3>
        ))}
      {unfolded &&
        g.parts.map((p) => {
          const active = p.key === open;
          const className = `vtab ${active ? "active" : ""} ${p.off ? "off" : ""}`;
          const inside = (
            <>
              {p.icon}
              <span className="vtab-text">
                <span className="name">{p.title}</span>
                {p.note && <small>{p.note}</small>}
              </span>
              {p.end}
            </>
          );
          if (p.link) return <span key={p.key} className="vtab-slot">{p.link({ className, children: inside, ...UNMARKED })}</span>;
          return (
            <button key={p.key} className={className} aria-current={active ? "page" : undefined} data-part={p.key} onClick={() => onOpen?.(p.key)}>
              {inside}
            </button>
          );
        })}
    </section>
  );
}

/** The top of an open part: its name, what it is about in one line, and what can be done with it. */
export function SideHead({ title, note, icon, children }: { title: string; note?: ReactNode; icon?: ReactNode; children?: ReactNode }) {
  return (
    <header className="side-head">
      {icon}
      <div>
        <h2>{title}</h2>
        {note && <p>{note}</p>}
      </div>
      {children && <div className="side-acts">{children}</div>}
    </header>
  );
}

/** A long list that shows its first lines, with the rest one press away. */
export function useCut<T>(all: T[], step = 25): { shown: T[]; more: ReactNode } {
  const [n, setN] = useState(step);
  const left = all.length - n;
  return {
    shown: all.slice(0, n),
    more:
      left > 0 ? (
        <button className="more" onClick={() => setN(n + step * 2)}>
          {t("side.more")} <span className="count">{left}</span>
        </button>
      ) : null,
  };
}
