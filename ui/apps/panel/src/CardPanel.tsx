// The panel of one feature. It grows out of the card that was pressed and keeps one size in every tab; only its
// content changes and scrolls. The last tab holds what the agents read: numbers, branches, orders and messages.

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type Department, type OwnerBoard, type OwnerCard, type Phase, type Task } from "./api";
import { Avatar, Face } from "./Avatar";
import { nowLine, orderNow, orderState, passes, specialty } from "./cards";
import { CardControls } from "./CardControls";
import { Dossier } from "./Dossier";
import { useCostMarks } from "./costMarks";
import { Bird, Marks, Ring, WayMarks } from "./glyphs";
import { ago, count, est, fmt, t, tx, usd } from "./i18n";
import { Icon } from "./icons";
import { deptHue, deptName, type Role, roleName, switches } from "./people";
import { modelName } from "./registry";
import { SaidList } from "./Said";
import { songName } from "./TaskSheet";
import { useSongs } from "./Songs";
import { actionError, dependentsOf, taskControls } from "./taskControls";
import { links, TaskCard } from "./TaskSheet";

export type PanelTab = "summary" | "way" | "team" | "agents";
const TABS: PanelTab[] = ["summary", "way", "team", "agents"];

type Props = {
  project: number;
  card: OwnerCard;
  board: OwnerBoard;
  departments?: Department[];
  /** The card it grows from. */
  from: Element | null;
  start: PanelTab;
  onOpen: (id: number, from: Element | null) => void;
  onClose: () => void;
};

const still = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? true;
const frame = (r: DOMRect) => ({ left: `${r.left}px`, top: `${r.top}px`, width: `${r.width}px`, height: `${r.height}px` });

export function CardPanel(props: Props) {
  const { card: c, board, departments } = props;
  const box = useRef<HTMLDialogElement>(null);
  const [tab, setTab] = useState<PanelTab>(props.start);
  const from = useRef(props.from);
  useLayoutEffect(() => {
    const d = box.current;
    if (!d || d.open) return;
    d.showModal();
    const card = from.current;
    if (!card || still() || !d.animate) return;
    d.animate([frame(card.getBoundingClientRect()), frame(d.getBoundingClientRect())], { duration: 320, easing: "cubic-bezier(.2,.85,.25,1)" });
    d.firstElementChild?.animate([{ opacity: 0.2 }, { opacity: 1 }], { duration: 260 });
  }, []);
  // A done feature the owner opened is a seen one: it leaves the board once the panel closes.
  const seen = useRef(false);
  useEffect(() => {
    if (c.state === "done") seen.current = true;
  }, [c.state]);
  const close = () => {
    const d = box.current;
    const end = () => {
      d?.close();
      if (seen.current) void api.taskSeen(c.id).catch(() => {});
      props.onClose();
    };
    const card = document.querySelector(`.work [data-card="${c.id}"], .today [data-card="${c.id}"]`);
    if (!d || !card || still() || !d.animate) return end();
    d.animate([frame(d.getBoundingClientRect()), { ...frame(card.getBoundingClientRect()), opacity: 0.6 }], { duration: 220, easing: "cubic-bezier(.4,0,.6,1)" }).onfinish = end;
  };
  return (
    <dialog
      ref={box}
      className="card-panel"
      aria-labelledby="card-panel-title"
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
      onClick={(e) => e.target === box.current && close()}
    >
      <div className="panel-inner">
        <header className={`panel-head ${c.state === "running" ? "live" : ""}`}>
          <div className="panel-title">
            <span className="tag">{tx(`card.state.${c.state}`)}</span>
            <h2 id="card-panel-title">{c.title}</h2>
            <p>{nowLine(c, board, departments)}</p>
          </div>
          <Ring done={c.done_orders} total={c.total_orders} />
          <button className="icon panel-close" aria-label={t("app.close")} title={t("app.close")} onClick={close}>
            <Icon name="x" size={20} />
          </button>
          <div className="fused" role="tablist">
            {TABS.map((k) => (
              <button key={k} role="tab" aria-selected={tab === k} className={tab === k ? "active" : ""} onClick={() => setTab(k)}>
                {tx(`panel.${k}`)}
              </button>
            ))}
          </div>
        </header>
        <div className="panel-body" role="tabpanel" key={tab}>
          {tab === "summary" && <Summary {...props} />}
          {tab === "way" && <WayTable {...props} />}
          {tab === "team" && <TeamOf {...props} />}
          {tab === "agents" && <ForAgents {...props} />}
        </div>
      </div>
    </dialog>
  );
}

const Fact = ({ label, value, more }: { label: string; value: ReactNode; more?: ReactNode }) => (
  <div className="fact">
    <span>{label}</span>
    <b>{value}</b>
    {more && <small>{more}</small>}
  </div>
);
const Part = ({ title, note, children }: { title: string; note?: ReactNode; children: ReactNode }) => (
  <section className="part">
    <header>
      <h3>{title}</h3>
      {note && <span className="note">{note}</span>}
    </header>
    {children}
  </section>
);

// ---- Summary ------------------------------------------------------------------------------------------------------

function Summary({ card: c, board, departments, project, onOpen }: Props) {
  const dept = departments?.find((d) => d.key === c.department);
  const goal = board.objectives.find((o) => o.id === c.objective);
  const title = (id: number) => board.cards.find((x) => x.id === id)?.title ?? `#${id}`;
  const lit = c.orders.findIndex((o) => o.state === "running");
  const chain: { who: ReactNode; name: string; did: string }[] = [
    ...(c.request ? [{ who: <span className="you">{t("who.you")}</span>, name: t("who.youName"), did: c.request.title }] : []),
    c.origin === "lead"
      ? { who: <Avatar role="lead" size={28} />, name: "Trina", did: t("chain.lead") }
      : c.origin === "team"
        ? { who: <Avatar role="coach" size={28} />, name: t("chain.teamName"), did: t("chain.team") }
        : c.origin === "owner" && !c.request
          ? { who: <span className="you">{t("who.you")}</span>, name: t("who.youName"), did: t("chain.owner") }
          : { who: <Avatar role="direction" size={28} />, name: "Rumbo", did: t("chain.direction") },
    ...(dept && c.total_orders > 0
      ? [{ who: <Face head={dept.head} portrait={dept.portrait} hue={deptHue(dept)} size={28} />, name: dept.head, did: count("chain.head", c.total_orders) }]
      : []),
  ];
  return (
    <>
      <div className="facts">
        <Fact label={t("fact.objective")} value={goal?.title ?? t("board.noObjective")} />
        <Fact label={t("fact.by")} value={dept ? dept.head : t("fact.undecided")} more={dept ? fmt("fact.headOf", { dept: deptName(dept) }) : t("fact.undecidedMore")} />
        {c.state === "next" ? (
          <Fact label={t("fact.queue")} value={fmt("fact.place", { n: c.place ?? 0 })} more={fmt("fact.placeOf", { n: board.pulse.next })} />
        ) : (
          <Fact label={t("fact.time")} value={c.minutes > 0 ? <span>{fmt("fact.minutes", { h: Math.floor(c.minutes / 60), m: c.minutes % 60 })}</span> : t("fact.none")} />
        )}
        <Fact label={t("fact.cost")} value={est(c.cost_usd)} more={fmt("fact.paid", { usd: usd(c.paid_usd) })} />
        <PhaseFact card={c} project={project} />
      </div>
      <div className="part slim">
        <span className="marks">
          <WayMarks way={c.way} />
          <Marks card={c} title={title} />
        </span>
      </div>
      <div className="panel-cols">
        <Part title={t("board.orders")} note={c.total_orders > 0 ? fmt("card.orders", { done: c.done_orders, total: c.total_orders }) : undefined}>
          {c.orders.length === 0 ? (
            <p>{c.small ? t("panel.oneOrder") : t("panel.noOrders")}</p>
          ) : (
            <div className="twigs wide">
              {c.orders.map((o, i) => (
                <div key={o.id} className={`twig ${i === lit ? "lit" : ""}`}>
                  <div className={`order-row ${o.state}`}>
                    <b>{o.title}</b>
                    <span className={`tag ${o.state}`}>{orderState(o, c, departments)}</span>
                    <small>{fmt("panel.orderBy", { who: specialty(o, c, departments), model: modelName(o.model) })}</small>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Part>
        <div className="panel-side">
          {(c.summary || c.how) && (
            <Part title={t(c.state === "done" ? "panel.has" : "panel.gives")}>
              {c.summary && <p className="gives">{c.summary}</p>}
              {c.state === "done" && c.how && <p>{c.how}</p>}
              {c.state === "done" && c.screen && <SeeIt card={c} project={project} main />}
            </Part>
          )}
          <Part title={t("panel.why")}>
            <Chain list={chain} />
          </Part>
          <Others title={t("panel.waits")} ids={c.waits_for} board={board} onOpen={onOpen} />
          <Others title={t("panel.unlocks")} ids={c.unlocks} board={board} onOpen={onOpen} />
        </div>
      </div>
      <Actions card={c} project={project} />
    </>
  );
}

/** The way to a finished feature: the page it is on, or its card when it is on none. */
export function SeeIt({ card: c, project, main, fallback }: { card: OwnerCard; project: number; main?: boolean; fallback?: (from: Element) => void }) {
  if (c.screen)
    return (
      <Link className={`btn see-it ${main ? "primary" : ""}`} to="/p/$projectId/$tab" params={{ projectId: String(project), tab: c.screen }} onClick={() => void api.taskSeen(c.id).catch(() => {})}>
        {t("today.see")}
      </Link>
    );
  if (!fallback) return null;
  return (
    <button className="see-it" onClick={(e) => fallback(e.currentTarget.closest("[data-card]") ?? e.currentTarget)}>
      {t("today.open")}
    </button>
  );
}

function Chain({ list }: { list: { who: ReactNode; name: string; did: string }[] }) {
  const step = (i: number): ReactNode =>
    i < list.length && (
      <div className={i > 0 ? "twig" : ""}>
        <div className="chain-row">
          {list[i]!.who}
          <span>
            <b>{list[i]!.name}</b>
            <small>{list[i]!.did}</small>
          </span>
        </div>
        {i + 1 < list.length && <div className="twigs">{step(i + 1)}</div>}
      </div>
    );
  return <div className="chain">{step(0)}</div>;
}

function Others({ title, ids, board, onOpen }: { title: string; ids: number[]; board: OwnerBoard; onOpen: Props["onOpen"] }) {
  const list = ids.flatMap((id) => board.cards.find((x) => x.id === id) ?? []);
  if (list.length === 0) return null;
  return (
    <Part title={title}>
      <div className="others">
        {list.map((x) => (
          <button key={x.id} onClick={() => onOpen(x.id, null)}>
            <span>{x.title}</span>
            <span className={`tag ${x.state}`}>{tx(`card.state.${x.state}`)}</span>
          </button>
        ))}
      </div>
    </Part>
  );
}

/** The phase this feature is worked in: the project's, or one of its own. */
function PhaseFact({ card: c, project }: { card: OwnerCard; project: number }) {
  const client = useQueryClient();
  const settings = useQuery({ queryKey: ["settings", project], queryFn: () => api.settings(project) });
  const own = (settings.data?.find((s) => s.key === "project.phase")?.value as Phase | undefined) ?? "product";
  const set = useMutation({
    mutationFn: (p: Phase | "") => api.setTaskPhase(c.id, p),
    onSettled: () => client.invalidateQueries({ queryKey: ["cards", project] }),
  });
  const closed = c.state === "done" || c.state === "dropped";
  if (closed) return <Fact label={t("fact.phase")} value={tx(`phase.${c.phase || own}`)} />;
  return (
    <div className="fact">
      <span>{t("fact.phase")}</span>
      <select value={c.phase} disabled={set.isPending} aria-label={t("fact.phase")} onChange={(e) => set.mutate(e.target.value as Phase | "")}>
        <option value="">{fmt("fact.phaseProject", { phase: tx(`phase.${own}`) })}</option>
        <option value="prototype">{tx("phase.prototype")}</option>
        <option value="product">{tx("phase.product")}</option>
      </select>
    </div>
  );
}

/** What the owner can do with it now. */
function Actions({ card: c, project }: { card: OwnerCard; project: number }) {
  const client = useQueryClient();
  const tasks = useQuery({ queryKey: ["tasks", project], queryFn: () => api.tasks(project) });
  const graph = useQuery({ queryKey: ["graph", project], queryFn: () => api.graph(project) });
  const refresh = () => {
    for (const key of ["cards", "tasks", "graph", "decisions"]) client.invalidateQueries({ queryKey: [key, project] });
    client.invalidateQueries({ queryKey: ["projects"] });
  };
  const set = useMutation({ mutationFn: (s: "todo" | "paused" | "cancelled") => api.setTaskState(c.id, s), onSettled: refresh });
  const task = tasks.data?.find((x) => x.id === c.id);
  if (!task) return null;
  const byId = new Map(tasks.data!.map((x) => [x.id, x]));
  const closed = c.state === "done" || c.state === "dropped";
  const moves: ["todo" | "paused" | "cancelled", string][] = closed
    ? []
    : task.state === "paused"
      ? [
          ["todo", t("task.resume")],
          ["cancelled", t("task.cancel")],
        ]
      : [
          ["paused", t("task.pause")],
          ["cancelled", t("task.cancel")],
        ];
  return (
    <div className="part slim panel-actions">
      {c.state === "needs_you" && (
        <Link
          className="btn primary"
          to={c.decision ? "/p/$projectId/decisions/$decisionId" : "/p/$projectId/$tab"}
          params={{ projectId: String(project), decisionId: String(c.decision ?? 0), tab: "decisions" }}
        >
          <Icon name="question" size={17} /> {t("decisions.answer")}
        </Link>
      )}
      {set.isError && <p className="field-error">{actionError(set.error)}</p>}
      <CardControls task={task} controls={taskControls(task)} dependents={dependentsOf(task, links(graph.data), byId)} refresh={refresh}>
        {moves.map(([s, label]) => (
          <button key={s} disabled={set.isPending || task.state === "working"} onClick={() => set.mutate(s)}>
            {label}
          </button>
        ))}
      </CardControls>
    </div>
  );
}

// ---- The way ------------------------------------------------------------------------------------------------------

const STOPS = ["built", "head", "quality", "security"] as const;
/** Which stop has the order now, from the core's stage. */
const STOP_OF: Record<string, (typeof STOPS)[number]> = { head_review: "head", visto: "quality", examining: "quality", ruling: "quality", checking: "quality", vigia: "security" };

function WayTable({ card: c, departments }: Props) {
  const head = departments?.find((d) => d.key === c.department)?.head ?? t("who.head");
  if (c.orders.length === 0)
    return (
      <Part title={t("panel.way")}>
        <p>{t("panel.noOrders")}</p>
      </Part>
    );
  return (
    <>
      <Part title={t("way.each")}>
        <div className="table-wrap">
          <table className="way-table">
            <thead>
              <tr>
                <th>{t("way.order")}</th>
                <th>{t("way.built")}</th>
                <th>{fmt("way.head", { head })}</th>
                <th>{t("way.quality")}</th>
                <th>{t("way.security")}</th>
              </tr>
            </thead>
            <tbody>
              {c.orders.map((o) => {
                const now = o.state === "running" ? (STOP_OF[o.stage] ?? "built") : null;
                return (
                  <tr key={o.id}>
                    <td>{o.title}</td>
                    {STOPS.map((s) => {
                      const n = o.passes[s];
                      return (
                        <td key={s}>
                          {now === s ? (
                            <span className="tag running">{t("way.now")}</span>
                          ) : n > 0 ? (
                            <span className={`tag ${n > 1 ? "waiting" : "done"}`}>{passes(n)}</span>
                          ) : o.state === "done" ? (
                            <span className="tag">{s === "security" ? t("way.rules") : t("way.notNeeded")}</span>
                          ) : null}
                        </td>
                      );
                    })}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </Part>
      <Part title={t("way.atEnd")}>
        <ol className="stops">
          {(["whole", "join", "secrets", "tell"] as const).map((k) => (
            <li key={k}>
              <b>{tx(`way.end.${k}`)}</b>
              <small>{tx(`way.end.${k}.who`)}</small>
            </li>
          ))}
        </ol>
      </Part>
    </>
  );
}

// ---- The team -----------------------------------------------------------------------------------------------------

function TeamOf({ card: c, departments, project }: Props) {
  const songs = useSongs({ project }, true).data;
  const dept = departments?.find((d) => d.key === c.department);
  const doers = new Map<string, { n: number; now: boolean; models: Set<string>; songs: Set<string> }>();
  for (const o of c.orders) {
    const k = specialty(o, c, departments);
    const x = doers.get(k) ?? { n: 0, now: false, models: new Set(), songs: new Set() };
    x.n += 1;
    x.now ||= o === orderNow(c);
    x.models.add(modelName(o.model));
    for (const s of o.songs) x.songs.add(songName(s, songs));
    doers.set(k, x);
  }
  const sum = (k: "head" | "quality" | "security") => c.orders.reduce((n, o) => n + o.passes[k], 0);
  const checks: { role: Role; n: number }[] = [
    { role: "visto", n: sum("quality") },
    { role: "vigia" as Role, n: sum("security") },
  ];
  return (
    <>
      <Part title={t("team.do")}>
        {doers.size === 0 ? (
          <p>{t("team.nobody")}</p>
        ) : (
          <div className="people">
            {[...doers].map(([name, x]) => (
              <div key={name} className="person">
                <span className={`bird-disc ${x.now ? "on" : ""}`}>
                  <Bird size={20} />
                </span>
                <span>
                  <b>{fmt("team.starling", { specialty: name })}</b>
                  <small>{count("team.orders", x.n)}</small>
                </span>
                <span className="tags">
                  {[...x.models].map((m) => (
                    <span key={m} className="tag">
                      {m}
                    </span>
                  ))}
                  {[...x.songs].map((s) => (
                    <span key={s} className="tag song">
                      <Icon name="song" size={13} /> {s}
                    </span>
                  ))}
                </span>
              </div>
            ))}
          </div>
        )}
      </Part>
      <Part title={t("team.organise")}>
        <div className="people">
          {dept && (
            <div className="person">
              <Face head={dept.head} portrait={dept.portrait} hue={deptHue(dept)} size={34} />
              <span>
                <b>{dept.head}</b>
                <small>{fmt("fact.headOf", { dept: deptName(dept) })}</small>
              </span>
              <span className="tags">
                <span className="tag">{sum("head") > 0 ? count("team.reviews", sum("head")) : t("team.shares")}</span>
              </span>
            </div>
          )}
          {checks.map((x) => (
            <div key={x.role} className="person">
              <Avatar role={x.role === ("vigia" as Role) ? "lookout" : x.role} size={34} />
              <span>
                <b>{roleName(x.role)}</b>
                <small>{tx(`team.${x.role}`)}</small>
              </span>
              <span className="tags">
                <span className="tag">{x.n > 0 ? count("team.reviews", x.n) : t("team.notYet")}</span>
              </span>
            </div>
          ))}
        </div>
      </Part>
    </>
  );
}

// ---- For agents ---------------------------------------------------------------------------------------------------

function ForAgents({ card: c, project, departments }: Props) {
  const tasks = useQuery({ queryKey: ["tasks", project], queryFn: () => api.tasks(project) });
  const graph = useQuery({ queryKey: ["graph", project], queryFn: () => api.graph(project) });
  const risen = useCostMarks(project, tasks);
  const all = tasks.data ?? [];
  const byId = new Map<number, Task>(all.map((x) => [x.id, x]));
  const l = links(graph.data);
  const mine = [byId.get(c.id), ...c.orders.map((o) => byId.get(o.id))].filter((x): x is Task => !!x);
  return (
    <>
      <div className="facts">
        <Fact label={t("fact.number")} value={`#${c.id}`} />
        <Fact label={t("fact.runs")} value={c.runs} />
        <Fact label={t("fact.created")} value={ago(c.created_at)} />
        <Fact label={t("task.branch")} value={c.branch ? <code>{c.branch}</code> : t("fact.none")} />
      </div>
      <Part title={t("said.title")} note={t("said.hint")}>
        <SaidList card={c} departments={departments} />
      </Part>
      <Part title={t("panel.sheets")} note={t("panel.sheetsHint")}>
        <div className="sheets">
          {mine.map((x) => (
            <TaskCard key={x.id} task={x} links={l} byId={byId} on={switches(departments)} departments={departments} risen={risen.has(x.id)} />
          ))}
        </div>
      </Part>
      <Part title={t("dossier.title")} note={t("dossier.hint")}>
        <Dossier project={project} of={{ task: c.id }} />
      </Part>
    </>
  );
}
