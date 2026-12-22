import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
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
import { ago, t, tx } from "./i18n";
import { SettingsPanel } from "./Settings";

export type Tab = "chat" | "board" | "decisions" | "backlog" | "settings";
const TABS: Tab[] = ["chat", "board", "decisions", "backlog", "settings"];

export function ProjectView({ id, tab }: { id: number; tab: Tab }) {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const p = projects.data?.find((x) => x.id === id);
  const caps = useQuery({ queryKey: ["caps", id], queryFn: () => api.caps(id) });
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
        {caps.data && (
          <span className="chip" title={t("caps.weekly")}>
            {t("caps.weekly")} · {Math.round(caps.data.weekly.pct)} %
          </span>
        )}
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
        {tab === "decisions" && <Decisions id={id} />}
        {tab === "backlog" && <Backlog id={id} />}
        {tab === "settings" && <SettingsPanel project={id} />}
      </div>
    </section>
  );
}

// ---- Chat -------------------------------------------------------------------------------------------------------

function notice(m: Message): string {
  const [code] = m.body.split("|");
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
            <p key={m.id} className={`notice ${m.kind}`} role="status">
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
  const set = useMutation({
    mutationFn: (s: TaskState) => api.setTaskState(task.id, s),
    onSettled: () => {
      client.invalidateQueries({ queryKey: ["tasks", task.project_id] });
      client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  const actions: [TaskState, string][] =
    task.state === "done" || task.state === "cancelled"
      ? [["todo", t("task.reopen")]]
      : task.state === "paused"
        ? [
            ["todo", t("task.resume")],
            ["cancelled", t("task.cancel")],
          ]
        : [
            ["paused", t("task.pause")],
            ["done", t("task.done")],
            ["cancelled", t("task.cancel")],
          ];
  return (
    <details className="card task" name={`tasks-${task.project_id}`}>
      <summary>
        <span className="title">{task.title}</span>
        <span className="muted small">#{task.id} · {ago(task.updated_at)}</span>
      </summary>
      {task.objective && <p className="pre">{task.objective}</p>}
      {task.done_when && (
        <p>
          <strong>{t("task.doneWhen")}:</strong> {task.done_when}
        </p>
      )}
      {task.waiting_for && <p className="notice">{task.waiting_for}</p>}
      <div className="actions">
        {actions.map(([s, label]) => (
          <button key={s} className="small" disabled={set.isPending} onClick={() => set.mutate(s)}>
            {label}
          </button>
        ))}
      </div>
    </details>
  );
}

// ---- Decisions --------------------------------------------------------------------------------------------------

function Decisions({ id }: { id: number }) {
  const q = useQuery({ queryKey: ["decisions", id], queryFn: () => api.decisions(id) });
  const all = q.data ?? [];
  const pending = all.filter((d) => d.state !== "decided");
  const decided = all.filter((d) => d.state === "decided");
  if (q.isSuccess && all.length === 0) return <p className="empty-line">{t("decisions.empty")}</p>;
  return (
    <div className="stack">
      {pending.length > 0 && <h3>{t("decisions.pending")}</h3>}
      {pending.map((d) => (
        <DecisionCard key={d.id} d={d} />
      ))}
      {decided.length > 0 && <h3>{t("decisions.decided")}</h3>}
      {decided.map((d) => (
        <DecisionCard key={d.id} d={d} />
      ))}
    </div>
  );
}

function DecisionCard({ d }: { d: Decision }) {
  const client = useQueryClient();
  const choose = useMutation({
    mutationFn: (option: number) => api.choose(d.id, option),
    onSettled: () => {
      client.invalidateQueries({ queryKey: ["decisions", d.project_id] });
      client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  const decided = d.state === "decided";
  return (
    <article className={`card decision ${decided ? "decided" : ""}`}>
      <h4>{d.title}</h4>
      <div className="options">
        {d.options.map((o) => (
          <div key={o.id} className={`option ${d.chosen === o.id ? "chosen" : ""}`}>
            <strong>{o.label}</strong>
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
            {decided ? (
              d.chosen === o.id && <span className="chip ok">{t("decisions.chosen")}</span>
            ) : (
              <button className="small primary" disabled={choose.isPending} onClick={() => choose.mutate(o.id)}>
                {t("decisions.choose")}
              </button>
            )}
          </div>
        ))}
      </div>
    </article>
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
