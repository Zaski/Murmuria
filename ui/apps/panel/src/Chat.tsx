import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";
import { api, type Decision, type Message } from "./api";
import { Avatar } from "./Avatar";
import { capText, parseCap } from "./caps";
import { ago, at, fmt, t, tx } from "./i18n";

/** What a message of Trina's is, by its look: talk, a finished job, a question, a problem or a notice. */
export type Tone = "talk" | "done" | "ask" | "problem" | "info";
const TONES: Tone[] = ["talk", "done", "ask", "problem", "info"];
const TONE_MARK: Record<Tone, string> = { talk: "", done: "✓", ask: "?", problem: "!", info: "⏸" };

export function tone(m: Pick<Message, "author" | "kind" | "body">): Tone {
  if (m.author === "user" || m.kind === "text") return "talk";
  const code = m.body.split("|")[0];
  if (code === "task_done") return "done";
  if (code === "task_waiting" || code === "decision") return "ask";
  if (m.kind === "error" || ["task_blocked", "lead_failed", "lead_not_installed"].includes(code)) return "problem";
  return "info";
}

const provider = "Claude";

/** A notice as words. Limits carry when they lift: `limit|<ms>|<what the provider said>`. */
function noticeText(m: Message): string {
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
  if ((code === "limit" || code === "lead_limit") && /^\d+$/.test(rest[0] ?? "")) {
    const [until, ...said] = rest;
    const key = code === "limit" ? "notice.limit" : "notice.lead_limit_at";
    return fmt(key, { provider, text: said.join("|"), when: at(Number(until)) });
  }
  if (code === "lead_failed" && rest.join("|").trim()) {
    return `${tx("notice.lead_failed")} (${rest.join("|").trim()})`;
  }
  return tx(`notice.${code}`);
}

/** The unsent text of a project's chat, kept on this computer: switching tabs, projects or windows never loses it. */
function useDraft(project: number) {
  const key = `murmuria.draft.${project}`;
  const [text, setText] = useState(() => localStorage.getItem(key) ?? "");
  useEffect(() => setText(localStorage.getItem(key) ?? ""), [key]);
  const change = (v: string) => {
    setText(v);
    if (v) localStorage.setItem(key, v);
    else localStorage.removeItem(key);
  };
  return [text, change] as const;
}

export function Chat({ id }: { id: number }) {
  const client = useQueryClient();
  const q = useQuery({ queryKey: ["messages", id], queryFn: () => api.messages(id) });
  const [text, setText] = useDraft(id);
  const [legend, setLegend] = useState(false);
  const end = useRef<HTMLDivElement>(null);
  const send = useMutation({
    mutationFn: (body: string) => api.send(id, body),
    onMutate: async (body) => {
      // Optimistic: the message shows at once.
      await client.cancelQueries({ queryKey: ["messages", id] });
      const before = client.getQueryData<{ messages: Message[]; lead_busy: boolean }>(["messages", id]);
      if (before) {
        const draft: Message = { id: -Date.now(), project_id: id, author: "user", kind: "text", body, created_at: Date.now() };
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
      <div className="chat-bar">
        <span className="who-head">
          <Avatar role="lead" size={30} busy={q.data?.lead_busy} />
          <strong>Trina</strong>
        </span>
        <button className="link small" aria-expanded={legend} onClick={() => setLegend(!legend)}>
          {t("msg.legend")}
        </button>
      </div>
      {legend && (
        <ul className="tone-legend">
          {TONES.map((k) => (
            <li key={k} className={`tone-${k}`}>
              <span className="tone-swatch">{TONE_MARK[k]}</span>
              {tx(`msg.${k}`)}
            </li>
          ))}
        </ul>
      )}
      <div className="messages" aria-live="polite">
        {q.isSuccess && messages.length === 0 && <p className="empty-line">{t("chat.empty")}</p>}
        {collapse(messages).map(({ m, times }) => (
          <ChatMessage key={m.id} m={m} project={id} times={times} />
        ))}
        {q.data?.lead_busy && (
          <div className="msg lead typing" role="status">
            <Avatar role="lead" busy />
            <div className="bubble">
              <span className="murmur" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              <span className="muted small">{t("chat.thinking")}</span>
            </div>
          </div>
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
          rows={text.split("\n").length > 1 ? Math.min(8, text.split("\n").length) : 1}
          autoFocus
        />
        <button className="primary" disabled={!text.trim()}>
          {t("chat.send")}
        </button>
      </form>
    </div>
  );
}

/** Two notices that say the same: equal, or both "could not answer" whatever the reason. */
const same = (a: string, b: string) => a === b || (a.startsWith("lead_failed|") && b.startsWith("lead_failed|"));

/** The same notice many times in a row (a retry loop, say) shows once, with how many times and the latest time. */
export function collapse(messages: Message[]): { m: Message; times: number }[] {
  const out: { m: Message; times: number }[] = [];
  for (const m of messages) {
    const last = out.at(-1);
    if (last && m.author === "lead" && m.kind !== "text" && last.m.author === "lead" && last.m.kind === m.kind && same(last.m.body, m.body)) {
      out[out.length - 1] = { m, times: last.times + 1 };
    } else out.push({ m, times: 1 });
  }
  return out;
}

function ChatMessage({ m, project, times = 1 }: { m: Message; project: number; times?: number }) {
  if (m.author === "user") {
    return (
      <div className="msg user">
        <div className="bubble">
          <p className="pre">{m.body}</p>
          <time>{ago(m.created_at)}</time>
        </div>
      </div>
    );
  }
  const k = tone(m);
  const code = m.body.split("|")[0];
  return (
    <div className={`msg lead tone-${k}`}>
      <Avatar role="lead" />
      <div className="bubble">
        <header>
          <span className="who">Trina</span>
          {k !== "talk" && (
            <span className="tone-tag">
              {TONE_MARK[k]} {tx(`msg.${k}`)}
            </span>
          )}
          {times > 1 && <span className="chip times">{fmt("msg.times", { n: times })}</span>}
          <time>{ago(m.created_at)}</time>
        </header>
        {code === "decision" && m.kind === "notice" ? (
          <DecisionInChat project={project} id={Number(m.body.split("|")[1])} />
        ) : code === "task_waiting" && m.kind === "notice" ? (
          <TaskQuestion project={project} id={Number(m.body.split("|")[1])} fallback={noticeText(m)} />
        ) : (
          <p className="pre">{m.kind === "text" ? m.body : noticeText(m)}</p>
        )}
      </div>
    </div>
  );
}

/** A decision asked in the chat: choose right here, or open it in the Decisions tab. */
function DecisionInChat({ project, id }: { project: number; id: number }) {
  const client = useQueryClient();
  const q = useQuery({ queryKey: ["decisions", project], queryFn: () => api.decisions(project) });
  const choose = useMutation({
    mutationFn: ({ d, o }: { d: number; o: number }) => api.choose(d, o),
    onSettled: () => {
      client.invalidateQueries({ queryKey: ["decisions", project] });
      client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  const all = q.data ?? [];
  // A later round replaces this one: show the latest.
  let d: Decision | undefined = all.find((x) => x.id === id);
  while (d && d.superseded) d = all.find((x) => x.previous_id === d!.id) ?? undefined;
  if (!d) return q.isPending ? null : <p className="muted">{t("msg.decisionGone")}</p>;
  const decided = d.state === "decided";
  const chosen = d.options.find((o) => o.id === d!.chosen);
  return (
    <div className="ask-card">
      <p>{t("notice.decision")}</p>
      <strong className="ask-title">{d.title}</strong>
      {d.context && <p className="muted clamp">{d.context}</p>}
      {decided ? (
        <p className="chip ok">{fmt("msg.decided", { label: chosen?.label ?? "" })}</p>
      ) : (
        <div className="ask-options">
          {d.options.map((o) => (
            <button
              key={o.id}
              className="option-btn"
              title={[o.pros && `+ ${o.pros}`, o.cons && `− ${o.cons}`].filter(Boolean).join("\n")}
              disabled={choose.isPending}
              onClick={() => choose.mutate({ d: d!.id, o: o.id })}
            >
              {o.label}
            </button>
          ))}
        </div>
      )}
      <div className="ask-foot">
        <Link
          to="/p/$projectId/decisions/$decisionId"
          params={{ projectId: String(project), decisionId: String(d.id) }}
          className="link-btn"
        >
          {t("msg.toDecisions")} →
        </Link>
        {!decided && <span className="muted small">{t("msg.orChat")}</span>}
      </div>
    </div>
  );
}

/** A task that needs something from the owner: its question, answered right here. */
function TaskQuestion({ project, id, fallback }: { project: number; id: number; fallback: string }) {
  const client = useQueryClient();
  const q = useQuery({ queryKey: ["tasks", project], queryFn: () => api.tasks(project) });
  const [answer, setAnswer] = useState("");
  const reply = useMutation({
    mutationFn: () => api.answerTask(id, answer.trim()),
    onSuccess: () => setAnswer(""),
    onSettled: () => {
      client.invalidateQueries({ queryKey: ["tasks", project] });
      client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  const task = q.data?.find((x) => x.id === id);
  if (!task) return <p className="pre">{fallback}</p>;
  const open = task.state === "waiting_user";
  return (
    <div className="ask-card">
      <p>{fmt("msg.taskAsks", { id: task.id, title: task.title })}</p>
      {task.waiting_for && <p className="pre question">{task.waiting_for}</p>}
      {open ? (
        <form
          className="answer"
          onSubmit={(e) => {
            e.preventDefault();
            if (answer.trim()) reply.mutate();
          }}
        >
          <textarea value={answer} onChange={(e) => setAnswer(e.target.value)} placeholder={t("task.answer")} rows={2} />
          <button className="small primary" disabled={!answer.trim() || reply.isPending}>
            {t("msg.answer")}
          </button>
        </form>
      ) : (
        <p className="chip ok">{t("msg.answered")}</p>
      )}
      <div className="ask-foot">
        <Link to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "board" }} className="link-btn">
          {t("msg.seeBoard")} →
        </Link>
      </div>
    </div>
  );
}
