import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type Decision, type Message, type RequestSummary } from "./api";
import { Avatar } from "./Avatar";
import { count, fmt, stamp, t } from "./i18n";
import { Icon, type IconName } from "./icons";
import { type NoticeTarget, noticeHint, noticeTarget, noticeTechnical, noticeText } from "./notices";
import { ROLES, type Role } from "./people";
import { planLine, stateTone } from "./Plan";
import { Prose } from "./prose";
import { ReplyReceipt } from "./Receipt";
import { Side, type TabLink } from "./Side";

/** What a message of Trina's is, by its look: talk, a finished job, a question, a problem or a notice. */
export type Tone = "talk" | "done" | "ask" | "problem" | "info";
const TONE_ICON: Record<Tone, IconName> = { talk: "chat", done: "check", ask: "question", problem: "alert", info: "info" };

export function tone(m: Pick<Message, "author" | "kind" | "body">): Tone {
  if (m.author === "user" || m.kind === "text") return "talk";
  const code = m.body.split("|")[0];
  if (code === "told" || code === "task_done" || code === "task_integrated" || code === "answered") return "done";
  if (["task_waiting", "decision", "question", "kickoff", "budget_warn", "extra_ask"].includes(code)) return "ask";
  if (m.kind === "error" || ["task_blocked", "integration_failed", "lead_failed", "lead_not_installed", "direction_failed", "vetoed", "replan_vetoed", "budget_over"].includes(code))
    return "problem";
  return "info";
}

/** The unsent text of a project's chat, kept on this computer: switching tabs, projects or windows never loses it. */
function useDraft(project: number) {
  const key = `murmuria.draft.${project}`;
  const [text, setText] = useState(() => localStorage.getItem(key) ?? "");
  useEffect(() => {
    setText(localStorage.getItem(key) ?? "");
  }, [key]);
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
  const top = useRef(0);
  const seen = useRef(0);
  const [unseen, setUnseen] = useState(0);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const onScroll = () => {
      // Only going up leaves the end: what grows below it moves the end away without the reader doing anything.
      const near = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
      atEnd.current = near || (atEnd.current && el.scrollTop >= top.current);
      top.current = el.scrollTop;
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
  // What is read above may grow after it is painted (a portrait, a font): the end stays the end.
  useEffect(() => {
    const el = box.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const grown = new ResizeObserver(() => {
      if (atEnd.current) el.scrollTop = el.scrollHeight;
    });
    grown.observe(el);
    for (const row of el.children) grown.observe(row);
    return () => grown.disconnect();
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

/** Trina's page: the conversation, and each request with its plan, one press away. */
export function Trina({ id, request, children }: { id: number; request?: number; children?: ReactNode }) {
  const q = useQuery({ queryKey: ["requests", id], queryFn: () => api.requests(id) });
  const all = [...(q.data ?? [])].sort((x, y) => y.number - x.number);
  const over = (r: RequestSummary) => r.state === "done" || r.state === "dropped" || r.state === "superseded";
  const params = { projectId: String(id) };
  const part = (r: RequestSummary) => ({
    key: `r${r.number}`,
    title: r.owner_title || r.title,
    note: planLine(r.state, r.direction),
    icon: <span className={`request-mark ${stateTone(r.state)}`}>{r.number}</span>,
    link: (tab: TabLink) => <Link to="/p/$projectId/requests/$number" params={{ ...params, number: String(r.number) }} {...tab} />,
  });
  return (
    <Side
      label={t("tab.chat")}
      open={request ? `r${request}` : "chat"}
      wide={all.length === 0 && !request}
      className={request ? "" : "talk"}
      groups={[
        {
          key: "talk",
          title: t("chat.talk"),
          parts: [
            {
              key: "chat",
              title: "Trina",
              note: t("chat.withYou"),
              icon: <Avatar role="lead" size={32} />,
              link: (tab) => <Link to="/p/$projectId/$tab" params={{ ...params, tab: "chat" }} {...tab} />,
            },
          ],
        },
        { key: "open", title: t("chat.asked"), parts: all.filter((r) => !over(r)).map(part) },
        { key: "over", title: t("chat.askedDone"), folded: true, parts: all.filter(over).map(part) },
      ]}
    >
      {children ?? <Chat id={id} />}
    </Side>
  );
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
        {items.map(({ m, times, before }, i) => {
          const prev = items[i - 1]?.m;
          const gap = !prev || m.created_at - prev.created_at > 30 * 60_000;
          const first = gap || prev.author !== m.author || prev.kind !== "text" || m.kind !== "text";
          return (
            <div key={m.id} className="msg-row">
              {gap && <div className="time-divider">{stamp(m.created_at)}</div>}
              <ChatMessage m={m} project={id} times={times} before={before} first={first} />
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

const kindOf = (m: Message) => m.body.split("|")[0];
const quiet = (m: Message) => ["info", "problem"].includes(tone(m));

/** What a line of the chat holds: a message, how many times it was said and, for a notice, the earlier ones of its kind. */
export type ChatItem = { m: Message; times: number; before: Message[] };

/**
 * Notices in a row do not fill the chat. The same one many times (a retry loop, say) shows once, with how many times;
 * several of one kind show the latest, with the earlier ones behind it. A question or a finished feature never hides behind another.
 */
export function collapse(messages: Message[]): ChatItem[] {
  const out: ChatItem[] = [];
  let run = 0;
  for (const m of messages) {
    if (m.author !== "lead" || m.kind === "text") {
      out.push({ m, times: 1, before: [] });
      run = out.length;
      continue;
    }
    const i = out.findIndex((x, n) => n >= run && x.m.kind === m.kind && (same(x.m.body, m.body) || (quiet(m) && kindOf(x.m) === kindOf(m))));
    const old = out[i];
    if (!old) {
      out.push({ m, times: 1, before: [] });
      continue;
    }
    out.splice(i, 1);
    out.push(same(old.m.body, m.body) ? { m, times: old.times + 1, before: old.before } : { m, times: 1, before: [...old.before, old.m] });
  }
  return out;
}

function ChatMessage({ m, project, times = 1, before, first }: ChatItem & { project: number; first: boolean }) {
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
  return <Notice m={m} project={project} times={times} before={before} when={when} />;
}

/** A notice is one quiet line with its mark and, when there is something to do, the button that does it. */
export function Notice({ m, project, times, before = [], when }: { m: Message; project: number; times: number; before?: Message[]; when: string }) {
  const k = tone(m);
  const [code, ...rest] = m.body.split("|");
  const who = code === "question" ? rest[2] : code === "report" ? rest[1] : "";
  const asker = who in ROLES ? (who as Role) : null;
  const target = noticeTarget(m);
  const hint = noticeHint(m);
  const technical = noticeTechnical(m);
  return (
    <div className={`event tone-${k}`} title={hint ? `${when}\n${hint}` : when}>
      {asker ? (
        <Avatar role={asker} size={26} />
      ) : (
        <span className="event-mark">
          <Icon name={TONE_ICON[k]} />
        </span>
      )}
      <div className="event-body">
        {code === "decision" && target?.to === "decision" ? (
          <DecisionLine project={project} id={target.id} />
        ) : (
          <p>{noticeText(m)}</p>
        )}
        {technical && (
          <details className="more technical">
            <summary>{t("msg.technical")}</summary>
            <pre>{technical}</pre>
          </details>
        )}
        {times > 1 && <span className="chip times">{fmt("msg.times", { n: times })}</span>}
        {target && <NoticeLink project={project} target={target} />}
        {before.length > 0 && (
          <details className="more earlier">
            <summary>{count("msg.earlier", before.length)}</summary>
            <ul>
              {[...before].reverse().map((b) => (
                <li key={b.id}>
                  <time>{stamp(b.created_at)}</time>
                  <span>{noticeText(b) || noticeHint(b)}</span>
                </li>
              ))}
            </ul>
          </details>
        )}
      </div>
    </div>
  );
}

/** The one button of a notice: to the task card, the decision, the doc or the tab it is about. */
function NoticeLink({ project, target }: { project: number; target: NonNullable<NoticeTarget> }) {
  const projectId = String(project);
  if (target.to === "decision") return <OpenDecision project={project} id={target.id} />;
  if (target.to === "task") {
    return (
      <Link className="link-btn" to="/p/$projectId/$tab" params={{ projectId, tab: "board" }} search={{ task: target.id }}>
        {t("notice.toTask")} <Icon name="arrow" size={15} />
      </Link>
    );
  }
  if (target.to === "plan") {
    return (
      <Link
        className={target.primary ? "button small" : "link-btn"}
        to="/p/$projectId/requests/$number"
        params={{ projectId, number: String(target.number) }}
      >
        {target.label} <Icon name="arrow" size={15} />
      </Link>
    );
  }
  if (target.to === "doc") {
    return (
      <Link className="link-btn" to="/p/$projectId/docs/$docId" params={{ projectId, docId: String(target.id) }}>
        {target.label} <Icon name="arrow" size={15} />
      </Link>
    );
  }
  return (
    <Link className="link-btn" to="/p/$projectId/$tab" params={{ projectId, tab: target.tab }}>
      {target.label} <Icon name="arrow" size={15} />
    </Link>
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
  if (!d) {
    if (!q.isSuccess) return null;
    return (
      <Link className="link-btn" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "decisions" }}>
        {t("msg.toDecisions")} <Icon name="arrow" size={15} />
      </Link>
    );
  }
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
