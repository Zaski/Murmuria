import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type Decision, type Message } from "./api";
import { Avatar } from "./Avatar";
import { capText, parseCap } from "./caps";
import { at, fmt, stamp, t, tx } from "./i18n";
import { Icon, type IconName } from "./icons";
import { ROLES, type Role, roleName } from "./people";
import { Prose } from "./prose";
import { ReplyReceipt } from "./Receipt";

/** What a message of Trina's is, by its look: talk, a finished job, a question, a problem or a notice. */
export type Tone = "talk" | "done" | "ask" | "problem" | "info";
const TONE_ICON: Record<Tone, IconName> = { talk: "chat", done: "check", ask: "question", problem: "alert", info: "info" };

export function tone(m: Pick<Message, "author" | "kind" | "body">): Tone {
  if (m.author === "user" || m.kind === "text") return "talk";
  const code = m.body.split("|")[0];
  if (code === "task_done" || code === "answered") return "done";
  if (["task_waiting", "decision", "question", "shared_left", "kickoff", "budget_warn"].includes(code)) return "ask";
  if (m.kind === "error" || ["task_blocked", "lead_failed", "lead_not_installed", "direction_failed", "budget_over"].includes(code))
    return "problem";
  return "info";
}

const provider = "Claude";

/** A notice as words. Limits carry when they lift: `limit|<ms>|<what the provider said>`. */
export function noticeText(m: Pick<Message, "body">): string {
  const [code, ...rest] = m.body.split("|");
  // Project direction's: `kickoff|n|decision|title`, `budget_warn|n|decision|pct|title`, `replanned|n|version|title`,
  // `direction_failed|n|title` and `budget_over|n|title`.
  if (code === "kickoff" || code === "replanned") return fmt(`notice.${code}`, { title: rest.slice(2).join("|") });
  if (code === "budget_warn") return fmt("notice.budget_warn", { pct: rest[2] ?? "", title: rest.slice(3).join("|") });
  if (code === "direction_failed" || code === "budget_over") return fmt(`notice.${code}`, { title: rest.slice(1).join("|") });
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
  if (code === "question") {
    const [, , role, ...title] = rest;
    return fmt("notice.question", { who: roleName(role), title: title.join("|") });
  }
  if (code === "shared_left") {
    const [id, , folder] = rest;
    return fmt("notice.shared_left", { id, folder });
  }
  if (code === "report") {
    const [, author, ...title] = rest;
    return fmt("notice.report", { who: roleName(author), title: title.join("|") });
  }
  if (code === "answered") {
    const [id, , ...label] = rest;
    return label.join("|") ? fmt("notice.answered", { id, label: label.join("|") }) : fmt("notice.answeredNotes", { id });
  }
  if ((code === "limit" || code === "lead_limit") && /^\d+$/.test(rest[0] ?? "")) {
    const [until, ...said] = rest;
    const key = code === "limit" ? "notice.limit" : "notice.lead_limit_at";
    return fmt(key, { provider, text: said.join("|"), when: at(Number(until)) });
  }
  return tx(`notice.${code}`);
}

/** The decision a task's question became: `task_waiting|<task>|<title>|<decision>`; null in older notices. */
export function waitingDecision(body: string): number | null {
  const id = Number(body.split("|")[3]);
  return Number.isInteger(id) && id > 0 ? id : null;
}

/** The request whose plan a notice of Project direction's points at, if any. */
export function noticePlan(body: string): number | null {
  const [code, n] = body.split("|");
  if (!["kickoff", "budget_warn", "replanned", "direction_failed", "budget_over"].includes(code)) return null;
  const number = Number(n);
  return Number.isInteger(number) && number > 0 ? number : null;
}

/** The decision a notice points at, if any. */
function noticeDecision(code: string, rest: string[], body: string): number | null {
  if (code === "question" || code === "answered") return Number(rest[1]) || null;
  if (code === "decision") return Number(rest[0]) || null;
  if (code === "task_waiting") return waitingDecision(body);
  return null;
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

/**
 * A feed that follows new messages only while the reader is at its bottom. Scrolled up to read or copy, it stays
 * put and counts what arrived, with a way back down.
 */
export function useFollow(box: RefObject<HTMLElement | null>, count: number, busy: boolean) {
  const atEnd = useRef(true);
  const seen = useRef(0);
  const [unseen, setUnseen] = useState(0);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const onScroll = () => {
      atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
      if (atEnd.current) setUnseen(0);
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, [box]);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const added = count - seen.current;
    seen.current = count;
    if (atEnd.current) el.scrollTop = el.scrollHeight;
    else if (added > 0) setUnseen((u) => u + added);
  }, [box, count, busy]);
  return {
    unseen,
    /** The reader's own message: always go down to it. */
    stick: () => {
      atEnd.current = true;
    },
    toEnd: () => {
      const el = box.current;
      if (!el) return;
      atEnd.current = true;
      setUnseen(0);
      el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
    },
  };
}

export function Chat({ id }: { id: number }) {
  const client = useQueryClient();
  const q = useQuery({ queryKey: ["messages", id], queryFn: () => api.messages(id) });
  const [text, setText] = useDraft(id);
  const box = useRef<HTMLDivElement>(null);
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
  const items = collapse(messages);
  const follow = useFollow(box, messages.length, !!q.data?.lead_busy);
  const submit = () => {
    const body = text.trim();
    if (!body) return;
    setText("");
    follow.stick();
    send.mutate(body);
  };
  return (
    <div className="chat">
      <div className="messages" ref={box} aria-live="polite">
        {q.isSuccess && messages.length === 0 && (
          <div className="chat-empty">
            <Avatar role="lead" size={56} />
            <p>{t("chat.empty")}</p>
          </div>
        )}
        {items.map(({ m, times }, i) => {
          const prev = items[i - 1]?.m;
          const gap = !prev || m.created_at - prev.created_at > 30 * 60_000;
          const first = gap || prev.author !== m.author || prev.kind !== "text" || m.kind !== "text";
          return (
            <div key={m.id} className="msg-row">
              {gap && <div className="time-divider">{stamp(m.created_at)}</div>}
              <ChatMessage m={m} project={id} times={times} first={first} />
            </div>
          );
        })}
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
      </div>
      {follow.unseen > 0 && (
        <button className="new-below" onClick={follow.toEnd}>
          <Icon name="down" size={16} /> {fmt("chat.newBelow", { n: follow.unseen })}
        </button>
      )}
      <div className="composer-wrap">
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
            aria-label={t("chat.placeholder")}
            rows={1}
            autoFocus
          />
          <button className="primary" disabled={!text.trim()} aria-label={t("chat.send")} title={t("chat.send")}>
            <Icon name="send" size={18} />
          </button>
        </form>
      </div>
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

function ChatMessage({ m, project, times = 1, first }: { m: Message; project: number; times?: number; first: boolean }) {
  const when = new Date(m.created_at).toLocaleString();
  if (m.author === "user") {
    return (
      <div className="msg user" title={when}>
        <div className="bubble">
          <p className="pre">{m.body}</p>
        </div>
      </div>
    );
  }
  if (m.kind === "text") {
    return (
      <div className={`msg lead ${first ? "" : "cont"}`} title={when}>
        {first ? <Avatar role="lead" /> : <span className="avatar-space" />}
        <div className="bubble">
          {first && <span className="who">Trina</span>}
          <Prose text={m.body} />
          <ReplyReceipt project={project} message={m.id} />
        </div>
      </div>
    );
  }
  return <Notice m={m} project={project} times={times} when={when} />;
}

/** A notice is one quiet line with its mark and, when there is something to do, the button that does it. */
function Notice({ m, project, times, when }: { m: Message; project: number; times: number; when: string }) {
  const k = tone(m);
  const [code, ...rest] = m.body.split("|");
  const who = code === "question" ? rest[2] : code === "report" ? rest[1] : "";
  const asker = who in ROLES ? (who as Role) : null;
  const decision = noticeDecision(code, rest, m.body);
  const plan = noticePlan(m.body);
  return (
    <div className={`event tone-${k}`} title={code === "task_done" && rest[2] ? `${when}\n${rest[2]}` : when}>
      {asker ? (
        <Avatar role={asker} size={26} />
      ) : (
        <span className="event-mark">
          <Icon name={TONE_ICON[k]} />
        </span>
      )}
      <div className="event-body">
        {code === "decision" && decision ? (
          <DecisionLine project={project} id={decision} />
        ) : (
          <p>{noticeText(m)}</p>
        )}
        {code === "lead_failed" && rest.join("|").trim() && (
          <details className="more technical">
            <summary>{t("msg.technical")}</summary>
            <pre>{rest.join("|").trim()}</pre>
          </details>
        )}
        {times > 1 && <span className="chip times">{fmt("msg.times", { n: times })}</span>}
        {decision !== null && code !== "answered" && <OpenDecision project={project} id={decision} />}
        {(code === "report" || code === "shared_left") && Number(code === "report" ? rest[0] : rest[1]) > 0 && (
          <Link
            className="link-btn"
            to="/p/$projectId/docs/$docId"
            params={{ projectId: String(project), docId: code === "report" ? rest[0] : rest[1] }}
          >
            {code === "report" ? t("notice.readReport") : t("notice.seeChanges")} <Icon name="arrow" size={15} />
          </Link>
        )}
        {plan !== null && (
          <Link
            className={code === "kickoff" || code === "budget_warn" ? "button small" : "link-btn"}
            to="/p/$projectId/requests/$number"
            params={{ projectId: String(project), number: String(plan) }}
          >
            {code === "kickoff" || code === "budget_warn" ? t("notice.decideKickoff") : t("notice.seePlan")} <Icon name="arrow" size={15} />
          </Link>
        )}
        {code === "task_waiting" && decision === null && (
          <Link className="link-btn" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "decisions" }}>
            {t("msg.toDecisions")} <Icon name="arrow" size={15} />
          </Link>
        )}
      </div>
    </div>
  );
}

/** The latest round of a decision, since a later round replaces the one a notice named. */
function latest(all: Decision[], id: number): Decision | undefined {
  let d = all.find((x) => x.id === id);
  while (d?.superseded) d = all.find((x) => x.previous_id === d!.id);
  return d;
}

function DecisionLine({ project, id }: { project: number; id: number }) {
  const q = useQuery({ queryKey: ["decisions", project], queryFn: () => api.decisions(project) });
  const d = latest(q.data ?? [], id);
  return <p>{d ? fmt("notice.decisionWaiting", { title: d.title }) : t("notice.decision")}</p>;
}

/** The button to a decision, or what was chosen once it is settled. */
function OpenDecision({ project, id }: { project: number; id: number }) {
  const q = useQuery({ queryKey: ["decisions", project], queryFn: () => api.decisions(project) });
  const d = latest(q.data ?? [], id);
  if (!d) return null;
  if (d.state === "decided") {
    const chosen = d.options.find((o) => o.id === d.chosen);
    return (
      <span className="chip ok">
        <Icon name="check" /> {chosen ? fmt("msg.decided", { label: chosen.label }) : t("decisions.answeredFree")}
      </span>
    );
  }
  return (
    <Link
      to="/p/$projectId/decisions/$decisionId"
      params={{ projectId: String(project), decisionId: String(d.id) }}
      className="button small"
    >
      {t("msg.open")} <Icon name="arrow" size={15} />
    </Link>
  );
}
