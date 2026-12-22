import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";
import {
  api,
  type BacklogEntry,
  type BacklogKind,
  type BacklogState,
  type Decision,
  type Message,
  type Task,
  type TaskState,
} from "./api";
import { capText, parseCap } from "./caps";
import { ago, fmt, t, tx } from "./i18n";
import { SettingsPanel } from "./Settings";

export type Tab = "chat" | "board" | "decisions" | "backlog" | "settings";
const TABS: Tab[] = ["chat", "board", "decisions", "backlog", "settings"];

export function ProjectView({ id, tab, decision }: { id: number; tab: Tab; decision?: number }) {
  const client = useQueryClient();
  const autorun = useMutation({
    mutationFn: (on: boolean) => api.setAutorun(id, on),
    onSettled: () => client.invalidateQueries({ queryKey: ["projects"] }),
  });
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const p = projects.data?.find((x) => x.id === id);
  const caps = useQuery({ queryKey: ["caps", id], queryFn: () => api.caps(id) });
  const usage = useQuery({ queryKey: ["usage", id], queryFn: () => api.usage(id), refetchInterval: 30_000 });
  const over = usage.data ? Object.values(usage.data).find((w) => w.over)?.over : undefined;
  if (!p) return <div className="empty-state">{projects.isPending ? null : t("app.pick")}</div>;
  const counts: Partial<Record<Tab, number>> = {
    board: p.todo + p.working + p.waiting + p.blocked,
    decisions: p.pending_decisions,
    backlog: p.open_backlog,
  };
  return (
    <section className="project-view">
      <header className="project-head">
        <div>
          <h1>{p.name}</h1>
          {p.description && <p className="muted">{p.description}</p>}
        </div>
        <div className="head-side">
          {!p.folder ? (
            <span className="chip">{t("project.noFolder")}</span>
          ) : p.autorun ? (
            <button className="small" disabled={autorun.isPending} onClick={() => autorun.mutate(false)}>
              ❚❚ {t("project.pause")}
            </button>
          ) : (
            <>
              <span className="chip stopped">{t("project.stopped")}</span>
              <button className="small primary" disabled={autorun.isPending} onClick={() => autorun.mutate(true)}>
                ▶ {t("project.resume")}
              </button>
            </>
          )}
          {over && (
            <span className="chip stopped" title={capText({ window: over.window, used: Math.floor(over.used_pct), cap: Math.round(over.cap_pct), resumesAt: over.resumes_at })}>
              {t("caps.reached")}
            </span>
          )}
          {caps.data && (
            <span className="chip" title={t("caps.weekly")}>
              {t("caps.weekly")} · {Math.round(caps.data.weekly.pct)} %
            </span>
          )}
        </div>
      </header>
      <nav className="tabs" role="tablist">
        {TABS.map((k) => (
          <Link
            key={k}
            role="tab"
            aria-selected={tab === k}
            to="/p/$projectId/$tab"
            params={{ projectId: String(id), tab: k }}
            className={`tab ${tab === k ? "active" : ""}`}
          >
            {t(`tab.${k}`)}
            {!!counts[k] && <span className={`badge ${k === "decisions" ? "warn" : ""}`}>{counts[k]}</span>}
          </Link>
        ))}
      </nav>
      <div className="tab-body">
        {tab === "chat" && <Chat id={id} />}
        {tab === "board" && <Board id={id} />}
        {tab === "decisions" && (decision ? <DecisionPage project={id} id={decision} /> : <Decisions id={id} />)}
        {tab === "backlog" && <Backlog id={id} />}
        {tab === "settings" && <SettingsPanel project={id} />}
      </div>
    </section>
  );
}

// ---- Chat -------------------------------------------------------------------------------------------------------

function notice(m: Message): string {
  const [code, ...rest] = m.body.split("|");
  if (code === "task_done") {
    const [id, title, branch] = rest;
    return branch ? fmt("notice.task_done", { id, title, branch }) : fmt("notice.task_done_here", { id, title });
  }
  if (code === "task_cap" || code === "lead_cap") {
    const hold = parseCap(m.body);
    return hold ? `${tx(`notice.${code}`)} ${capText(hold)}` : tx(`notice.${code}`);
  }
  if (code === "task_waiting" || code === "task_blocked") {
    const [id, title] = rest;
    return fmt(`notice.${code}`, { id, title });
  }
  return tx(`notice.${code}`);
}

function Chat({ id }: { id: number }) {
  const client = useQueryClient();
  const q = useQuery({ queryKey: ["messages", id], queryFn: () => api.messages(id) });
  const [text, setText] = useState("");
  const end = useRef<HTMLDivElement>(null);
  const send = useMutation({
    mutationFn: (body: string) => api.send(id, body),
    onMutate: async (body) => {
      // Optimistic: the message shows at once.
      await client.cancelQueries({ queryKey: ["messages", id] });
      const before = client.getQueryData<{ messages: Message[]; lead_busy: boolean }>(["messages", id]);
      if (before) {
        const draft: Message = {
          id: -Date.now(),
          project_id: id,
          author: "user",
          kind: "text",
          body,
          created_at: Date.now(),
        };
        client.setQueryData(["messages", id], { messages: [...before.messages, draft], lead_busy: true });
      }
      return { before };
    },
    onError: (_e, body, ctx) => {
      if (ctx?.before) client.setQueryData(["messages", id], ctx.before);
      setText(body);
    },
    onSettled: () => client.invalidateQueries({ queryKey: ["messages", id] }),
  });
  const messages = q.data?.messages ?? [];
  useEffect(() => {
    // A block body: scrollIntoView returns a promise in recent browsers, which React would take as a cleanup.
    void end.current?.scrollIntoView({ block: "end" });
  }, [messages.length, q.data?.lead_busy]);
  const submit = () => {
    const body = text.trim();
    if (!body) return;
    setText("");
    send.mutate(body);
  };
  return (
    <div className="chat">
      <div className="messages" aria-live="polite">
        {q.isSuccess && messages.length === 0 && <p className="empty-line">{t("chat.empty")}</p>}
        {messages.map((m) =>
          m.kind === "text" ? (
            <article key={m.id} className={`bubble ${m.author}`}>
              <header>
                <span>{m.author === "user" ? t("chat.you") : t("chat.lead")}</span>
                <time>{ago(m.created_at)}</time>
              </header>
              <p>{m.body}</p>
            </article>
          ) : (
            <p key={m.id} className={`notice ${m.kind} ${m.body.split("|")[0]}`} role="status">
              {notice(m)}
            </p>
          ),
        )}
        {q.data?.lead_busy && (
          <p className="thinking" role="status">
            <span className="murmur" aria-hidden="true">
              <i />
              <i />
              <i />
            </span>
            {t("chat.thinking")}
          </p>
        )}
        <div ref={end} />
      </div>
      <form
        className="composer"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <textarea
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              submit();
            }
          }}
          placeholder={t("chat.placeholder")}
          rows={1}
          autoFocus
        />
        <button className="primary" disabled={!text.trim()}>
          {t("chat.send")}
        </button>
      </form>
    </div>
  );
}

// ---- Board ------------------------------------------------------------------------------------------------------

const COLUMNS: TaskState[] = ["waiting_user", "todo", "working", "blocked", "paused", "done"];

function Board({ id }: { id: number }) {
  const q = useQuery({ queryKey: ["tasks", id], queryFn: () => api.tasks(id) });
  const tasks = q.data ?? [];
  if (q.isSuccess && tasks.length === 0) return <p className="empty-line">{t("board.empty")}</p>;
  const shown = COLUMNS.filter((c) => c !== "paused" || tasks.some((x) => x.state === "paused"));
  return (
    <div className="board">
      {shown.map((c) => {
        const list = tasks.filter((x) => x.state === c);
        return (
          <section key={c} className={`column ${c}`}>
            <h3>
              {t(`state.${c}`)} <span className="count">{list.length}</span>
            </h3>
            {list.map((task) => (
              <TaskCard key={task.id} task={task} />
            ))}
          </section>
        );
      })}
    </div>
  );
}

function TaskCard({ task }: { task: Task }) {
  const client = useQueryClient();
  const refresh = () => {
    client.invalidateQueries({ queryKey: ["tasks", task.project_id] });
    client.invalidateQueries({ queryKey: ["projects"] });
  };
  const set = useMutation({ mutationFn: (s: TaskState) => api.setTaskState(task.id, s), onSettled: refresh });
  const [answer, setAnswer] = useState("");
  const reply = useMutation({
    mutationFn: () => api.answerTask(task.id, answer.trim()),
    onSuccess: () => setAnswer(""),
    onSettled: refresh,
  });
  const [open, setOpen] = useState(task.state === "waiting_user");
  const findings = useQuery({
    queryKey: ["findings", task.id, task.updated_at],
    queryFn: () => api.findings(task.id),
    enabled: open && (task.state === "blocked" || task.review_round > 0),
  });
  const actions: [TaskState, string][] =
    task.state === "done" || task.state === "cancelled"
      ? [["todo", t("task.reopen")]]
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
  const paused = task.state === "todo" && task.paused_until && task.paused_until > Date.now();
  const hold = task.state === "todo" ? parseCap(task.pause_reason) : null;
  return (
    <details
      className={`card task ${task.state}`}
      name={`tasks-${task.project_id}`}
      open={open}
      onToggle={(e) => setOpen((e.target as HTMLDetailsElement).open)}
    >
      <summary>
        <span className="title">{task.title}</span>
        <span className="task-meta">
          {task.state === "working" && (
            <span className="chip busy">
              <span className="murmur" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              {tx(`stage.${task.stage}`)}
            </span>
          )}
          {task.review_round > 0 && task.state !== "done" && (
            <span className="chip">{fmt("task.round", { n: task.review_round })}</span>
          )}
          {task.size === "small" && <span className="chip">{t("task.small")}</span>}
          <span className="muted small">
            #{task.id} · {ago(task.updated_at)}
          </span>
        </span>
      </summary>
      {task.state === "waiting_user" && (
        <form
          className="answer"
          onSubmit={(e) => {
            e.preventDefault();
            if (answer.trim()) reply.mutate();
          }}
        >
          <p className="question">{task.waiting_for}</p>
          <textarea
            value={answer}
            onChange={(e) => setAnswer(e.target.value)}
            placeholder={t("task.answer")}
            rows={2}
          />
          <button className="small primary" disabled={!answer.trim() || reply.isPending}>
            {t("task.send")}
          </button>
        </form>
      )}
      {hold && <p className="hint cap-hold">{capText(hold)}</p>}
      {!hold && paused && <p className="hint">{task.pause_reason === "limit" ? t("task.limit") : t("task.cli")}</p>}
      {task.state === "blocked" && task.outcome && (
        <p className="why">
          <strong>{t("task.why")}:</strong> {task.outcome}
        </p>
      )}
      {task.state === "done" && task.outcome && <p className="pre outcome">{task.outcome}</p>}
      {task.plan && (
        <details className="plan">
          <summary>{t("task.plan")}</summary>
          <p className="pre">{task.plan}</p>
        </details>
      )}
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
      {task.state !== "done" && task.objective && <p className="pre">{task.objective}</p>}
      {task.state !== "done" && task.done_when && (
        <p>
          <strong>{t("task.doneWhen")}:</strong> {task.done_when}
        </p>
      )}
      {actions.length > 0 && (
        <div className="actions">
          {actions.map(([s, label]) => (
            <button key={s} className="small" disabled={set.isPending} onClick={() => set.mutate(s)}>
              {label}
            </button>
          ))}
        </div>
      )}
    </details>
  );
}

// ---- Decisions --------------------------------------------------------------------------------------------------

/** Each decision with its rounds, newest first. */
function threads(all: Decision[]): Decision[][] {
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

type ThreadStatus = "pending" | "sent" | "decided";
const status = (d: Decision): ThreadStatus =>
  d.state === "decided" ? "decided" : d.feedback_sent_at ? "sent" : "pending";

function Decisions({ id }: { id: number }) {
  const q = useQuery({ queryKey: ["decisions", id], queryFn: () => api.decisions(id) });
  const all = q.data ?? [];
  if (q.isSuccess && all.length === 0) return <p className="empty-line">{t("decisions.empty")}</p>;
  const order: Record<ThreadStatus, number> = { pending: 0, sent: 1, decided: 2 };
  const groups = new Map<string, Decision[][]>();
  for (const chain of threads(all).sort(
    (a, b) => order[status(a[0])] - order[status(b[0])] || b[0].updated_at - a[0].updated_at,
  )) {
    const g = chain[0].group_title ?? "";
    groups.set(g, [...(groups.get(g) ?? []), chain]);
  }
  return (
    <div className="decision-groups">
      {[...groups].map(([title, list]) => (
        <section key={title} className="card group">
          <h3>{title || t("decisions.noGroup")}</h3>
          <ul className="threads">
            {list.map((chain) => {
              const d = chain[0];
              const st = status(d);
              return (
                <li key={d.id}>
                  <Link
                    to="/p/$projectId/decisions/$decisionId"
                    params={{ projectId: String(id), decisionId: String(d.id) }}
                    className={`thread ${st}`}
                  >
                    <span className={`dot ${st === "pending" ? "warn" : st === "sent" ? "busy" : ""}`} />
                    <span className="title">{d.title}</span>
                    {chain.length > 1 && <span className="muted small">{fmt("decisions.rounds", { n: chain.length })}</span>}
                    <span className={`chip ${st === "decided" ? "ok" : ""}`}>
                      {st === "decided"
                        ? t("decisions.decided")
                        : st === "sent"
                          ? t("decisions.waitingFeedback")
                          : t("decisions.pending")}
                    </span>
                    <time className="muted small">{ago(d.updated_at)}</time>
                  </Link>
                </li>
              );
            })}
          </ul>
        </section>
      ))}
    </div>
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

function DecisionPage({ project, id }: { project: number; id: number }) {
  const q = useQuery({ queryKey: ["decisions", project], queryFn: () => api.decisions(project) });
  const client = useQueryClient();
  const navigate = useNavigate();
  const [shownId, setShownId] = useState<number | null>(null);
  const chain = threads(q.data ?? []).find((c) => c.some((d) => d.id === id));
  const refresh = () => {
    client.invalidateQueries({ queryKey: ["decisions", project] });
    client.invalidateQueries({ queryKey: ["projects"] });
  };
  const choose = useMutation({ mutationFn: (o: number) => api.choose(chain![0].id, o), onSettled: refresh });
  const feedback = useMutation({ mutationFn: () => api.feedback(chain![0].id), onSettled: refresh });
  const comment = useMutation({ mutationFn: (c: string) => api.comment(chain![0].id, c), onSettled: refresh });
  const latest = chain?.[0];
  const commentBox = useAutosave(latest?.comment ?? "", (v) => comment.mutate(v));
  if (!chain || !latest) return q.isPending ? null : <p className="empty-line">{t("decisions.empty")}</p>;
  const shown = chain.find((d) => d.id === shownId) ?? latest;
  const current = shown.id === latest.id;
  const decided = shown.state === "decided";
  const editable = current && !decided;
  const options = decided
    ? [...shown.options].sort((a, b) => Number(b.id === shown.chosen) - Number(a.id === shown.chosen))
    : shown.options;
  const anything = shown.options.some((o) => o.starred || o.note.trim()) || commentBox.value.trim() !== "";
  return (
    <article className="decision-page">
      <nav className="crumbs">
        <button className="link" onClick={() => navigate({ to: "/p/$projectId/$tab", params: { projectId: String(project), tab: "decisions" } })}>
          ← {t("decisions.back")}
        </button>
        {latest.group_title && <span className="muted"> · {latest.group_title}</span>}
      </nav>
      <header className="decision-head">
        <h2>{latest.title}</h2>
        <span className={`chip ${status(latest) === "decided" ? "ok" : ""}`}>
          {status(latest) === "decided"
            ? t("decisions.decided")
            : status(latest) === "sent"
              ? t("decisions.waitingFeedback")
              : t("decisions.pending")}
        </span>
      </header>
      {chain.length > 1 && (
        <div className="rounds" role="tablist">
          {chain.map((d) => (
            <button
              key={d.id}
              role="tab"
              aria-selected={d.id === shown.id}
              className={`pill ${d.id === shown.id ? "on" : ""}`}
              onClick={() => setShownId(d.id)}
            >
              {fmt("decisions.round", { n: d.round })}
              {d.id === latest.id && ` · ${t("decisions.current")}`}
            </button>
          ))}
        </div>
      )}
      {!current && <p className="hint">{t("decisions.past")}</p>}
      {shown.context && <p className="pre context">{shown.context}</p>}
      {editable && <p className="hint">{t("decisions.hint")}</p>}
      <div className="option-grid">
        {options.map((o) => (
          <OptionCard
            key={o.id}
            project={project}
            o={o}
            chosen={shown.chosen === o.id}
            editable={editable}
            onChoose={() => choose.mutate(o.id)}
            busy={choose.isPending}
          />
        ))}
      </div>
      {current && !decided ? (
        <section className="card feedback">
          <label htmlFor={`comment-${latest.id}`}>{t("decisions.comment")}</label>
          <textarea
            id={`comment-${latest.id}`}
            value={commentBox.value}
            onChange={(e) => commentBox.change(e.target.value)}
            onBlur={commentBox.flush}
            placeholder={t("decisions.commentPlaceholder")}
            rows={3}
          />
          <div className="actions">
            {latest.feedback_sent_at && <span className="hint">{t("decisions.sent")}</span>}
            <button
              className="primary"
              disabled={!anything || feedback.isPending}
              onClick={() => {
                commentBox.flush();
                feedback.mutate();
              }}
            >
              {t("decisions.again")}
            </button>
          </div>
        </section>
      ) : (
        shown.comment && (
          <section className="card feedback">
            <strong>{t("decisions.comment")}</strong>
            <p className="pre">{shown.comment}</p>
          </section>
        )
      )}
    </article>
  );
}

function OptionCard(props: {
  project: number;
  o: Decision["options"][number];
  chosen: boolean;
  editable: boolean;
  busy: boolean;
  onChoose: () => void;
}) {
  const { project, o, chosen, editable } = props;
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
  return (
    <div className={`card option-card ${chosen ? "chosen" : ""} ${o.starred ? "starred" : ""}`}>
      {o.media && <img src={api.mediaUrl(project, o.media)} alt={o.label} loading="lazy" />}
      <div className="option-head">
        <strong>{o.label}</strong>
        {chosen && <span className="chip ok">{t("decisions.chosen")}</span>}
        {editable ? (
          <button
            className={`star ${o.starred ? "on" : ""}`}
            aria-pressed={o.starred}
            aria-label={t("decisions.star")}
            title={t("decisions.star")}
            onClick={() => patch.mutate({ starred: !o.starred })}
          >
            {o.starred ? "★" : "☆"}
          </button>
        ) : (
          o.starred && <span className="star on" aria-label={t("decisions.star")}>★</span>
        )}
      </div>
      {o.body && <p className="pre">{o.body}</p>}
      {o.pros && (
        <p className="pro">
          <span>{t("decisions.pros")}:</span> {o.pros}
        </p>
      )}
      {o.cons && (
        <p className="con">
          <span>{t("decisions.cons")}:</span> {o.cons}
        </p>
      )}
      {editable && (writing || note.value) ? (
        <textarea
          className="note"
          value={note.value}
          onChange={(e) => note.change(e.target.value)}
          onBlur={() => {
            note.flush();
            if (!note.value) setWriting(false);
          }}
          placeholder={t("decisions.notePlaceholder")}
          rows={2}
          autoFocus={writing && !o.note}
        />
      ) : (
        !editable && o.note && <p className="note-read">✎ {o.note}</p>
      )}
      {editable && (
        <div className="actions">
          {!writing && !note.value && (
            <button className="small" onClick={() => setWriting(true)}>
              ✎ {t("decisions.note")}
            </button>
          )}
          <button className="small primary" disabled={props.busy} onClick={props.onChoose}>
            {t("decisions.choose")}
          </button>
        </div>
      )}
    </div>
  );
}

// ---- Backlog ------------------------------------------------------------------------------------------------------

const KINDS: BacklogKind[] = ["idea", "improvement", "bug", "feature"];
const KIND_ICON: Record<BacklogKind, string> = { idea: "💡", improvement: "↗", bug: "🐞", feature: "✦" };

function Backlog({ id }: { id: number }) {
  const q = useQuery({ queryKey: ["backlog", id], queryFn: () => api.backlog(id) });
  const [kind, setKind] = useState<BacklogKind | "all">("all");
  const [showClosed, setShowClosed] = useState(false);
  const all = q.data ?? [];
  const closed = (e: BacklogEntry) => e.state === "done" || e.state === "dropped";
  const list = all.filter((e) => (kind === "all" || e.kind === kind) && closed(e) === showClosed);
  const proposed = list.filter((e) => e.state === "proposed");
  const rest = list.filter((e) => e.state !== "proposed");
  return (
    <div className="backlog">
      <NewEntry id={id} />
      <div className="filters" role="group">
        {(["all", ...KINDS] as const).map((k) => (
          <button key={k} className={`pill ${kind === k ? "on" : ""}`} onClick={() => setKind(k)}>
            {k === "all" ? t("backlog.all") : `${KIND_ICON[k]} ${t(`backlog.kind.${k}`)}`}
          </button>
        ))}
        <span className="grow" />
        <label className="toggle">
          <input type="checkbox" checked={showClosed} onChange={(e) => setShowClosed(e.target.checked)} />
          {t("backlog.closed")} ({all.filter(closed).length})
        </label>
      </div>
      {q.isSuccess && list.length === 0 && <p className="empty-line">{t("backlog.empty")}</p>}
      {proposed.map((e) => (
        <Entry key={e.id} e={e} />
      ))}
      {rest.map((e) => (
        <Entry key={e.id} e={e} />
      ))}
    </div>
  );
}

function NewEntry({ id }: { id: number }) {
  const client = useQueryClient();
  const [kind, setKind] = useState<BacklogKind>("idea");
  const [title, setTitle] = useState("");
  const [details, setDetails] = useState("");
  const [trigger, setTrigger] = useState("");
  const [open, setOpen] = useState(false);
  const add = useMutation({
    mutationFn: () => api.addBacklog(id, { kind, title, details, trigger_note: trigger }),
    onSuccess: () => {
      setTitle("");
      setDetails("");
      setTrigger("");
      setOpen(false);
      client.invalidateQueries({ queryKey: ["backlog", id] });
      client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  return (
    <form
      className="card new-entry"
      onSubmit={(e) => {
        e.preventDefault();
        if (title.trim()) add.mutate();
      }}
    >
      <div className="segmented" role="radiogroup">
        {KINDS.map((k) => (
          <button
            type="button"
            key={k}
            role="radio"
            aria-checked={kind === k}
            className={kind === k ? "on" : ""}
            onClick={() => setKind(k)}
          >
            {KIND_ICON[k]} {t(`backlog.kind.${k}`)}
          </button>
        ))}
      </div>
      <div className="row">
        <input
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          onFocus={() => setOpen(true)}
          placeholder={t("backlog.title")}
          aria-label={t("backlog.title")}
        />
        <button className="primary" disabled={!title.trim() || add.isPending}>
          {t("backlog.add")}
        </button>
      </div>
      {open && (
        <>
          <textarea
            value={details}
            onChange={(e) => setDetails(e.target.value)}
            placeholder={t("backlog.details")}
            rows={2}
          />
          <input
            value={trigger}
            onChange={(e) => setTrigger(e.target.value)}
            placeholder={`${t("backlog.trigger")} — ${t("backlog.triggerHint")}`}
          />
        </>
      )}
    </form>
  );
}

function Entry({ e }: { e: BacklogEntry }) {
  const client = useQueryClient();
  const set = useMutation({
    mutationFn: (state: BacklogState) => api.updateBacklog(e.id, { state }),
    onSettled: () => {
      client.invalidateQueries({ queryKey: ["backlog", e.project_id] });
      client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  const actions: [BacklogState, string][] =
    e.state === "proposed"
      ? [
          ["open", t("backlog.accept")],
          ["dropped", t("backlog.drop")],
        ]
      : e.state === "done" || e.state === "dropped"
        ? [["open", t("backlog.reopen")]]
        : [
            ...(e.state === "open" ? ([["planned", t("backlog.plan")]] as [BacklogState, string][]) : []),
            ["done", t("backlog.markDone")],
            ["dropped", t("backlog.drop")],
          ];
  const author = e.author === "user" || e.author === "lead" ? tx(`author.${e.author}`) : e.author;
  return (
    <article className={`card entry ${e.state}`}>
      <div className="entry-head">
        <span className="kind" title={t(`backlog.kind.${e.kind}`)}>
          {KIND_ICON[e.kind]}
        </span>
        <h4>{e.title}</h4>
        <span className={`chip ${e.state}`}>{t(`backlog.state.${e.state}`)}</span>
      </div>
      {e.details && <p className="pre">{e.details}</p>}
      {e.trigger_note && <p className="trigger">⏱ {e.trigger_note}</p>}
      <div className="entry-foot">
        <span className="muted small">
          {t("backlog.by")} {author} · {ago(e.updated_at)}
        </span>
        <span className="actions">
          {actions.map(([s, label]) => (
            <button key={s} className="small" disabled={set.isPending} onClick={() => set.mutate(s)}>
              {label}
            </button>
          ))}
        </span>
      </div>
    </article>
  );
}
