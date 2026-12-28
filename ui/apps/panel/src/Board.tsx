// The board: one card per feature. What runs comes first and large, what goes next in its order, and what waits or is
// paused behind. A card opens where it is and grows into its panel.

import { useNavigate } from "@tanstack/react-router";
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { CardState, Department, Objective, OwnerBoard, OwnerCard } from "./api";
import { Face } from "./Avatar";
import { CardPanel, type PanelTab } from "./CardPanel";
import { nowLine, orderState, STATES, useBoard } from "./cards";
import { Glyph, type GlyphName, Marks, Ring, StateMark, WayMarks } from "./glyphs";
import { ago, count, fmt, t, tx } from "./i18n";
import { deptHue, useDepartments } from "./people";
import { StuckBlock } from "./Today";

type View = "list" | "columns" | "map";
const VIEWS: View[] = ["list", "columns", "map"];
const VIEW_KEY = "murmuria.board.view";

type Shown = {
  board: OwnerBoard;
  departments?: Department[];
  title: (id: number) => string;
  open: (id: number, from: Element | null, tab?: PanelTab) => void;
};

export function Board({ id, task }: { id: number; task?: number }) {
  const [archive, setArchive] = useState(false);
  const q = useBoard(id, archive);
  const departments = useDepartments(id).data?.departments;
  const [view, setView] = useState<View>(() => (VIEWS.includes(localStorage.getItem(VIEW_KEY) as View) ? (localStorage.getItem(VIEW_KEY) as View) : "list"));
  const [by, setBy] = useState<"now" | "objective">("now");
  const [size, setSize] = useState<"" | "feature" | "small">("");
  const [find, setFind] = useState("");
  const [only, setOnly] = useState<CardState | null>(null);
  const [panel, setPanel] = useState<{ id: number; from: Element | null; tab: PanelTab } | null>(null);
  const navigate = useNavigate();
  const open = useCallback<Shown["open"]>((card, from, tab = "summary") => setPanel({ id: card, from, tab }), []);
  const board = q.data;
  // A link to a feature, or to one of its orders, opens its panel once the board is here.
  const followed = useRef<number | undefined>(undefined);
  useEffect(() => {
    if (!board || task === undefined || followed.current === task) return;
    followed.current = task;
    const card = board.cards.find((c) => c.id === task || c.orders.some((o) => o.id === task));
    if (card) open(card.id, null);
    else if (!archive) {
      followed.current = undefined;
      setArchive(true);
    }
  }, [board, task, open, archive]);
  const list = useMemo(() => {
    const words = find.trim().toLowerCase();
    return (board?.cards ?? []).filter(
      (c) =>
        (!words || `${c.title} ${c.orders.map((o) => o.title).join(" ")} #${c.id}`.toLowerCase().includes(words)) &&
        (!size || (size === "small") === c.small) &&
        (!only || c.state === only),
    );
  }, [board, find, size, only]);
  if (!board) return null;
  const title = (n: number) => board.cards.find((c) => c.id === n)?.title ?? `#${n}`;
  const shown: Shown = { board, departments, title, open };
  const plain = !find.trim() && !size && !only;
  const close = () => {
    setPanel(null);
    if (task !== undefined) void navigate({ to: "/p/$projectId/$tab", params: { projectId: String(id), tab: "board" }, search: {}, replace: true, resetScroll: false });
  };
  const chosen = panel && board.cards.find((c) => c.id === panel.id);
  return (
    <div className="work">
      <div className="work-bar">
        <div className="segmented" role="radiogroup" aria-label={t("board.view")}>
          {VIEWS.map((v) => (
            <button
              key={v}
              role="radio"
              aria-checked={view === v}
              className={view === v ? "on" : ""}
              onClick={() => {
                setView(v);
                localStorage.setItem(VIEW_KEY, v);
              }}
            >
              {tx(`board.view.${v}`)}
            </button>
          ))}
        </div>
        <span className="grow" />
        {view === "list" && (
          <select value={by} onChange={(e) => setBy(e.target.value as typeof by)} aria-label={t("board.group")}>
            <option value="now">{t("board.group.now")}</option>
            <option value="objective">{t("board.group.objective")}</option>
          </select>
        )}
        <select value={size} onChange={(e) => setSize(e.target.value as typeof size)} aria-label={t("board.size")}>
          <option value="">{t("board.size.all")}</option>
          <option value="feature">{t("board.size.feature")}</option>
          <option value="small">{t("board.size.small")}</option>
        </select>
        <input type="search" value={find} onChange={(e) => setFind(e.target.value)} placeholder={t("board.find")} aria-label={t("board.find")} />
      </div>
      <PulseRow board={board} only={only} onPick={(s) => setOnly(only === s ? null : s)} />
      <StuckBlock cards={list} project={id} onOpen={open} />
      {board.cards.length === 0 ? (
        <p className="block empty-line">{t("board.empty")}</p>
      ) : list.length === 0 ? (
        <p className="block empty-line">{t("board.noMatch")}</p>
      ) : view === "columns" ? (
        <Columns list={list} shown={shown} plain={plain} />
      ) : view === "map" ? (
        <WorkMap list={list.filter((c) => !["done", "dropped"].includes(c.state))} shown={shown} />
      ) : by === "objective" ? (
        <ByObjective list={list} shown={shown} plain={plain} />
      ) : (
        <NowList list={list} shown={shown} plain={plain} />
      )}
      <button className="more on-back" aria-expanded={archive} onClick={() => setArchive(!archive)}>
        {archive ? t("board.archive.close") : t("board.archive.open")}
      </button>
      {panel && chosen && (
        <CardPanel key={panel.id} project={id} card={chosen} board={board} departments={departments} from={panel.from} start={panel.tab} onOpen={open} onClose={close} />
      )}
    </div>
  );
}

/** How everything is at a glance; each count filters the board. */
function PulseRow({ board, only, onPick }: { board: OwnerBoard; only: CardState | null; onPick: (s: CardState) => void }) {
  return (
    <div className="pulse block">
      {STATES.filter((s) => s !== "dropped").map((s) => {
        const n = board.pulse[s as keyof OwnerBoard["pulse"]];
        return (
          <button key={s} className={`beat ${s} ${n > 0 ? "" : "none"}`} aria-pressed={only === s} title={tx(`pulse.${s}.hint`)} onClick={() => onPick(s)}>
            <StateMark state={s} />
            <b>{n}</b>
            <span>{tx(`pulse.${s}`)}</span>
          </button>
        );
      })}
    </div>
  );
}

/** A list cut at a few, with a button for the rest. */
function Cut<T>({ all, at, whole, children }: { all: T[]; at: number; whole: boolean; children: (x: T, i: number) => ReactNode }) {
  const [more, setMore] = useState(false);
  const list = whole || more ? all : all.slice(0, at);
  return (
    <>
      {list.map(children)}
      {list.length < all.length && (
        <button className="more" onClick={() => setMore(true)}>
          {fmt("board.more", { n: all.length - list.length })}
        </button>
      )}
    </>
  );
}

function BlockHead({ state, title, n, note }: { state?: CardState; title: string; n?: number; note?: ReactNode }) {
  return (
    <header className="block-head">
      {state && <StateMark state={state} />}
      <h2>{title}</h2>
      {n !== undefined && <span className="count">{n}</span>}
      {note && <span className="note">{note}</span>}
    </header>
  );
}

/** Who put the queue in order: the head of Product. */
function QueueFace({ departments }: { departments: Department[] | undefined }) {
  const d = departments?.find((x) => x.key === "product");
  return d ? <Face head={d.head} portrait={d.portrait} hue={deptHue(d.key)} size={28} /> : null;
}

function NowList({ list, shown, plain }: { list: OwnerCard[]; shown: Shown; plain: boolean }) {
  const of = (s: CardState) => list.filter((c) => c.state === s);
  const group = (s: CardState, cut: number, numbered = false) => {
    const all = of(s);
    if (all.length === 0) return null;
    return (
      <section className="block" key={s}>
        <BlockHead state={s} title={tx(`card.group.${s}`)} n={all.length} note={s === "next" ? t("board.inOrder") : undefined} />
        {s === "next" && shown.board.ordered?.why && (
          <p className="queue-why">
            <QueueFace departments={shown.departments} />
            <span>{shown.board.ordered.why}</span>
            <time>{ago(shown.board.ordered.created_at)}</time>
          </p>
        )}
        <Cut all={all} at={cut} whole={!plain}>
          {(c) => <Row key={c.id} card={c} shown={shown} numbered={numbered} />}
        </Cut>
      </section>
    );
  };
  const pair = [group("waiting", 3), group("paused", 3)].filter(Boolean);
  return (
    <>
      {of("running").map((c) => (
        <Live key={c.id} card={c} shown={shown} />
      ))}
      {group("needs_you", 9)}
      {group("next", 5, true)}
      {pair.length === 2 ? <div className="duo">{pair}</div> : pair}
      {group("done", 4)}
      {group("dropped", 4)}
    </>
  );
}

function ObjectiveMark({ card, board }: { card: OwnerCard; board: OwnerBoard }) {
  const o = board.objectives.find((x) => x.id === card.objective);
  if (!o) return <StateMark state={card.state} />;
  const says = fmt("card.objective", { title: o.title });
  return (
    <span className="goal" title={says}>
      <Glyph name={o.icon as GlyphName} />
      <span className="sr-only">{says}</span>
    </span>
  );
}

const Grow = () => (
  <span className="grow-mark" aria-hidden="true">
    <Glyph name="open" size={15} />
  </span>
);

/** One feature in a line: what it is, how it goes and what matters of it. */
function Row({ card: c, shown, numbered }: { card: OwnerCard; shown: Shown; numbered?: boolean }) {
  const line = numbered ? c.summary || nowLine(c, shown.board, shown.departments) : nowLine(c, shown.board, shown.departments);
  return (
    <button className={`row-card ${c.state}`} data-card={c.id} aria-haspopup="dialog" onClick={(e) => shown.open(c.id, e.currentTarget)}>
      {numbered ? <span className="place">{c.place}</span> : <ObjectiveMark card={c} board={shown.board} />}
      <span className="row-body">
        <span className="name">{c.title}</span>
        <span className="line">{line}</span>
        <span className="marks">
          {c.total_orders > 0 && c.state !== "done" && <WayMarks way={c.way} />}
          <Marks card={c} title={shown.title} />
        </span>
      </span>
      <Ring done={c.done_orders} total={c.total_orders} />
      <Grow />
    </button>
  );
}

/** What runs now, with its orders in view. */
function Live({ card: c, shown }: { card: OwnerCard; shown: Shown }) {
  const done = c.orders.filter((o) => o.state === "done");
  const left = c.orders.filter((o) => o.state !== "done");
  const lit = left.findIndex((o) => o.state === "running") + (done.length > 0 ? 1 : 0);
  const rows = [
    ...(done.length > 0 ? [{ key: "done", mark: "done", title: count("card.ordersDone", done.length), state: t("card.seeAll") }] : []),
    ...left.map((o) => ({ key: String(o.id), mark: o.state, title: o.title, state: orderState(o, c, shown.departments) })),
  ];
  return (
    <button className="live block" data-card={c.id} aria-haspopup="dialog" onClick={(e) => shown.open(c.id, e.currentTarget)}>
      <span className="live-head">
        <span>
          <span className="tag">{tx("card.state.running")}</span>
          <span className="name">{c.title}</span>
          <span className="line">{nowLine(c, shown.board, shown.departments)}</span>
        </span>
        {c.total_orders > 0 && (
          <span className="figure">
            <b>{c.done_orders}</b>
            <span>{fmt("card.ofOrders", { total: c.total_orders })}</span>
          </span>
        )}
      </span>
      <span className="marks">
        <WayMarks way={c.way} />
        <Marks card={c} title={shown.title} />
      </span>
      <span className="twigs">
        {rows.map((r, i) => (
          <span key={r.key} className={`twig ${i === lit && r.mark === "running" ? "lit" : ""}`}>
            <span className="leaf">
              <i className={`dot ${r.mark}`} />
              <span>{r.title}</span>
              <span className="line">{r.state}</span>
            </span>
          </span>
        ))}
      </span>
    </button>
  );
}

function Columns({ list, shown, plain }: { list: OwnerCard[]; shown: Shown; plain: boolean }) {
  return (
    <div className="columns">
      {STATES.map((s) => {
        const all = list.filter((c) => c.state === s);
        if (all.length === 0) return null;
        return (
          <section key={s} className="block column">
            <BlockHead state={s} title={tx(`card.group.${s}`)} n={all.length} />
            <Cut all={all} at={6} whole={!plain}>
              {(c) => (
                <button key={c.id} className={`col-card ${s === "running" ? "live" : ""}`} data-card={c.id} aria-haspopup="dialog" onClick={(e) => shown.open(c.id, e.currentTarget)}>
                  <span className="col-top">
                    <ObjectiveMark card={c} board={shown.board} />
                    <span className="name">{c.title}</span>
                    <Ring done={c.done_orders} total={c.total_orders} />
                  </span>
                  <span className="line">{nowLine(c, shown.board, shown.departments)}</span>
                  <span className="marks">
                    {c.total_orders > 0 && s !== "done" && <WayMarks way={c.way} />}
                    <Marks card={c} title={shown.title} />
                  </span>
                </button>
              )}
            </Cut>
          </section>
        );
      })}
    </div>
  );
}

function ByObjective({ list, shown, plain }: { list: OwnerCard[]; shown: Shown; plain: boolean }) {
  const groups: (Objective | null)[] = [...shown.board.objectives, null];
  return (
    <>
      {groups.map((o) => {
        const all = list.filter((c) => c.objective === (o?.id ?? null) && c.state !== "dropped");
        if (all.length === 0) return null;
        const done = all.filter((c) => c.state === "done").length;
        const lit = all.findIndex((c) => c.state === "running");
        return (
          <section key={o?.id ?? 0} className="block">
            <BlockHead title={o?.title ?? t("board.noObjective")} n={all.length} note={done > 0 ? fmt("board.objectiveDone", { done, total: all.length }) : undefined} />
            <div className="twigs wide">
              <Cut all={all} at={5} whole={!plain}>
                {(c, i) => (
                  <div key={c.id} className={`twig ${i === lit ? "lit" : ""}`}>
                    <Row card={c} shown={shown} />
                  </div>
                )}
              </Cut>
            </div>
          </section>
        );
      })}
    </>
  );
}

// ---- The map: what each feature lets go on --------------------------------------------------------------------------

/** Each feature's column: as far right as its longest chain of earlier ones, and as close as it can be to what follows. */
export function mapColumns(list: OwnerCard[]): Map<number, number> {
  const by = new Map(list.map((c) => [c.id, c]));
  const depth = new Map<number, number>();
  const before = (c: OwnerCard) => c.waits_for.filter((w) => by.has(w));
  const visit = (c: OwnerCard, seen: Set<number>): number => {
    const known = depth.get(c.id);
    if (known !== undefined) return known;
    if (seen.has(c.id)) return 0;
    seen.add(c.id);
    const d = Math.max(-1, ...before(c).map((w) => visit(by.get(w)!, seen))) + 1;
    depth.set(c.id, d);
    return d;
  };
  for (const c of list) visit(c, new Set());
  const after = (id: number) => list.filter((c) => c.waits_for.includes(id));
  const out = new Map<number, number>();
  for (const c of [...list].sort((a, b) => depth.get(b.id)! - depth.get(a.id)!)) {
    const next = after(c.id).map((x) => out.get(x.id) ?? depth.get(x.id)!);
    out.set(c.id, next.length > 0 ? Math.max(depth.get(c.id)!, Math.min(...next) - 1) : depth.get(c.id)!);
  }
  return out;
}

type Wire = { from: number; to: number; d: string; lit: boolean };

function WorkMap({ list, shown }: { list: OwnerCard[]; shown: Shown }) {
  const box = useRef<HTMLDivElement>(null);
  const [wires, setWires] = useState<{ w: number; h: number; list: Wire[] }>({ w: 0, h: 0, list: [] });
  const [near, setNear] = useState<number | null>(null);
  const columns = useMemo(() => mapColumns(list), [list]);
  const linked = (c: OwnerCard) => c.waits_for.some((w) => columns.has(w)) || list.some((x) => x.waits_for.includes(c.id));
  const wide = Math.max(0, ...columns.values()) + 1;
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const draw = () => {
      const r = el.getBoundingClientRect();
      const at = (id: number) => {
        const b = el.querySelector(`[data-node="${id}"]`)?.getBoundingClientRect();
        return b && { left: b.left - r.left + el.scrollLeft, right: b.right - r.left + el.scrollLeft, y: b.top - r.top + b.height / 2 };
      };
      const next: Wire[] = [];
      for (const c of list)
        for (const w of c.waits_for) {
          const [a, b] = [at(w), at(c.id)];
          if (!a || !b) continue;
          const turn = b.left - 22;
          const down = b.y > a.y ? 1 : -1;
          const k = Math.min(13, Math.abs(b.y - a.y) / 2);
          const d =
            Math.abs(b.y - a.y) < 2
              ? `M${a.right} ${a.y}H${b.left}`
              : `M${a.right} ${a.y}H${turn - k}Q${turn} ${a.y} ${turn} ${a.y + down * k}V${b.y - down * k}Q${turn} ${b.y} ${turn + k} ${b.y}H${b.left}`;
          next.push({ from: w, to: c.id, d, lit: list.find((x) => x.id === w)?.state === "running" });
        }
      setWires({ w: el.scrollWidth, h: el.scrollHeight, list: next.sort((x, y) => Number(x.lit) - Number(y.lit)) });
    };
    draw();
    const watch = new ResizeObserver(draw);
    watch.observe(el);
    return () => watch.disconnect();
  }, [list]);
  const chain = useMemo(() => {
    if (near === null) return null;
    const all = new Set([near]);
    const up = (id: number): void => list.find((c) => c.id === id)?.waits_for.forEach((w) => all.has(w) || (all.add(w), up(w)));
    const down = (id: number): void => list.forEach((c) => c.waits_for.includes(id) && !all.has(c.id) && (all.add(c.id), down(c.id)));
    up(near);
    down(near);
    return all;
  }, [near, list]);
  const node = (c: OwnerCard) => (
    <button
      key={c.id}
      className={`node ${c.state} ${chain && !chain.has(c.id) ? "far" : ""}`}
      data-node={c.id}
      data-card={c.id}
      aria-haspopup="dialog"
      onMouseEnter={() => setNear(c.id)}
      onMouseLeave={() => setNear(null)}
      onFocus={() => setNear(c.id)}
      onBlur={() => setNear(null)}
      onClick={(e) => shown.open(c.id, e.currentTarget)}
    >
      <StateMark state={c.state} />
      <span>{c.title}</span>
    </button>
  );
  const groups: (Objective | null)[] = [...shown.board.objectives, null];
  return (
    <div className="work-map" ref={box}>
      <svg width={wires.w} height={wires.h} aria-hidden="true">
        {wires.list.map((w) => (
          <path key={`${w.from}-${w.to}`} d={w.d} className={`${w.lit ? "lit" : ""} ${chain ? (chain.has(w.from) && chain.has(w.to) ? "on" : "far") : ""}`} />
        ))}
      </svg>
      {groups.map((o) => {
        const all = list.filter((c) => c.objective === (o?.id ?? null));
        if (all.length === 0) return null;
        const tied = all.filter(linked);
        const free = all.filter((c) => !linked(c));
        return (
          <section key={o?.id ?? 0} className="block lane-block" style={{ minWidth: `${Math.max(1, wide) * 220}px` }}>
            <BlockHead title={o?.title ?? t("board.noObjective")} n={all.length} />
            {tied.length > 0 && (
              <div className="lanes" style={{ gridTemplateColumns: `repeat(${wide}, minmax(0, 1fr))` }}>
                {Array.from({ length: wide }, (_, i) => (
                  <div key={i}>{tied.filter((c) => columns.get(c.id) === i).map(node)}</div>
                ))}
              </div>
            )}
            {free.length > 0 && (
              <>
                {tied.length > 0 && <p className="hint">{t("board.map.free")}</p>}
                <div className="free">{free.map(node)}</div>
              </>
            )}
          </section>
        );
      })}
      <p className="hint block">{t("board.map.hint")}</p>
    </div>
  );
}

