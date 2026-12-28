// Today: the first page of a project. Four readings, the most important first: what is going on, whether you are
// needed, what you have already and what comes next. The landscape says it before a word is read, and the words are
// always there too.

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useMemo, useState } from "react";
import { api, type OwnerBoard, type OwnerCard } from "./api";
import { Avatar } from "./Avatar";
import { AwayDigest } from "./Away";
import { CardPanel, type PanelTab, SeeIt } from "./CardPanel";
import { inState, nowLine, useBoard } from "./cards";
import { Ring } from "./glyphs";
import { ago, at, count, fmt, t, tx, usd } from "./i18n";
import { offered } from "./backlogDecision";
import { isOver, noticeHint, noticeText } from "./notices";
import { Icon } from "./icons";
import { useSkin } from "./look";
import { useDepartments } from "./people";
import { Prose } from "./prose";
import { FLOCK, scene } from "./scene";

export function Today({ id }: { id: number }) {
  const board = useBoard(id).data;
  const departments = useDepartments(id).data?.departments;
  const [panel, setPanel] = useState<{ id: number; from: Element | null; tab: PanelTab } | null>(null);
  if (!board) return null;
  const open = (card: number, from: Element | null) => setPanel({ id: card, from, tab: "summary" });
  const chosen = panel && board.cards.find((c) => c.id === panel.id);
  const next = inState(board, "next").slice(0, 3);
  const done = inState(board, "done").slice(0, 5);
  const params = { projectId: String(id) };
  const go = board.cards.filter((c) => c.state === "needs_you" && c.reason === "your_go");
  return (
    <div className="today">
      <Landscape board={board} project={id} onOpen={open} />
      <AwayDigest project={id} />
      <div className="today-cols">
        <div>
          <StuckBlock cards={board.cards} project={id} onOpen={open} />
          <Questions project={id} go={go} onOpen={open} />
          <section className="block">
            <header className="block-head">
              <h2>{t("today.have")}</h2>
            </header>
            {done.length === 0 ? (
              <p className="quiet">{t("today.haveNone")}</p>
            ) : (
              done.map((c) => <Done key={c.id} card={c} project={id} onOpen={open} />)
            )}
          </section>
          <section className="block">
            <header className="block-head">
              <h2>{t("today.next")}</h2>
              {board.pulse.next > next.length && (
                <Link className="note link-pill" to="/p/$projectId/$tab" params={{ ...params, tab: "board" }}>
                  {fmt("board.more", { n: board.pulse.next - next.length })}
                </Link>
              )}
            </header>
            {next.length === 0 ? <p className="quiet">{t("today.nextNone")}</p> : next.map((c) => <Line key={c.id} card={c} text={c.summary} onOpen={open} place={c.place ?? undefined} />)}
          </section>
        </div>
        <div>
          <TrinaSays id={id} />
          <Plan project={id} />
        </div>
      </div>
      {panel && chosen && (
        <CardPanel key={panel.id} project={id} card={chosen} board={board} departments={departments} from={panel.from} start={panel.tab} onOpen={open} onClose={() => setPanel(null)} />
      )}
    </div>
  );
}

/** A finished feature: what the owner has, how to see it and, when it is on a page of the panel, the way there. */
function Done({ card: c, project, onOpen }: { card: OwnerCard; project: number; onOpen: (id: number, from: Element | null) => void }) {
  return (
    <div className="line-card pair" data-card={c.id}>
      <button aria-haspopup="dialog" onClick={(e) => onOpen(c.id, e.currentTarget.parentElement)}>
        <b>{c.title}</b>
        <small>{c.summary || fmt("now.done", { when: ago(c.changed_at) })}</small>
        {c.how && (
          <small className="try-it">
            <Icon name="arrow" size={14} />
            {c.how}
          </small>
        )}
      </button>
      <SeeIt card={c} project={project} fallback={(from) => onOpen(c.id, from)} />
    </div>
  );
}

function Line(props: { card: OwnerCard; text: string; place?: number; onOpen: (id: number, from: Element | null) => void }) {
  const { card: c } = props;
  return (
    <button className="line-card" data-card={c.id} aria-haspopup="dialog" onClick={(e) => props.onOpen(c.id, e.currentTarget)}>
      {props.place !== undefined && <span className="place">{props.place}</span>}
      <span>
        <b>{c.title}</b>
        {props.text && <small>{props.text}</small>}
      </span>
      <Ring done={c.done_orders} total={c.total_orders} />
    </button>
  );
}

/** The project's state as a landscape, and the same said in words. */
function Landscape({ board: b, project, onOpen }: { board: OwnerBoard; project: number; onOpen: (id: number, from: Element | null) => void }) {
  const skin = useSkin(project);
  const departments = useDepartments(project).data?.departments;
  const art = useMemo(() => scene(b.mood, skin.landscape, Math.min(FLOCK.length, Math.max(1, b.starlings))), [b.mood, b.starlings, skin.landscape]);
  const lead = inState(b, "running")[0];
  const broken = b.cards.find((c) => c.reason === "failure");
  const asked = b.questions + b.cards.filter((c) => c.reason === "your_go").length;
  const said = {
    needs: { title: count("today.needs", Math.max(1, asked)), text: t("today.needsText") },
    wrong: { title: broken ? fmt("today.wrong", { title: broken.title }) : t("today.wrongAny"), text: t("today.wrongText") },
    paused: { title: tx(`today.paused.${b.reason}`), text: b.until ? fmt("today.until", { when: at(b.until) }) : t("today.pausedText") },
    well: lead
      ? { title: lead.title, text: nowLine(lead, b, departments) }
      : { title: b.pulse.next > 0 ? t("today.starting") : t("today.calm"), text: b.pulse.next > 0 ? t("today.startingText") : t("today.calmText") },
  }[b.mood];
  const shown = b.mood === "wrong" ? broken : b.mood === "well" ? lead : undefined;
  return (
    <section className={`landscape ${b.mood}`} aria-label={t("tab.today")}>
      <div className="art" dangerouslySetInnerHTML={{ __html: art }} />
      <div className="said">
        <span className="tag">{tx(`mood.${b.mood}`)}</span>
        <h2>{said.title}</h2>
        <p>{said.text}</p>
        <div className="said-more">
          {b.mood === "well" && lead && <Ring done={lead.done_orders} total={lead.total_orders} />}
          {b.mood === "needs" && (
            <Link className="btn primary" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "decisions" }}>
              {t("decisions.answer")}
            </Link>
          )}
          {shown && (
            <button data-card={shown.id} onClick={(e) => onOpen(shown.id, e.currentTarget)}>
              {t("today.open")}
            </button>
          )}
          {b.starlings > 0 && <span className="tag">{count("card.starlings", b.starlings)}</span>}
        </div>
      </div>
    </section>
  );
}

/** The features that stopped by themselves, first of all wherever work shows. */
export function StuckBlock({ cards, project, onOpen }: { cards: OwnerCard[]; project: number; onOpen: (id: number, from: Element | null) => void }) {
  const stuck = cards.filter((c) => c.reason === "failure");
  if (stuck.length === 0) return null;
  return (
    <section className="block">
      <header className="block-head">
        <span className="state-mark stuck">
          <Icon name="alert" size={18} />
        </span>
        <h2>{t("today.stuck")}</h2>
        <span className="count">{stuck.length}</span>
      </header>
      {stuck.map((c) => (
        <Stuck key={c.id} card={c} project={project} onOpen={onOpen} />
      ))}
    </section>
  );
}

/** A feature that stopped by itself: what happened, and the way on without knowing anything about it. */
function Stuck({ card: c, project, onOpen }: { card: OwnerCard; project: number; onOpen: (id: number, from: Element | null) => void }) {
  const client = useQueryClient();
  const again = useMutation({
    mutationFn: () => api.retryTask(c.id),
    onSettled: () => {
      for (const key of ["cards", "tasks"]) void client.invalidateQueries({ queryKey: [key, project] });
      void client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  return (
    <div className="line-card pair" data-card={c.id}>
      <button aria-haspopup="dialog" onClick={(e) => onOpen(c.id, e.currentTarget.parentElement)}>
        <b>{c.title}</b>
        <small>{again.isError ? t("today.retryFailed") : t("today.stuckText")}</small>
      </button>
      <button className="primary see-it" disabled={again.isPending || again.isSuccess} onClick={() => again.mutate()}>
        <Icon name="retry" size={16} /> {again.isSuccess ? t("today.retrying") : t("today.retry")}
      </button>
    </div>
  );
}

/** What waits for the owner. What holds nothing up is said apart, in one line. */
function Questions({ project, go, onOpen }: { project: number; go: OwnerCard[]; onOpen: (id: number, from: Element | null) => void }) {
  const all = useQuery({ queryKey: ["decisions", project], queryFn: () => api.decisions(project) });
  const backlog = useQuery({ queryKey: ["backlog", project], queryFn: () => api.backlog(project) });
  const ideas = (backlog.data ?? []).filter(offered).length;
  const pending = (all.data ?? []).filter((d) => d.state === "pending");
  const calm = pending.filter((d) => d.kind === "parity").length;
  const now = pending.filter((d) => d.kind !== "parity").slice(0, 4);
  const params = { projectId: String(project) };
  return (
    <section className="block">
      {now.length + go.length === 0 ? (
        <p className="nothing">
          <span className="state-mark done" aria-hidden="true">
            <Icon name="check" size={17} />
          </span>
          {t("today.nothing")}
        </p>
      ) : (
        <>
          <header className="block-head">
            <h2>{t("today.asks")}</h2>
            <span className="count">{pending.length - calm + go.length}</span>
          </header>
          {go.map((c) => (
            <button key={c.id} className="line-card" data-card={c.id} aria-haspopup="dialog" onClick={(e) => onOpen(c.id, e.currentTarget)}>
              <span>
                <b>{c.title}</b>
                <small>{t("today.goText")}</small>
              </span>
              <span className="link-pill">{t("today.open")}</span>
            </button>
          ))}
          {now.map((d) => (
            <Link key={d.id} className="line-card" to="/p/$projectId/decisions/$decisionId" params={{ ...params, decisionId: String(d.id) }}>
              <span>
                <b>{d.title}</b>
                {d.summary && <small>{d.summary}</small>}
              </span>
              <span className="link-pill">{t("decisions.answer")}</span>
            </Link>
          ))}
        </>
      )}
      {calm + ideas > 0 && (
        <div className="calm">
          {ideas > 0 && (
            <Link className="link-pill" to="/p/$projectId/$tab" params={{ ...params, tab: "decisions" }} hash="proposals">
              {count("today.ideas", ideas)}
            </Link>
          )}
          {calm > 0 && (
            <Link className="link-pill" to="/p/$projectId/$tab" params={{ ...params, tab: "decisions" }}>
              {count("today.calmQuestions", calm)}
            </Link>
          )}
        </div>
      )}
    </section>
  );
}

/** Trina's last words and a line to answer her. */
function TrinaSays({ id }: { id: number }) {
  const q = useQuery({ queryKey: ["messages", id], queryFn: () => api.messages(id) });
  const client = useQueryClient();
  const navigate = useNavigate();
  const [text, setText] = useState("");
  const send = useMutation({
    mutationFn: (body: string) => api.send(id, body),
    onSuccess: () => {
      setText("");
      void client.invalidateQueries({ queryKey: ["messages", id] });
      void navigate({ to: "/p/$projectId/$tab", params: { projectId: String(id), tab: "chat" } });
    },
  });
  const last = [...(q.data?.messages ?? [])].reverse().find((m) => m.author === "lead" && m.kind !== "error" && !(m.kind === "notice" && isOver(m)));
  const words = !last ? "" : last.kind === "text" ? last.body.trim().split(/\n\s*\n/)[0] : noticeText(last) || noticeHint(last);
  return (
    <section className="block">
      <header className="block-head">
        <Avatar role="lead" size={30} busy={q.data?.lead_busy} />
        <h2>Trina</h2>
        <Link className="note link-pill" to="/p/$projectId/$tab" params={{ projectId: String(id), tab: "chat" }}>
          {t("today.talk")}
        </Link>
      </header>
      {words && (
        <div className="speech">
          <Prose text={words} />
        </div>
      )}
      <form
        className="say"
        onSubmit={(e) => {
          e.preventDefault();
          if (text.trim()) send.mutate(text.trim());
        }}
      >
        <input value={text} onChange={(e) => setText(e.target.value)} placeholder={t("today.write")} aria-label={t("today.write")} />
        <button className="primary" disabled={!text.trim() || send.isPending} aria-label={t("chat.send")} title={t("chat.send")}>
          <Icon name="send" size={17} />
        </button>
      </form>
    </section>
  );
}

/** What is left of the plan. */
function Plan({ project }: { project: number }) {
  const now = useQuery({ queryKey: ["usage-now"], queryFn: api.usageNow, refetchInterval: 30_000 });
  const claude = now.data?.providers.find((p) => p.provider === "claude");
  if (!claude) return null;
  const bars = [
    [t("top.weekly"), claude.windows.weekly],
    [t("top.fiveHour"), claude.windows.five_hour],
  ] as const;
  return (
    <section className="block">
      <header className="block-head">
        <h2>{t("today.usage")}</h2>
        <Link className="note link-pill" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "usage" }}>
          {t("today.detail")}
        </Link>
      </header>
      {bars.map(([label, w]) => (
        <div key={label} className="level" title={w.resets_at ? fmt("top.resets", { when: at(w.resets_at) }) : undefined}>
          <span>{label}</span>
          <i aria-hidden="true">
            <b style={{ width: `${Math.min(100, w.used_pct ?? 0)}%` }} />
          </i>
          <span>{w.used_pct === null ? "?" : `${Math.round(w.used_pct)} %`}</span>
        </div>
      ))}
      <p className="quiet">{fmt("fact.paid", { usd: usd(now.data!.money.month_paid_usd) })}</p>
    </section>
  );
}
