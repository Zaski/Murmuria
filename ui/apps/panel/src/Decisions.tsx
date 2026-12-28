import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, Navigate, useNavigate } from "@tanstack/react-router";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { api, type BacklogEntry, type Decision, type DecisionOption, type Task } from "./api";
import { Avatar } from "./Avatar";
import { useDecideBacklog } from "./Backlog";
import { decisionRequest, offered } from "./backlogDecision";
import { ago, count, fmt, t, tx } from "./i18n";
import { Icon, type IconName } from "./icons";
import { ROLES, type Role, roleName } from "./people";
import { isHtml, Rich } from "./rich";
import { Side, SideHead, type TabLink, useCut, usePart } from "./Side";

/** The decisions waiting for the owner, in the order to take them: those that hold work up first, then the oldest. */
export function waitingFirst(chains: Decision[][]): Decision[][] {
  const urgency = (d: Decision) => (d.weight === "blocking" || (d.blocks?.length ?? 0) > 0 ? 0 : 1);
  return chains
    .filter((c) => status(c[0]) === "pending")
    .sort((a, b) => urgency(a[0]) - urgency(b[0]) || a[0].created_at - b[0].created_at);
}

/** Is the user typing? Then a letter is a letter, not a shortcut. */
function typing(e: KeyboardEvent): boolean {
  const el = e.target as HTMLElement | null;
  return !!el && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));
}

/**
 * Keys on a decision's page: 1 to 9 put the focus on that option's button (Enter then chooses it, so one key never
 * decides anything), C goes to the comment, J and K to the next and previous decision waiting, Escape back to the list.
 */
function useDecisionKeys(project: number, id: number, waiting: number[]) {
  // "Decline" on a card with no option to decline opens the decision with the comment box ready.
  useEffect(() => {
    if (window.location.hash === "#feedback") document.querySelector<HTMLTextAreaElement>(".feedback textarea")?.focus();
  }, [id]);
  const navigate = useNavigate();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey || typing(e)) return;
      const k = e.key.toLowerCase();
      const page = document.querySelector(".decision-page");
      if (!page) return;
      if (/^[1-9]$/.test(k)) {
        const button = page.querySelectorAll<HTMLButtonElement>(".option-grid .option-card button.choose")[Number(k) - 1];
        if (!button) return;
        e.preventDefault();
        button.scrollIntoView({ block: "nearest", behavior: "smooth" });
        button.focus({ preventScroll: true });
      } else if (k === "c") {
        const box = page.querySelector<HTMLTextAreaElement>(".feedback textarea");
        if (!box) return;
        e.preventDefault();
        box.focus();
      } else if (k === "j" || k === "k") {
        if (waiting.length === 0) return;
        const at = waiting.indexOf(id);
        const next = at < 0 ? 0 : (at + (k === "j" ? 1 : -1) + waiting.length) % waiting.length;
        if (waiting[next] === id) return;
        e.preventDefault();
        navigate({ to: "/p/$projectId/decisions/$decisionId", params: { projectId: String(project), decisionId: String(waiting[next]) } });
      } else if (k === "escape") {
        e.preventDefault();
        navigate({ to: "/p/$projectId/$tab", params: { projectId: String(project), tab: "decisions" } });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [project, id, waiting.join(","), navigate]);
}

/** Each decision with its rounds, newest first. */
export function threads(all: Decision[]): Decision[][] {
  const next = new Map<number, Decision>();
  for (const d of all) if (d.previous_id !== null) next.set(d.previous_id, d);
  const ids = new Set(all.map((d) => d.id));
  return all
    .filter((d) => d.previous_id === null || !ids.has(d.previous_id))
    .map((root) => {
      const chain = [root];
      let cur = root;
      while (next.has(cur.id)) {
        cur = next.get(cur.id)!;
        chain.push(cur);
      }
      return chain.reverse();
    });
}

type ThreadStatus = "pending" | "sent" | "taken" | "decided";
/** Pending for the owner; feedback sent and a new round awaited; settled by the team; or chosen by the owner. */
export const status = (d: Decision): ThreadStatus =>
  d.state === "decided" ? (d.decided_by === "owner" ? "decided" : "taken") : d.feedback_sent_at ? "sent" : "pending";
const asker = (d: Decision): Role => (d.asked_by in ROLES ? (d.asked_by as Role) : "lead");
const isProposed = (x: Task) => x.state === "todo" && x.stage === "proposed";

/** Pros and cons come as short phrases separated by «; » or new lines. */
export function points(text: string): string[] {
  return text
    .split(/\n|;\s+/)
    .map((x) => x.replace(/^[-•·+−]\s*/, "").trim())
    .filter(Boolean);
}

/** The asker as a face and a sentence. */
function Who({ d, size = 24 }: { d: Decision; size?: number }) {
  return (
    <span className="asker">
      <Avatar role={asker(d)} size={size} />
      {fmt("decisions.asks", { who: roleName(asker(d)) })}
    </span>
  );
}

/** What the tab of a question adds: what it holds up, or how long it has waited. */
const holds = (d: Decision) =>
  (d.blocks?.length ?? 0) > 0 ? count("decisions.stops", d.blocks!.length) : d.weight === "blocking" ? t("decisions.blocking") : ago(d.created_at);

/**
 * Every decision of the project: what waits for the owner first, each question one press from the next; then what the
 * team proposes, what it settled alone and what the owner answered.
 */
export function Decisions({ id, decision }: { id: number; decision?: number }) {
  const q = useQuery({ queryKey: ["decisions", id], queryFn: () => api.decisions(id) });
  const tasks = useQuery({ queryKey: ["tasks", id], queryFn: () => api.tasks(id) });
  const backlog = useQuery({ queryKey: ["backlog", id], queryFn: () => api.backlog(id) });
  const all = threads(q.data ?? []);
  const newest = (x: Decision[], y: Decision[]) => y[0].updated_at - x[0].updated_at;
  // The parity review has a group of its own, so it never buries what is waiting for the owner.
  const chains = all.filter((c) => c[0].kind !== "parity");
  const pending = waitingFirst(chains);
  const sent = chains.filter((c) => status(c[0]) === "sent").sort(newest);
  const taken = chains.filter((c) => status(c[0]) === "taken").sort(newest);
  const decided = all.filter((c) => status(c[0]) === "decided").sort(newest);
  const parity = parityAreas(all.filter((c) => c[0].kind === "parity" && status(c[0]) !== "decided"));
  const proposedTasks = (tasks.data ?? []).filter(isProposed);
  // An idea with its decision open already shows as that decision.
  const proposedIdeas = (backlog.data ?? []).filter(offered);
  const proposals = proposedTasks.length + proposedIdeas.length;

  const lists: { key: string; group: string; title: string; icon: IconName; n: number; note?: string; chains?: Decision[][]; body: () => ReactNode }[] = [
    { key: "proposals", group: "yours", title: t("decisions.proposals"), icon: "ideas", n: proposals, note: t(proposedTasks.length > 0 ? "decisions.proposalsNote" : "decisions.ideasNote"), body: () => <Proposals project={id} tasks={proposedTasks} ideas={proposedIdeas} /> },
    { key: "sent", group: "yours", title: t("decisions.waitingRound"), icon: "send", n: sent.length, note: t("decisions.waitingFeedback"), chains: sent, body: () => <Rows project={id} chains={sent} /> },
    ...parity.map(({ area, chains: c }) => ({
      key: `parity-${area}`,
      group: "parity",
      title: area,
      icon: "layers" as const,
      n: c.length,
      chains: c,
      body: () => (
        <div className="decision-cards">
          {c.map((x) => (
            <PendingCard key={x[0].id} project={id} chain={x} />
          ))}
        </div>
      ),
    })),
    { key: "taken", group: "past", title: t("decisions.takenForYou"), icon: "crew", n: taken.length, note: t("decisions.takenHint"), chains: taken, body: () => <Rows project={id} chains={taken} /> },
    { key: "decided", group: "past", title: t("decisions.yourAnswers"), icon: "history", n: decided.length, note: t("decisions.yourAnswersNote"), chains: decided, body: () => <Rows project={id} chains={decided} /> },
  ];
  const there = lists.filter((l) => l.n > 0);
  const [part] = usePart(there.map((l) => l.key), "");
  if (q.isPending || tasks.isPending || backlog.isPending) return null;
  const params = { projectId: String(id) };
  if (decision === undefined && !part && pending.length > 0)
    return <Navigate to="/p/$projectId/decisions/$decisionId" params={{ ...params, decisionId: String(pending[0][0].id) }} replace />;
  const inChain = (c: Decision[]) => c.some((d) => d.id === decision);
  const open = decision !== undefined ? (pending.some(inChain) ? `d${pending.find(inChain)![0].id}` : (there.find((l) => l.chains?.some(inChain))?.key ?? null)) : part || null;
  const list = decision === undefined ? there.find((l) => l.key === open) : undefined;
  const listParts = (group: string) =>
    there
      .filter((l) => l.group === group)
      .map((l) => ({
        key: l.key,
        title: l.title,
        icon: (
          <span className="bird-disc">
            <Icon name={l.icon} size={17} />
          </span>
        ),
        end: <span className={`badge ${l.key === "proposals" && proposedTasks.length > 0 ? "warn" : ""}`}>{l.n}</span>,
        link: (tab: TabLink) => <Link to="/p/$projectId/$tab" params={{ ...params, tab: "decisions" }} hash={l.key} {...tab} />,
      }));
  return (
    <Side
      label={t("tab.decisions")}
      open={open}
      groups={[
        {
          key: "yours",
          title: t("decisions.yourTurn"),
          parts: [
            ...(pending.length === 0
              ? [
                  {
                    key: "clear",
                    title: t("decisions.nothingPending"),
                    icon: (
                      <span className="state-mark done">
                        <Icon name="check" size={17} />
                      </span>
                    ),
                    link: (tab: TabLink) => (
                      <Link to="/p/$projectId/$tab" params={{ ...params, tab: "decisions" }} {...tab} className={`vtab ${open === null && decision === undefined ? "active" : ""}`} />
                    ),
                  },
                ]
              : pending.map((c) => ({
                  key: `d${c[0].id}`,
                  title: c[0].title,
                  note: holds(c[0]),
                  icon: <Avatar role={asker(c[0])} size={32} />,
                  link: (tab: TabLink) => (
                    <Link to="/p/$projectId/decisions/$decisionId" params={{ ...params, decisionId: String(c[0].id) }} {...tab} className={`${tab.className} wrap`} />
                  ),
                }))),
            ...listParts("yours"),
          ],
        },
        { key: "past", title: t("decisions.past.title"), parts: listParts("past") },
        { key: "parity", title: t("decisions.parity"), parts: listParts("parity") },
      ]}
    >
      {decision !== undefined ? (
        <DecisionPage key={decision} project={id} id={decision} back={there.find((l) => l.key === open)} />
      ) : list ? (
        <article className="decision-list">
          <SideHead title={list.title} note={list.group === "parity" ? t("decisions.parityHint") : list.note} />
          {list.body()}
        </article>
      ) : (
        <div className="all-clear">
          <span className="state-mark done">
            <Icon name="check" size={20} />
          </span>
          <h2>{t("decisions.nothingPending")}</h2>
          <p>{t("decisions.nothingText")}</p>
        </div>
      )}
    </Side>
  );
}

/** The parity review by area, each point in the order it was written, and what holds work up first. */
function parityAreas(chains: Decision[][]): { area: string; chains: Decision[][] }[] {
  const areas = new Map<string, Decision[][]>();
  for (const c of [...chains].sort((x, y) => x[0].id - y[0].id)) {
    const area = c[0].group_title || t("decisions.parity");
    areas.set(area, [...(areas.get(area) ?? []), c]);
  }
  return [...areas].map(([area, list]) => ({ area, chains: list }));
}

function Rows({ project, chains }: { project: number; chains: Decision[][] }) {
  const [find, setFind] = useState("");
  const word = find.trim().toLocaleLowerCase();
  const { shown, more } = useCut(word ? chains.filter((c) => c[0].title.toLocaleLowerCase().includes(word)) : chains);
  return (
    <>
      {chains.length > 12 && <input type="search" className="find" value={find} onChange={(e) => setFind(e.target.value)} placeholder={t("decisions.find")} aria-label={t("decisions.find")} />}
      <ul className="threads">
        {shown.map((c) => (
          <Row key={c[0].id} project={project} chain={c} />
        ))}
      </ul>
      {more}
    </>
  );
}

/** What a waiting decision can be answered with from its card: the recommendation, a no, or Murmuria's call. */
export function quickAnswers(d: Decision): { accept?: DecisionOption; decline?: DecisionOption } {
  const accept = d.options.find((o) => o.recommended);
  const last = d.options[d.options.length - 1];
  // A parity point's last option is to leave it as it is.
  const decline =
    d.options.find((o) => o.effect === "dropped" && o !== accept) ??
    (d.kind === "parity" && last !== accept ? last : undefined);
  return { accept, decline };
}

/** A decision waiting for the owner, at a glance: who asks, the question, what is at stake and the options. */
function PendingCard({ project, chain }: { project: number; chain: Decision[] }) {
  const d = chain[0];
  const blocks = d.blocks ?? [];
  const client = useQueryClient();
  const navigate = useNavigate();
  const { accept, decline } = quickAnswers(d);
  const choose = useMutation({
    mutationFn: ({ option, murmuria }: { option: number; murmuria: boolean }) => api.choose(d.id, option, murmuria),
    onSettled: () => {
      for (const key of ["decisions", "tasks", "backlog"]) client.invalidateQueries({ queryKey: [key, project] });
      client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  const page = { to: "/p/$projectId/decisions/$decisionId", params: { projectId: String(project), decisionId: String(d.id) } } as const;
  return (
    <article className="card decision-card">
      <Link {...page} className="card-cover" aria-label={d.title} />
      <span className="decision-card-head">
        <Who d={d} />
        {blocks.length > 0 ? (
          blocks.map((b) => (
            <span key={b.task_id} className="chip warn" title={b.title}>
              <Icon name="pause" /> {fmt("decisions.holds", { id: b.task_id })}
            </span>
          ))
        ) : (
          d.weight === "blocking" && (
            <span className="chip warn">
              <Icon name="pause" /> {t("decisions.blocking")}
            </span>
          )
        )}
      </span>
      <strong className="decision-title">{d.title}</strong>
      {d.summary ? <p>{d.summary}</p> : d.context && <p className="muted clamp">{d.context}</p>}
      {d.options.length > 0 && (
        <ul className="option-preview">
          {d.options.map((o) => (
            <li key={o.id} className={o.recommended ? "recommended" : ""} title={o.recommended ? t("decisions.recommended") : undefined}>
              {o.recommended ? (
                <span role="img" aria-label={t("decisions.recommended")}>
                  <Icon name="star" size={14} />
                </span>
              ) : (
                <span className="dot" />
              )}
              <span>{o.label}</span>
            </li>
          ))}
        </ul>
      )}
      {chain.length > 1 && <span className="faint round">{fmt("decisions.round", { n: d.round })}</span>}
      <div className="quick" role="group" aria-label={t("decisions.quick")}>
        {accept && (
          <button
            className="small primary"
            disabled={choose.isPending}
            title={fmt("decisions.quick.acceptHint", { option: accept.label })}
            onClick={() => choose.mutate({ option: accept.id, murmuria: false })}
          >
            <Icon name="check" size={15} /> {t("decisions.quick.accept")}
          </button>
        )}
        <button
          className="small"
          disabled={choose.isPending}
          title={decline ? fmt("decisions.quick.declineHint", { option: decline.label }) : t("decisions.quick.declineOpen")}
          onClick={() =>
            decline ? choose.mutate({ option: decline.id, murmuria: false }) : navigate({ ...page, hash: "feedback" })
          }
        >
          <Icon name="x" size={15} /> {t("decisions.quick.decline")}
        </button>
        {accept && (
          <button
            className="small"
            disabled={choose.isPending}
            title={t("decisions.quick.delegateHint")}
            onClick={() => choose.mutate({ option: accept.id, murmuria: true })}
          >
            <Icon name="sparkle" size={15} /> {t("decisions.quick.delegate")}
          </button>
        )}
        <Link {...page} className="link-btn report-link">
          {t("decisions.quick.report")} <Icon name="arrow" size={15} />
        </Link>
      </div>
    </article>
  );
}

/** What the team proposes and waits for the owner's go-ahead: new tasks (manual mode) and ideas for the backlog. */
function Proposals({ project, tasks, ideas }: { project: number; tasks: Task[]; ideas: BacklogEntry[] }) {
  const client = useQueryClient();
  const refresh = () => {
    for (const key of ["tasks", "backlog", "graph"]) client.invalidateQueries({ queryKey: [key, project] });
    client.invalidateQueries({ queryKey: ["projects"] });
  };
  const approve = useMutation({ mutationFn: (task: number) => api.approveTask(task), onSettled: refresh });
  const reject = useMutation({ mutationFn: (task: number) => api.setTaskState(task, "cancelled"), onSettled: refresh });
  const idea = useDecideBacklog();
  // Answered from the list: the decision is opened and taken in one go, and stays on record like any other.
  const quick = useMutation({
    mutationFn: async ({ e, effect }: { e: BacklogEntry; effect: string }) => {
      const d = await api.decideBacklog(e.id, decisionRequest(e, tx));
      const option = d.options.find((o) => o.effect === effect);
      return option ? api.choose(d.id, option.id) : d;
    },
    onSettled: () => {
      for (const key of ["backlog", "decisions"]) client.invalidateQueries({ queryKey: [key, project] });
      client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  const { shown: shownIdeas, more } = useCut([...ideas].sort((a, b) => b.created_at - a.created_at), 8);
  const all = useMutation({
    mutationFn: async () => {
      for (const x of tasks) await api.approveTask(x.id);
    },
    onSettled: refresh,
  });
  return (
    <>
      {tasks.length > 1 && (
        <button className="primary approve-all" disabled={all.isPending} onClick={() => all.mutate()}>
          <Icon name="check" /> {fmt("decisions.approveAll", { n: tasks.length })}
        </button>
      )}
      <ul className="proposals">
        {tasks.map((x) => (
          <li key={`t${x.id}`} className="proposal">
            <Icon name="board" />
            <div>
              <strong>{x.title}</strong>
              <Details label={t("decisions.whatItDoes")}>
                <p className="pre">{x.objective}</p>
              </Details>
            </div>
            <span className="proposal-actions">
              <button className="small ghost" disabled={reject.isPending} onClick={() => reject.mutate(x.id)}>
                {t("decisions.notNow")}
              </button>
              <button className="small" disabled={approve.isPending} onClick={() => approve.mutate(x.id)}>
                <Icon name="check" /> {t("board.approve")}
              </button>
            </span>
          </li>
        ))}
        {shownIdeas.map((e) => (
          <li key={`b${e.id}`} className="proposal">
            <Icon name="ideas" />
            <div>
              <strong>{e.title}</strong>
              {e.details && (
                <Details label={t("decisions.whatItIs")}>
                  <p className="pre">{e.details}</p>
                </Details>
              )}
            </div>
            <span className="proposal-actions quick-idea">
              {(
                [
                  ["planned", "backlogDecision.accept", "check"],
                  ["", "backlogDecision.later", "clock"],
                  ["dropped", "backlogDecision.drop", "x"],
                ] as const
              ).map(([effect, word, icon]) => (
                <button
                  key={word}
                  className={`small${effect === "planned" ? " primary" : ""}`}
                  disabled={quick.isPending}
                  onClick={() => quick.mutate({ e, effect })}
                >
                  <Icon name={icon} size={15} /> {tx(word)}
                </button>
              ))}
              <button className="small ghost" title={t("backlog.decideHint")} disabled={idea.isPending} onClick={() => idea.mutate(e)}>
                {t("decisions.quick.report")} <Icon name="arrow" size={15} />
              </button>
            </span>
          </li>
        ))}
      </ul>
      {more}
    </>
  );
}

function Row({ project, chain }: { project: number; chain: Decision[] }) {
  const d = chain[0];
  const st = status(d);
  const chosen = d.options.find((o) => o.id === d.chosen);
  return (
    <li>
      <Link
        to="/p/$projectId/decisions/$decisionId"
        params={{ projectId: String(project), decisionId: String(d.id) }}
        className={`thread ${st}`}
      >
        <Avatar role={asker(d)} size={22} />
        <span className="title">{d.title}</span>
        <span className="thread-outcome">
          {st === "sent"
            ? t("decisions.waitingFeedback")
            : chosen
              ? chosen.label
              : t(st === "taken" ? "decisions.notNeeded" : "decisions.answeredFree")}
        </span>
        <time className="faint">{ago(d.updated_at)}</time>
        <Icon name="right" size={16} />
      </Link>
    </li>
  );
}

/** More on request: a quiet disclosure, closed by default. */
export function Details({ label, children }: { label: string; children: ReactNode }) {
  return (
    <details className="more">
      <summary>
        <Icon name="info" size={15} /> {label}
      </summary>
      <div className="more-body">{children}</div>
    </details>
  );
}

/** Save a text field a moment after the last keystroke, and on blur. */
function useAutosave(initial: string, save: (v: string) => void) {
  const [value, setValue] = useState(initial);
  const last = useRef(initial);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => {
    // Someone else changed it (another window): take it unless the user is typing.
    if (timer.current === undefined && initial !== last.current) {
      last.current = initial;
      setValue(initial);
    }
  }, [initial]);
  const flush = (v: string) => {
    window.clearTimeout(timer.current);
    timer.current = undefined;
    if (v !== last.current) {
      last.current = v;
      save(v);
    }
  };
  const change = (v: string) => {
    setValue(v);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => flush(v), 700);
  };
  return { value, change, flush: () => flush(value) };
}

/** Which of the two yeses that buy extra usage a decision asks for, read from what its options do. */
function extraStep(d: Decision): "first" | "second" | null {
  if (d.options.some((o) => o.effect === "extra_confirm")) return "second";
  if (d.options.some((o) => o.effect === "extra_yes")) return "first";
  return null;
}

/** What the agent wrote before Trina worded the question, from its draft; empty when there is none or it cannot be read. */
export function draftText(draft: string): string {
  try {
    const text = (JSON.parse(draft) as { text?: unknown }).text;
    return typeof text === "string" ? text.trim() : "";
  } catch {
    return "";
  }
}

export function DecisionPage({ project, id, back }: { project: number; id: number; back?: { key: string; title: string } }) {
  const q = useQuery({ queryKey: ["decisions", project], queryFn: () => api.decisions(project) });
  const backlog = useQuery({ queryKey: ["backlog", project], queryFn: () => api.backlog(project) });
  const client = useQueryClient();
  const [shownId, setShownId] = useState<number | null>(null);
  // Answered on this visit: what it says next is what was chosen and the way to the following question.
  const [answered, setAnswered] = useState(false);
  const chain = threads(q.data ?? []).find((c) => c.some((d) => d.id === id));
  const linked = chain?.find((d) => d.backlog_id !== null)?.backlog_id;
  const entry = linked ? (backlog.data ?? []).find((e) => e.id === linked) : undefined;
  const refresh = () => {
    for (const key of ["decisions", "tasks", "backlog"]) client.invalidateQueries({ queryKey: [key, project] });
    client.invalidateQueries({ queryKey: ["projects"] });
  };
  const choose = useMutation({
    mutationFn: ({ option, murmuria = false }: { option: number; murmuria?: boolean }) => api.choose(chain![0].id, option, murmuria),
    onSuccess: () => setAnswered(true),
    onSettled: refresh,
  });
  const feedback = useMutation({ mutationFn: () => api.feedback(chain![0].id), onSuccess: () => setAnswered(true), onSettled: refresh });
  const comment = useMutation({ mutationFn: (c: string) => api.comment(chain![0].id, c), onSettled: refresh });
  const latest = chain?.[0];
  const commentBox = useAutosave(latest?.comment ?? "", (v) => comment.mutate(v));
  const queue = waitingFirst(threads(q.data ?? []).filter((c) => c[0].kind !== "parity" || latest?.kind === "parity")).map((c) => c[0]);
  const waiting = queue.map((d) => d.id);
  const following = queue.find((d) => d.id !== latest?.id);
  useDecisionKeys(project, latest?.id ?? id, waiting);
  if (!chain || !latest) return q.isPending ? null : <p className="empty-line">{t("decisions.gone")}</p>;
  const shown = chain.find((d) => d.id === shownId) ?? latest;
  const current = shown.id === latest.id;
  const st = status(shown);
  const open = current && (st === "pending" || st === "sent");
  // A new round takes the blocked tasks over, so the newest round says which tasks wait.
  const blocks = current ? (latest.blocks ?? []) : [];
  const best = shown.options.find((o) => o.recommended);
  const chosen = shown.options.find((o) => o.id === shown.chosen);
  const free = shown.options.length === 0;
  const anything = shown.options.some((o) => o.starred || o.note.trim()) || commentBox.value.trim() !== "";
  const who = roleName(asker(shown));
  const step = extraStep(shown);
  const original = shown.written_by === "trina" ? draftText(shown.draft) : "";
  const failed = choose.isError || feedback.isError;
  return (
    <article className="decision-page">
      {back && (
        <Link className="crumbs link-btn" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "decisions" }} hash={back.key}>
          <Icon name="back" size={16} /> {back.title}
        </Link>
      )}
      {answered && !open && (
        <div className="answered" role="status">
          <Icon name="check" size={18} />
          <span>{chosen ? fmt("decisions.youChose", { label: chosen.label }) : t("decisions.sentNow")}</span>
          {following && (
            <Link className="btn primary" to="/p/$projectId/decisions/$decisionId" params={{ projectId: String(project), decisionId: String(following.id) }}>
              {t("decisions.next")} <Icon name="arrow" size={16} />
            </Link>
          )}
        </div>
      )}
      <header className="decision-hero">
        <Who d={shown} size={30} />
        <h2>{shown.title}</h2>
        {shown.summary && <p className="lead-line">{shown.summary}</p>}
        <div className="hero-facts">
          {entry && (
            <Link className="chip info" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "backlog" }}>
              <Icon name="ideas" /> {fmt("backlogDecision.from", { title: entry.title })}
            </Link>
          )}
          {blocks.map((b) => (
            <Link key={b.task_id} className="chip warn" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "board" }}>
              <Icon name="pause" /> {fmt("decisions.holdsTask", { id: b.task_id, title: b.title })}
            </Link>
          ))}
          {st === "decided" && chosen && (
            <span className="chip ok">
              <Icon name="check" /> {fmt("decisions.youChose", { label: chosen.label })}
            </span>
          )}
          {st === "taken" && chosen && (
            <span className="chip info">
              <Icon name="check" /> {fmt("decisions.teamChose", { label: chosen.label })}
            </span>
          )}
          {st === "taken" && !chosen && <span className="chip info">{t("decisions.notNeededHint")}</span>}
          {shown.request_id !== null && <PlanChip project={project} request={shown.request_id} />}
          {step && (
            <span className="chip info">
              <Icon name="bolt" /> {t(`decision.extra.${step}`)}
            </span>
          )}
        </div>
        {st === "taken" && current && shown.purpose === "behalf" && <p className="hint">{t("plan.revokeHint")}</p>}
        {shown.written_by === "draft" && <p className="hint">{t("decisions.asWritten")}</p>}
        {shown.context && shown.context !== shown.title && !isHtml(shown.context) && (
          <Details label={t("decisions.context")}>
            <p className="pre">{shown.context}</p>
          </Details>
        )}
      </header>
      {(shown.why || shown.improves) && (
        <div className="reasons">
          {([["decisions.why", shown.why], ["decisions.improves", shown.improves]] as const).map(
            ([key, text]) =>
              text && (
                <section key={key} className="tile">
                  <h3>{t(key)}</h3>
                  <p>{text}</p>
                </section>
              ),
          )}
        </div>
      )}
      {shown.context && isHtml(shown.context) && (
        <section className="decision-report" aria-label={t("decisions.report")}>
          <Rich text={shown.context} title={shown.title} />
        </section>
      )}
      {chain.length > 1 && (
        <div className="rounds segmented" role="tablist">
          {chain.map((d) => (
            <button
              key={d.id}
              role="tab"
              aria-selected={d.id === shown.id}
              className={d.id === shown.id ? "on" : ""}
              onClick={() => setShownId(d.id)}
            >
              {fmt("decisions.round", { n: d.round })}
            </button>
          ))}
        </div>
      )}
      {!current && <p className="hint">{t("decisions.past")}</p>}
      {best && open && (
        <div className="verdict">
          <Icon name="star" size={18} />
          <div>
            <strong>{fmt("decisions.recommends", { who, label: best.label })}</strong>
            {shown.recommendation && <p>{shown.recommendation}</p>}
          </div>
          <span className="verdict-acts" role="group" aria-label={t("decisions.quick")}>
            <button className="primary" disabled={choose.isPending} onClick={() => choose.mutate({ option: best.id })}>
              <Icon name="check" size={16} /> {t("decisions.quick.accept")}
            </button>
            <button disabled={choose.isPending} title={t("decisions.quick.delegateHint")} onClick={() => choose.mutate({ option: best.id, murmuria: true })}>
              <Icon name="sparkle" size={16} /> {t("decisions.quick.delegate")}
            </button>
          </span>
        </div>
      )}
      {failed && <p className="field-error" role="alert">{t("decisions.failed")}</p>}
      {!free && (
        <div className="option-grid">
          {shown.options.map((o) => (
            <OptionCard
              key={o.id}
              project={project}
              o={o}
              chosen={shown.chosen === o.id}
              open={open}
              revisable={current && !open}
              onChoose={() => choose.mutate({ option: o.id })}
              busy={choose.isPending}
            />
          ))}
        </div>
      )}
      {current && (open || shown.comment) && (
        <section className="card feedback">
          <label htmlFor={`comment-${latest.id}`}>
            {free ? fmt("decisions.yourAnswer", { who }) : t("decisions.comment")}
          </label>
          {open ? (
            <>
              <textarea
                id={`comment-${latest.id}`}
                value={commentBox.value}
                onChange={(e) => commentBox.change(e.target.value)}
                onBlur={commentBox.flush}
                placeholder={free ? t("decisions.answerPlaceholder") : t("decisions.commentPlaceholder")}
                rows={free ? 5 : 3}
              />
              <div className="actions">
                {latest.feedback_sent_at && <span className="hint">{t("decisions.sent")}</span>}
                <button
                  className={free ? "primary" : ""}
                  disabled={!anything || feedback.isPending}
                  onClick={() => {
                    commentBox.flush();
                    feedback.mutate();
                  }}
                >
                  <Icon name="send" size={16} />
                  {free || blocks.length > 0 ? fmt("decisions.sendTo", { who }) : t("decisions.again")}
                </button>
              </div>
            </>
          ) : (
            <p className="pre">{shown.comment}</p>
          )}
        </section>
      )}
      {original && (
        <Details label={t("decisions.original")}>
          <p className="pre">{original}</p>
        </Details>
      )}
      <p className="keys-hint">
        {open && !free && (
          <>
            <kbd>1</kbd>–<kbd>{Math.min(9, shown.options.length)}</kbd> {t("keys.option")}{" "}
          </>
        )}
        {open && (
          <>
            <kbd>C</kbd> {t("keys.comment")}{" "}
          </>
        )}
        {waiting.length > 1 && (
          <>
            <kbd>J</kbd> <kbd>K</kbd> {t("keys.nextPrev")}{" "}
          </>
        )}
        <kbd>Esc</kbd> {t("keys.back")}
      </p>
    </article>
  );
}

/** The way to the plan of the request a decision of Project direction's belongs to. */
function PlanChip({ project, request }: { project: number; request: number }) {
  const q = useQuery({ queryKey: ["requests", project], queryFn: () => api.requests(project) });
  const r = q.data?.find((x) => x.id === request);
  if (!r) return null;
  return (
    <Link className="chip info" to="/p/$projectId/requests/$number" params={{ projectId: String(project), number: String(r.number) }}>
      <Icon name="docs" /> {fmt("plan.of", { code: r.code })}
    </Link>
  );
}

function OptionCard(props: {
  project: number;
  o: DecisionOption;
  chosen: boolean;
  /** Still to decide: the owner can star, note and choose. */
  open: boolean;
  /** Settled, but the owner may still pick another. */
  revisable: boolean;
  busy: boolean;
  onChoose: () => void;
}) {
  const { project, o, chosen, open } = props;
  const client = useQueryClient();
  const patch = useMutation({
    mutationFn: (p: { starred?: boolean; note?: string }) => api.patchOption(o.id, p),
    onMutate: (p) => {
      // Optimistic: the star turns on at once.
      client.setQueryData<Decision[]>(["decisions", project], (all) =>
        all?.map((d) => ({ ...d, options: d.options.map((x) => (x.id === o.id ? { ...x, ...p } : x)) })),
      );
    },
    onSettled: () => client.invalidateQueries({ queryKey: ["decisions", project] }),
  });
  const note = useAutosave(o.note, (v) => patch.mutate({ note: v }));
  const [writing, setWriting] = useState(false);
  const pros = points(o.pros);
  const cons = points(o.cons);
  return (
    <div className={`card option-card ${chosen ? "chosen" : ""} ${o.recommended ? "recommended" : ""}`}>
      {o.media && <img src={api.mediaUrl(project, o.media)} alt={o.label} loading="lazy" />}
      <div className="option-head">
        <strong>{o.label}</strong>
        {o.recommended && <span className="chip info">{t("decisions.recommended")}</span>}
        {chosen && <span className="chip ok">{t("decisions.chosen")}</span>}
        {open && (
          <button
            className={`icon star ${o.starred ? "on" : ""}`}
            aria-pressed={o.starred}
            aria-label={t("decisions.star")}
            title={t("decisions.star")}
            onClick={() => patch.mutate({ starred: !o.starred })}
          >
            <Icon name="star" />
          </button>
        )}
      </div>
      {o.summary && <p>{o.summary}</p>}
      {(pros.length > 0 || cons.length > 0) && (
        <div className="pros-cons">
          {pros.length > 0 && (
            <ul className="pros" aria-label={t("decisions.pros")}>
              {pros.map((x) => (
                <li key={x}>
                  <Icon name="check" size={15} />
                  {x}
                </li>
              ))}
            </ul>
          )}
          {cons.length > 0 && (
            <ul className="cons" aria-label={t("decisions.cons")}>
              {cons.map((x) => (
                <li key={x}>
                  <Icon name="x" size={15} />
                  {x}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      {o.body && o.body !== o.summary && (
        <Details label={t("decisions.moreDetail")}>
          <p className="pre">{o.body}</p>
        </Details>
      )}
      {open && (writing || note.value) ? (
        <textarea
          className="note"
          value={note.value}
          onChange={(e) => note.change(e.target.value)}
          onBlur={() => {
            note.flush();
            if (!note.value) setWriting(false);
          }}
          placeholder={t("decisions.notePlaceholder")}
          aria-label={t("decisions.note")}
          rows={2}
          autoFocus={writing && !o.note}
        />
      ) : (
        !open &&
        o.note && (
          <p className="note-read">
            <Icon name="edit" size={14} /> {o.note}
          </p>
        )
      )}
      {(open || (props.revisable && !chosen)) && (
        <div className="actions">
          {open && !writing && !note.value && (
            <button className="small ghost" onClick={() => setWriting(true)}>
              <Icon name="edit" size={15} /> {t("decisions.note")}
            </button>
          )}
          <button className={`small choose ${o.recommended && open ? "primary" : ""}`} disabled={props.busy} onClick={props.onChoose}>
            {open ? t("decisions.choose") : t("decisions.chooseInstead")}
          </button>
        </div>
      )}
    </div>
  );
}
