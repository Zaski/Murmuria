import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { api, type BacklogEntry, type BacklogKind, type BacklogState } from "./api";
import { decisionRequest, entryActions } from "./backlogDecision";
import { commentText, oldestFirst } from "./comments";
import { ago, fmt, t, tx } from "./i18n";
import { Icon, type IconName } from "./icons";

const KINDS: BacklogKind[] = ["idea", "improvement", "bug", "feature"];
export const KIND_ICON: Record<BacklogKind, IconName> = { idea: "ideas", improvement: "rise", bug: "bug", feature: "sparkle" };
const AUTHORS = ["user", "lead", "starling", "head"];
/** Who wrote it, in the reader's words; a name nobody listed goes as it is. */
const authorName = (who: string) => (AUTHORS.includes(who) ? tx(`author.${who}`) : who);
const closed = (e: BacklogEntry) => e.state === "done" || e.state === "dropped";

/**
 * Ideas and pending work, newest first and in a fixed order: acting on an entry never moves it. An entry closed
 * here stays in place, with a way to undo, until the view is left.
 */
export function Backlog({ id }: { id: number }) {
  const q = useQuery({ queryKey: ["backlog", id], queryFn: () => api.backlog(id) });
  const [kind, setKind] = useState<BacklogKind | "all">("all");
  const [team, setTeam] = useState(false);
  const [showClosed, setShowClosed] = useState(false);
  const [justClosed, setJustClosed] = useState<Set<number>>(new Set());
  const every = q.data ?? [];
  const all = every.filter((e) => (e.audience === "team") === team);
  const waiting = (mine: boolean) => every.filter((e) => (e.audience === "team") !== mine && !closed(e)).length;
  const list = all.filter((e) => (kind === "all" || e.kind === kind) && (closed(e) === showClosed || justClosed.has(e.id)));
  const closedCount = all.filter(closed).length;
  return (
    <div className="backlog">
      <div className="segmented" role="radiogroup" aria-label={t("backlog.whose")}>
        {[false, true].map((x) => (
          <button key={String(x)} role="radio" aria-checked={team === x} className={team === x ? "on" : ""} onClick={() => setTeam(x)}>
            {t(x ? "backlog.team" : "backlog.mine")} <span className="count">{waiting(!x)}</span>
          </button>
        ))}
      </div>
      {team ? <p className="block backlog-team">{t("backlog.teamHint")}</p> : <NewEntry id={id} />}
      <div className="filters" role="group">
        {(["all", ...KINDS] as const).map((k) => (
          <button key={k} className={`pill ${kind === k ? "on" : ""}`} aria-pressed={kind === k} onClick={() => setKind(k)}>
            {k !== "all" && <Icon name={KIND_ICON[k]} size={15} />}
            {k === "all" ? t("backlog.all") : t(`backlog.kind.${k}`)}
          </button>
        ))}
        <span className="grow" />
        {closedCount > 0 && (
          <label className="toggle">
            <input type="checkbox" checked={showClosed} onChange={(e) => setShowClosed(e.target.checked)} />
            {t("backlog.closed")}
          </label>
        )}
      </div>
      {q.isSuccess && list.length === 0 && <p className="empty-line">{t("backlog.empty")}</p>}
      <div className="entries">
        {list.map((e) => (
          <Entry
            key={e.id}
            e={e}
            onClosed={() => setJustClosed((s) => new Set(s).add(e.id))}
            settled={justClosed.has(e.id) && closed(e) && !showClosed}
          />
        ))}
      </div>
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
      <div className="row">
        <input
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          onFocus={() => setOpen(true)}
          placeholder={t("backlog.title")}
          aria-label={t("backlog.title")}
        />
        <button className="primary" disabled={!title.trim() || add.isPending}>
          <Icon name="plus" /> {t("backlog.add")}
        </button>
      </div>
      {open && (
        <>
          <div className="segmented" role="radiogroup" aria-label={t("backlog.kindLabel")}>
            {KINDS.map((k) => (
              <button
                type="button"
                key={k}
                role="radio"
                aria-checked={kind === k}
                className={kind === k ? "on" : ""}
                onClick={() => setKind(k)}
              >
                <Icon name={KIND_ICON[k]} size={15} /> {t(`backlog.kind.${k}`)}
              </button>
            ))}
          </div>
          <textarea value={details} onChange={(e) => setDetails(e.target.value)} placeholder={t("backlog.details")} rows={2} />
          <input
            value={trigger}
            onChange={(e) => setTrigger(e.target.value)}
            placeholder={t("backlog.trigger")}
            title={t("backlog.triggerHint")}
          />
        </>
      )}
    </form>
  );
}

/** Opens the decision on a proposed entry (or the one already open) and goes to it. */
export function useDecideBacklog() {
  const client = useQueryClient();
  const navigate = useNavigate();
  return useMutation({
    mutationFn: (e: BacklogEntry) => api.decideBacklog(e.id, decisionRequest(e, tx)),
    onSuccess: (d) => {
      for (const key of ["backlog", "decisions"]) client.invalidateQueries({ queryKey: [key, d.project_id] });
      client.invalidateQueries({ queryKey: ["projects"] });
      navigate({
        to: "/p/$projectId/decisions/$decisionId",
        params: { projectId: String(d.project_id), decisionId: String(d.id) },
      });
    },
  });
}

/** A link to one of the project's decisions. */
function ToDecision({ project, id, className, children }: { project: number; id: number; className: string; children: ReactNode }) {
  return (
    <Link
      to="/p/$projectId/decisions/$decisionId"
      params={{ projectId: String(project), decisionId: String(id) }}
      className={className}
    >
      {children}
    </Link>
  );
}

function Entry({ e, onClosed, settled }: { e: BacklogEntry; onClosed: () => void; settled: boolean }) {
  const client = useQueryClient();
  const decide = useDecideBacklog();
  const set = useMutation({
    mutationFn: (state: BacklogState) => api.updateBacklog(e.id, { state }),
    onMutate: async (state) => {
      // Optimistic and in place: the entry changes where it is.
      await client.cancelQueries({ queryKey: ["backlog", e.project_id] });
      client.setQueryData<BacklogEntry[]>(["backlog", e.project_id], (all) => all?.map((x) => (x.id === e.id ? { ...x, state } : x)));
      if (state === "done" || state === "dropped") onClosed();
    },
    onSettled: () => {
      client.invalidateQueries({ queryKey: ["backlog", e.project_id] });
      client.invalidateQueries({ queryKey: ["projects"] });
    },
  });
  const can = entryActions(e);
  const label: Record<BacklogState, string> = {
    proposed: "",
    open: settled ? t("backlog.undo") : t("backlog.reopen"),
    planned: t("backlog.plan"),
    done: t("backlog.markDone"),
    dropped: t("backlog.drop"),
  };
  const author = authorName(e.author);
  return (
    <article className={`card entry ${e.state} ${settled ? "settled" : ""}`}>
      <div className="entry-head">
        <span className="kind" title={t(`backlog.kind.${e.kind}`)}>
          <Icon name={KIND_ICON[e.kind]} />
        </span>
        <h4>{e.title}</h4>
        {e.state !== "open" && <span className={`chip ${e.state}`}>{t(`backlog.state.${e.state}`)}</span>}
      </div>
      {!settled && e.details && <p className="pre">{e.details}</p>}
      {!settled && e.trigger_note && (
        <p className="trigger">
          <Icon name="clock" size={15} /> {e.trigger_note}
        </p>
      )}
      {!settled && <Comments entry={e.id} />}
      <div className="entry-foot">
        <span className="faint" title={new Date(e.updated_at).toLocaleString()}>
          {fmt("backlog.byWhen", { who: author, when: ago(e.created_at) })}
        </span>
        <span className="actions">
          {can.last !== null && (
            <ToDecision project={e.project_id} id={can.last} className="link-btn">
              {t("backlog.seeDecision")}
            </ToDecision>
          )}
          {can.open !== null && (
            <ToDecision project={e.project_id} id={can.open} className="button small">
              <Icon name="question" size={15} /> {t("backlog.openDecision")} <Icon name="arrow" size={15} />
            </ToDecision>
          )}
          {can.decide && (
            <button className="small" title={t("backlog.decideHint")} disabled={decide.isPending} onClick={() => decide.mutate(e)}>
              {t("backlog.decide")} <Icon name="arrow" size={15} />
            </button>
          )}
          {can.states.map((s, i) => (
            <button
              key={s}
              className={`small ${i > 0 || s === "dropped" ? "ghost" : ""}`}
              disabled={set.isPending}
              onClick={() => set.mutate(s)}
            >
              {label[s]}
            </button>
          ))}
        </span>
      </div>
    </article>
  );
}

/** The entry's comments, the oldest first, and a field to add one. Commenting never changes the entry's state. */
function Comments({ entry }: { entry: number }) {
  const client = useQueryClient();
  const q = useQuery({ queryKey: ["backlog-comments", entry], queryFn: () => api.backlogComments(entry) });
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const add = useMutation({
    mutationFn: (body: string) => api.addBacklogComment(entry, body),
    onSuccess: () => {
      setDraft("");
      client.invalidateQueries({ queryKey: ["backlog-comments", entry] });
    },
  });
  const list = oldestFirst(q.data ?? []);
  const text = commentText(draft);
  return (
    <section className="comments">
      <button type="button" className="link small" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="chat" size={15} /> {fmt("backlog.comments", { n: list.length })}
      </button>
      {open && (
        <>
          {q.isSuccess && list.length === 0 && <p className="faint small">{t("backlog.commentsNone")}</p>}
          {list.length > 0 && (
            <ol className="comment-list">
              {list.map((c) => (
                <li key={c.id}>
                  <p className="pre">{c.body}</p>
                  <span className="faint small" title={new Date(c.created_at).toLocaleString()}>
                    {fmt("backlog.byWhen", {
                      who: authorName(c.author),
                      when: ago(c.created_at),
                    })}
                  </span>
                </li>
              ))}
            </ol>
          )}
          <form
            className="row comment-new"
            onSubmit={(ev) => {
              ev.preventDefault();
              if (text) add.mutate(text);
            }}
          >
            <textarea
              value={draft}
              onChange={(ev) => setDraft(ev.target.value)}
              onKeyDown={(ev) => {
                if (ev.key === "Enter" && (ev.ctrlKey || ev.metaKey)) {
                  ev.preventDefault();
                  if (text) add.mutate(text);
                }
              }}
              placeholder={t("backlog.commentPlaceholder")}
              aria-label={t("backlog.commentPlaceholder")}
              rows={2}
            />
            <button className="small" disabled={!text || add.isPending}>
              {t("backlog.commentAdd")}
            </button>
          </form>
        </>
      )}
    </section>
  );
}
