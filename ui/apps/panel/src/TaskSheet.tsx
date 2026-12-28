// One task as the agents read it: its order, its runs, its songs and what the owner may do with it.

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useId, useState } from "react";
import { api, type Department, type Graph, type Lesson, type Song, type SongAt, type Task, type TaskRun, type TaskState, type WorkOrder } from "./api";
import { AuditFold } from "./Audit";
import { Avatar } from "./Avatar";
import { waitedDecision, waitingText } from "./blocked";
import { capText, parseCap } from "./caps";
import { ago, at, count, est, fmt, t, tx } from "./i18n";
import { Icon } from "./icons";
import {
  deptHue,
  deptLabel,
  hueStyle,
  lane,
  ROLES,
  type Role,
  roleName,
  specialtyName,
  stageRole,
  type Switches,
} from "./people";
import { CardControls } from "./CardControls";
import { Details } from "./Decisions";
import { Objective } from "./Objective";
import { Prose } from "./prose";
import { SongDetails, useSongs } from "./Songs";
import { useOpenSet } from "./useOpenSet";
import { modelName, modelWaitText } from "./registry";
import { actionError, dependentsOf, taskControls } from "./taskControls";
import { showCost } from "./usageView";

const isProposed = (x: Task) => x.state === "todo" && x.stage === "proposed";
/**
 * A piece whose head has written its work orders, or asked other departments, has started: it waits in the working
 * column until they are done.
 */
const isWaiting = (x: Task) => x.state === "todo" && (x.stage === "ordered" || x.stage === "asked");
/** Who waits for whom, and who was born from whom, as lookups. */
export type Links = { waitsFor: Map<number, number[]>; unblocks: Map<number, number[]>; runs: Map<number, TaskRun[]> };

export function links(g: Graph | undefined): Links {
  const waitsFor = new Map<number, number[]>();
  const unblocks = new Map<number, number[]>();
  const runs = new Map<number, TaskRun[]>();
  for (const [task, before] of g?.dependencies ?? []) {
    waitsFor.set(task, [...(waitsFor.get(task) ?? []), before]);
    unblocks.set(before, [...(unblocks.get(before) ?? []), task]);
  }
  for (const r of g?.runs ?? []) runs.set(r.task_id, [...(runs.get(r.task_id) ?? []), r]);
  return { waitsFor, unblocks, runs };
}

/** The team memory: the lessons each department's coach kept for this project, grouped by department, each one switchable. */
export function Lessons({ id, departments }: { id: number; departments?: Department[] }) {
  const q = useQuery({ queryKey: ["lessons", id], queryFn: () => api.lessons(id) });
  const client = useQueryClient();
  const set = useMutation({
    mutationFn: ({ lesson, active }: { lesson: number; active: boolean }) => api.setLesson(lesson, active),
    onSettled: () => client.invalidateQueries({ queryKey: ["lessons", id] }),
  });
  const all = q.data ?? [];
  const active = all.filter((l) => l.active).length;
  const groups = lessonGroups(all, departments);
  return (
    <details className="card lessons" style={hueStyle(ROLES.coach.hue)}>
      <summary>
        <Avatar role="coach" size={20} /> {t("lessons.title")} <span className="count">{active}</span>
      </summary>
      <p className="muted small">{t("lessons.hint")}</p>
      {all.length === 0 ? (
        <p className="empty-line">{t("lessons.empty")}</p>
      ) : (
        groups.map((g) => (
          <section key={g.key} className="lesson-group" style={hueStyle(deptHue(g.key))}>
            <h4>{g.name}</h4>
            <ul>
              {g.lessons.map((l) => (
                <li key={l.id} className={l.active ? "" : "off"}>
                  <label>
                    <input
                      type="checkbox"
                      checked={l.active}
                      disabled={set.isPending}
                      onChange={(e) => set.mutate({ lesson: l.id, active: e.target.checked })}
                      aria-label={l.active ? t("lessons.on") : t("lessons.off")}
                    />{" "}
                    {l.text}
                  </label>{" "}
                  <span className="faint" title={new Date(l.created_at).toLocaleString()}>
                    {l.source_task !== null && fmt("lessons.fromTask", { id: l.source_task })}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        ))
      )}
    </details>
  );
}

/** The lessons by the department they belong to, in the departments' order; a department the project lost still shows by its key. */
export function lessonGroups(lessons: Lesson[], departments?: Department[]): { key: string; name: string; lessons: Lesson[] }[] {
  const order = new Map((departments ?? []).map((d, i) => [d.key, i]));
  const keys = [...new Set(lessons.map((l) => l.department))].sort(
    (x, y) => (order.get(x) ?? Infinity) - (order.get(y) ?? Infinity) || x.localeCompare(y),
  );
  return keys.map((key) => {
    const d = departments?.find((x) => x.key === key);
    return { key, name: d ? deptLabel(d) : key, lessons: lessons.filter((l) => l.department === key) };
  });
}

/** The model and effort a run used, in words: "sonnet" or "sonnet, high effort". */
export function brain(model: string, effort: string): string {
  const name = modelName(model);
  return effort ? fmt("run.brain", { model: name, effort: tx(`effort.word.${effort}`) }) : name;
}

/** A dependency or child chip: the other task's number, coloured by its state. */
function Ref({ id, byId }: { id: number; byId: Map<number, Task> }) {
  const other = byId.get(id);
  return (
    <span className={`ref ${other?.state ?? ""}`} title={other ? `${other.title} (${tx(`state.${other.state}`)})` : undefined}>
      #{id}
    </span>
  );
}

/** The roles a task goes through, the current one lit and moving, the finished ones solid. */
function LaneRow({ task, runs, on }: { task: Task; runs: TaskRun[]; on: Switches }) {
  const now = task.state === "working" ? stageRole(task.stage) : null;
  const did = new Set(runs.filter((r) => r.note !== "skipped").map((r) => r.role));
  if (task.state === "done") did.add("lookout");
  return (
    <span className="lane" aria-label={t("board.lane")}>
      <Avatar role={task.created_by in ROLES ? (task.created_by as Role) : "lead"} size={20} />
      <span className="lane-arrow">→</span>
      {lane(task, on).map((r) => (
        <span key={r} className={`lane-step ${now === r ? "now" : did.has(r) ? "did" : "next"}`}>
          <Avatar role={r} size={20} busy={now === r} />
        </span>
      ))}
    </span>
  );
}

/** `risen`: its cost just went up; the cost line takes the text colour for a few seconds (see costMarks.ts). */
export function TaskCard(props: {
  task: Task;
  links: Links;
  byId: Map<number, Task>;
  on: Switches;
  /** The project's departments, to name and colour the card's own. */
  departments?: Department[];
  open?: boolean;
  risen?: boolean;
}) {
  const { task, links: l, byId, on } = props;
  const client = useQueryClient();
  // The board never asks: a task an agent's question stops is blocked by a decision, answered in Decisions.
  const waiting = task.state === "blocked" && task.blocked_by_decision !== null;
  const decisions = useQuery({
    queryKey: ["decisions", task.project_id],
    queryFn: () => api.decisions(task.project_id),
    enabled: waiting,
  });
  const ask = waitedDecision(task, decisions.data ?? []);
  const refresh = () => {
    for (const key of ["tasks", "graph", "decisions"]) client.invalidateQueries({ queryKey: [key, task.project_id] });
    client.invalidateQueries({ queryKey: ["projects"] });
  };
  const set = useMutation({ mutationFn: (s: TaskState) => api.setTaskState(task.id, s), onSettled: refresh });
  const [open, setOpen] = useState(props.open ?? false);
  const findings = useQuery({
    queryKey: ["findings", task.id, task.updated_at],
    queryFn: () => api.findings(task.id),
    enabled: open && (task.state === "blocked" || task.review_round > 0),
  });
  const runs = l.runs.get(task.id) ?? [];
  // Only what still holds it up, and only while it is open: a finished task neither waits nor unblocks.
  const open_ = (id: number) => !["done", "cancelled"].includes(byId.get(id)?.state ?? "");
  const finished = task.state === "done" || task.state === "cancelled";
  const waits = finished ? [] : (l.waitsFor.get(task.id) ?? []).filter(open_);
  const unblocks = finished ? [] : (l.unblocks.get(task.id) ?? []).filter(open_);
  const actions: [TaskState, string][] =
    // A finished task comes back only through «redo» (retry), among the card's controls.
    finished
      ? []
      : task.state === "paused"
        ? [
            ["todo", t("task.resume")],
            ["cancelled", t("task.cancel")],
          ]
        : task.state === "working"
          ? []
          : [
              ["paused", t("task.pause")],
              ["done", t("task.done")],
              ["cancelled", t("task.cancel")],
            ];
  // A piece lists the tasks its head wrote for it, the latest batch last.
  const orders = task.order ? [] : [...byId.values()].filter((x) => x.parent_id === task.id && x.order).map((x) => x.id);
  const paused = task.state === "todo" && task.paused_until && task.paused_until > Date.now();
  const hold = task.state === "todo" ? parseCap(task.pause_reason) : null;
  const limitUntil = task.pause_reason.startsWith("limit|") ? Number(task.pause_reason.split("|")[1]) : null;
  const dept = props.departments?.find((d) => d.key === task.department);
  const hue = dept ? deptHue(dept) : null;
  const modelWait = task.pause_reason.startsWith("model|") ? modelWaitText(task.pause_reason) : null;
  const mainWait = task.pause_reason === "main_busy" || task.pause_reason === "main_moved" ? tx(`task.pause.${task.pause_reason}`) : null;
  const memoryWait = task.state === "todo" && task.pause_reason === "memory";
  const unreviewed = task.state === "done" && runs.some((r) => r.note === "skipped");
  const roles = new Map<string, { n: number; model: string; effort: string }>();
  for (const r of runs.filter((r) => r.note !== "skipped"))
    roles.set(r.role, { n: (roles.get(r.role)?.n ?? 0) + 1, model: r.model, effort: r.effort ?? "" });
  return (
    <details
      className={`card task ${task.state} ${isProposed(task) ? "proposed" : ""}`}
      style={hueStyle(hue)}
      data-task={task.id}
      open={open}
      onToggle={(e) => setOpen((e.target as HTMLDetailsElement).open)}
    >
      <summary title={fmt("task.updated", { when: ago(task.updated_at) })}>
        <span className="task-top">
          {dept && <span className="dept">{deptLabel(dept)}</span>}
          {task.size === "small" && <span className="chip">{t("task.small")}</span>}
          {unreviewed && (
            <span className="chip" title={t("task.unreviewedHint")}>
              {t("task.unreviewed")}
            </span>
          )}
          {task.review_round > 0 && task.state !== "done" && <span className="chip">{fmt("task.round", { n: task.review_round })}</span>}
          <span className="muted small">#{task.id}</span>
        </span>
        <span className="title">{task.title}</span>
        <span className="task-people">
          <LaneRow task={task} runs={runs} on={on} />
          {(task.state === "working" || isWaiting(task)) && (
            <span className="chip busy">
              <span className="murmur" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              {tx(`stage.${task.stage}`)}
            </span>
          )}
        </span>
        {showCost(task) && (
          <span className={`task-cost${props.risen ? " risen" : ""}`} title={t("money.estimated.hint")}>
            {fmt("task.cost", { usd: est(task.usage.cost_usd), runs: count("task.runs", task.usage.runs) })}
          </span>
        )}
        {(waits.length > 0 || unblocks.length > 0 || task.parent_id || orders.length > 0) && (
          <span className="task-links">
            {task.parent_id && <span className="muted small">{fmt("board.childOf", { id: task.parent_id })}</span>}
            {orders.length > 0 && (
              <span className="small">
                {t("board.orders")} {orders.map((w) => <Ref key={w} id={w} byId={byId} />)}
              </span>
            )}
            {waits.length > 0 && (
              <span className="small">
                {t("board.waitsFor")} {waits.map((w) => <Ref key={w} id={w} byId={byId} />)}
              </span>
            )}
            {unblocks.length > 0 && (
              <span className="small muted">
                {t("board.blocks")} {unblocks.map((w) => <Ref key={w} id={w} byId={byId} />)}
              </span>
            )}
          </span>
        )}
        {waiting && (
          <Link
            className="ask-line"
            to="/p/$projectId/decisions/$decisionId"
            params={{ projectId: String(task.project_id), decisionId: String(ask?.id ?? task.blocked_by_decision) }}
            onClick={(e) => e.stopPropagation()}
          >
            <Icon name="question" size={16} />
            <span>{waitingText(task, ask)}</span>
            <span className="link-btn">
              {t("decisions.answer")} <Icon name="arrow" size={15} />
            </span>
          </Link>
        )}
        {isProposed(task) && (
          <Link
            className="ask-line"
            to="/p/$projectId/$tab"
            params={{ projectId: String(task.project_id), tab: "decisions" }}
            onClick={(e) => e.stopPropagation()}
          >
            <Icon name="hand" size={16} />
            <span>{t("task.proposedHint")}</span>
            <span className="link-btn">
              {t("decisions.decide")} <Icon name="arrow" size={15} />
            </span>
          </Link>
        )}
      </summary>
      {hold && <p className="hint cap-hold">{capText(hold)}</p>}
      {limitUntil !== null && paused && <p className="hint">{fmt("status.limitHeld", { provider: "Claude", when: at(limitUntil) })}</p>}
      {modelWait !== null && paused && <p className="hint">{modelWait}</p>}
      {mainWait !== null && paused && <p className="hint">{mainWait}</p>}
      {memoryWait && <p className="hint">{t("task.pause.memory")}</p>}
      {!hold && limitUntil === null && modelWait === null && mainWait === null && paused && <p className="hint">{t("task.cli")}</p>}
      {task.state === "blocked" && !waiting && task.outcome && (
        <p className="why">
          <strong>{t("task.why")}:</strong> {task.outcome}
        </p>
      )}
      {task.state === "done" && task.outcome && <Summary text={task.outcome} />}
      <dl className="task-facts">
        <dt>{t("board.createdBy")}</dt>
        <dd>{roleName(task.created_by)}</dd>
        <dt>{t("board.lane")}</dt>
        <dd>{lane(task, on).map(roleName).join(" → ")}</dd>
        {roles.size > 0 && (
          <>
            <dt>{t("board.worked")}</dt>
            <dd className="worked">
              {[...roles].map(([r, v]) => (
                <span key={r} className="chip" title={`${roleName(r)}: ${brain(v.model, v.effort)}`}>
                  <Avatar role={r as Role} size={16} /> {roleName(r)}
                  {v.n > 1 && ` ×${v.n}`}
                  <span className="faint">{brain(v.model, v.effort)}</span>
                </span>
              ))}
            </dd>
          </>
        )}
        {task.integration && (
          <>
            <dt>{t("task.integration")}</dt>
            <dd>
              {fmt(`task.integration.${task.integration}`, { sha: task.main_sha.slice(0, 7), branch: task.branch })}
            </dd>
          </>
        )}
      </dl>
      {task.plan && (
        <details className="plan">
          <summary>{task.order ? t("task.plan") : fmt("task.headPlan", { head: dept?.head ?? roleName("head") })}</summary>
          <p className="pre">{task.plan}</p>
        </details>
      )}
      {task.order && <OrderSheet order={task.order} department={dept} project={task.project_id} state={task.state} runs={runs} active={open} />}
      {!isProposed(task) && (task.state !== "todo" || isWaiting(task) || runs.length > 0) && <AuditFold task={task} />}
      {task.branch && (
        <p className="small">
          {t("task.branch")}: <code>{task.branch}</code>
        </p>
      )}
      {(findings.data?.length ?? 0) > 0 && (
        <div className="findings">
          <strong>{t("task.findings")}</strong>
          <ul>
            {findings.data!.map((f, i) => (
              <li key={i} className={f.severity}>
                {f.text}
              </li>
            ))}
          </ul>
        </div>
      )}
      {task.state !== "done" && task.objective && <Objective text={task.objective} />}
      {task.state !== "done" && task.done_when && (
        <p>
          <strong>{t("task.doneWhen")}:</strong> {task.done_when}
        </p>
      )}
      {set.isError && <p className="why small">{actionError(set.error)}</p>}
      <CardControls task={task} controls={taskControls(task)} dependents={dependentsOf(task, l, byId)} refresh={refresh}>
        {actions.length > 0 &&
          actions.map(([s, label]) => (
            <button key={s} className="small" disabled={set.isPending} onClick={() => set.mutate(s)}>
              {label}
            </button>
          ))}
      </CardControls>
    </details>
  );
}

/** A song ref (`<department>.<key>`) as the owner reads it: its name in the songs library, or the ref as it came. */
export function songName(ref: string, songs?: Song[]): string {
  return songs?.find((s) => s.reference === ref)?.name ?? ref;
}

/**
 * Whether a work order's starling already got its songs: once it works, ends or has a run. From then on the core
 * refuses to change them for this order alone (a run to come still reads the project's and every project's texts as
 * they are then). Until then the owner may change them for this order.
 */
export function songsStarted(state: TaskState, runs: TaskRun[]): boolean {
  return !["todo", "paused", "blocked"].includes(state) || runs.length > 0;
}

/** When the order's latest run started (milliseconds): the last time its starling got its songs. Null with no run. */
export function latestRun(runs: TaskRun[]): number | null {
  return runs.length === 0 ? null : Math.max(...runs.map((r) => r.started_at));
}

/** The work order behind a task, folded: who wrote it, who does it and how, what it touches, and what a report said. */
export function OrderSheet(props: {
  order: WorkOrder;
  department?: Department;
  project: number;
  state: TaskState;
  runs?: TaskRun[];
  /** Whether the card is open: the songs library is read only then, and once the sheet itself is open. */
  active?: boolean;
}) {
  const { order, department: dept } = props;
  const spec = dept?.specialties.find((s) => s.key === order.specialty);
  const [unfolded, setUnfolded] = useState(false);
  return (
    <details className="plan order-sheet" onToggle={(e) => setUnfolded(e.currentTarget.open)}>
      <summary>{t("order.title")}</summary>
      <dl className="task-facts">
        <dt>{t("order.code")}</dt>
        <dd>
          <code>{order.code}</code>
          <span className="muted small">{fmt("order.from", { head: order.head, specialty: dept && spec ? specialtyName(dept, spec) : order.specialty })}</span>
        </dd>
        <dt>{t("order.brain")}</dt>
        <dd>
          <span className="chip">{brain(order.model, order.effort)}</span>
          <span className="chip">{order.location === "local" ? t("order.local") : t("order.remote")}</span>
          <span className="chip">{order.unrestricted ? t("order.unrestricted") : t("order.restricted")}</span>
        </dd>
        <dt>{t("order.formation")}</dt>
        <dd>
          {tx(`order.formation.${order.formation}`)}, {count("order.starlings", order.starlings)}, {count("order.rounds", order.rounds)}
        </dd>
        {order.files.length > 0 && (
          <>
            <dt>{t("order.files")}</dt>
            <dd>
              {order.files.map((x) => (
                <code key={x}>{x}</code>
              ))}
            </dd>
          </>
        )}
        {order.songs.length > 0 && (
          <OrderSongs
            order={order}
            project={props.project}
            started={songsStarted(props.state, props.runs ?? [])}
            since={latestRun(props.runs ?? [])}
            active={unfolded && (props.active ?? true)}
          />
        )}
        {order.why && (
          <>
            <dt>{t("order.why")}</dt>
            <dd>{order.why}</dd>
          </>
        )}
        {order.note && (
          <>
            <dt>{t("order.note")}</dt>
            <dd>{order.note}</dd>
          </>
        )}
      </dl>
      {order.delivery && (
        <Details label={t("order.delivery")}>
          <Prose text={order.delivery} />
        </Details>
      )}
    </details>
  );
}

/**
 * A work order's songs: each chip opens what its starling gets, and from which layer and version. Until the order
 * starts the owner may change a text for this order alone, take it back to the project's, or veto a song here; once
 * it has started they read the version it got. The names come at once from the library as the project reads it (shared
 * with the Team view); then the library as the order reads it says what is vetoed here alone.
 */
function OrderSongs(props: { order: WorkOrder; project: number; started: boolean; since: number | null; active: boolean }) {
  const { order, project } = props;
  const at: SongAt = { project, task: order.task_id };
  const [open, toggle] = useOpenSet<string>();
  const base = useId();
  const library = useSongs({ project }, props.active);
  const here = useSongs(at, props.active);
  const songs = here.data ?? library.data;
  const frozen = props.started ? { since: props.since } : undefined;
  const panel = (i: number) => `${base}-song-${i}`;
  return (
    <>
      <dt>{t("board.songs")}</dt>
      <dd className="order-songs">
        {order.songs.map((ref, i) => {
          const s = songs?.find((x) => x.reference === ref);
          const name = songName(ref, songs);
          if (!s) {
            return (
              <span key={ref} className="chip song" title={songs ? t("board.songMissing") : undefined}>
                <Icon name="song" size={14} /> {name}
              </span>
            );
          }
          const shown = open.has(ref);
          return (
            <button
              key={ref}
              type="button"
              className={`chip song${s.vetoed ? " vetoed" : ""}`}
              aria-expanded={shown}
              aria-controls={shown ? panel(i) : undefined}
              onClick={() => toggle(ref)}
            >
              <Icon name="song" size={14} />
              <span>
                {name}
                {s.vetoed && <span className="faint">, {t("board.songVetoed")}</span>}
              </span>
              <Icon name="down" size={14} />
            </button>
          );
        })}
      </dd>
      {open.size > 0 && (
        <dd className="order-song-panels">
          {order.songs.map(
            (ref, i) =>
              open.has(ref) && (
                <OrderSong
                  key={ref}
                  id={panel(i)}
                  name={songName(ref, songs)}
                  song={here.data?.find((x) => x.reference === ref)}
                  loading={here.isPending}
                  failed={here.isError}
                  at={at}
                  frozen={frozen}
                />
              ),
          )}
        </dd>
      )}
    </>
  );
}

/** One opened song of a work order: what its starling gets (or got, once it started) and what the owner may do. */
function OrderSong(props: {
  id: string;
  name: string;
  song?: Song;
  loading: boolean;
  failed: boolean;
  at: SongAt;
  frozen?: { since: number | null };
}) {
  const heading = `${props.id}-name`;
  return (
    <section id={props.id} className="order-song" aria-labelledby={heading}>
      <h5 id={heading}>{props.name}</h5>
      {props.frozen && <p className="small muted">{t("board.songFrozen")}</p>}
      {props.song ? (
        <SongDetails id={`${props.id}-details`} song={props.song} at={props.at} frozen={props.frozen} />
      ) : props.failed ? (
        <p className="small why">{t("songs.err.load")}</p>
      ) : props.loading ? (
        <p className="small faint">{t("board.songLoading")}</p>
      ) : (
        <p className="small faint">{t("board.songMissing")}</p>
      )}
    </section>
  );
}

/** What the starling said it did: the first paragraph on the card, the rest folded away, both with their formatting. */
function Summary({ text }: { text: string }) {
  const all = text.trim();
  const cut = all.search(/\n\s*\n/);
  const head = cut < 0 ? all : all.slice(0, cut);
  const rest = cut < 0 ? "" : all.slice(cut).trim();
  return (
    <div className="outcome">
      <Prose text={head} />
      {rest && (
        <Details label={t("task.fullSummary")}>
          <Prose text={rest} />
        </Details>
      )}
    </div>
  );
}
