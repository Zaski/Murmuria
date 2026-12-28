import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { type ReactNode, useId, useState } from "react";
import { api, type BacklogEntry, type BacklogKind, type BacklogState } from "./api";
import { decisionRequest, entryActions } from "./backlogDecision";
import { commentText, oldestFirst } from "./comments";
import { ago, fmt, t, tx } from "./i18n";
import { Icon, type IconName } from "./icons";
import { useCut, usePart } from "./Side";
import { useOpenSet } from "./useOpenSet";

const KINDS: BacklogKind[] = ["idea", "improvement", "bug", "feature"];
export const KIND_ICON: Record<BacklogKind, IconName> = { idea: "ideas", improvement: "rise", bug: "bug", feature: "sparkle" };
const AUTHORS = ["user", "lead", "starling", "head"];
/** Who wrote it, in the reader's words; a name nobody listed goes as it is. */
const authorName = (who: string) => (AUTHORS.includes(who) ? tx(`author.${who}`) : who);
const closed = (e: BacklogEntry) => e.state === "done" || e.state === "dropped";

/**
 * Ideas and pending work, the owner's and the team's own, newest first and in a fixed order: acting on an entry never
 * moves it. An entry closed here stays in place, with a way to undo, until the view is left.
 */
export function Backlog({ id }: { id: number }) {
  const q = useQuery({ queryKey: ["backlog", id], queryFn: () => api.backlog(id) });
  const [part, setPart] = usePart(["mine", "team"], "mine");
  const team = part === "team";
  const [kind, setKind] = useState<BacklogKind | "all">("all");
  const [department, setDepartment] = useState("");
  const [find, setFind] = useState("");
  const [showClosed, setShowClosed] = useState(false);
  const [justClosed, setJustClosed] = useState<Set<number>>(new Set());
  const every = q.data ?? [];
  const all = every.filter((e) => (e.audience === "team") === team);
  const open = (x: boolean) => every.filter((e) => (e.audience === "team") === x && !closed(e));
  const word = find.trim().toLocaleLowerCase();
  const list = all.filter(
    (e) =>
      (kind === "all" || e.kind === kind) &&
      (!team || !department || e.department === department) &&
      (!word || e.title.toLocaleLowerCase().includes(word) || e.details.toLocaleLowerCase().includes(word)) &&
      (closed(e) === showClosed || justClosed.has(e.id)),
  );
  const closedCount = all.filter(closed).length;
  const kinds = KINDS.map((k) => ({ k, n: all.filter((e) => e.kind === k && closed(e) === showClosed).length })).filter((x) => x.n > 0);
  const departments = [...new Set(open(true).map((e) => e.department))].filter(Boolean).sort();
  return (
    <div className="backlog">
      <div className="fused on-sheet" role="tablist" aria-label={t("backlog.whose")}>
        {(["mine", "team"] as const).map((x) => (
          <button key={x} role="tab" aria-selected={part === x} className={part === x ? "active" : ""} onClick={() => setPart(x)}>
            <Icon name={x === "mine" ? "hand" : "crew"} size={17} /> {t(x === "mine" ? "backlog.mine" : "backlog.team")} <span className="badge">{open(x === "team").length}</span>
          </button>
        ))}
      </div>
      <section className="block backlog-block">
        {team ? <p className="backlog-team">{t("backlog.teamHint")}</p> : <NewEntry id={id} />}
        <div className="filters" role="group">
          <button className={`pill ${kind === "all" ? "on" : ""}`} aria-pressed={kind === "all"} onClick={() => setKind("all")}>
            {t("backlog.all")}
          </button>
          {kinds.map(({ k, n }) => (
            <button key={k} className={`pill ${kind === k ? "on" : ""}`} aria-pressed={kind === k} onClick={() => setKind(k)}>
              <Icon name={KIND_ICON[k]} size={15} /> {t(`backlog.kind.${k}`)} <span className="count">{n}</span>
            </button>
          ))}
          <span className="grow" />
          {team && departments.length > 1 && (
            <select value={department} aria-label={t("backlog.department")} onChange={(e) => setDepartment(e.target.value)}>
              <option value="">{t("backlog.everyDepartment")}</option>
              {departments.map((d) => (
                <option key={d} value={d}>
                  {departmentWord(d)} ({open(true).filter((e) => e.department === d).length})
                </option>
              ))}
            </select>
          )}
          {all.length > 8 && <input type="search" value={find} onChange={(e) => setFind(e.target.value)} placeholder={t("backlog.find")} aria-label={t("backlog.find")} />}
          {closedCount > 0 && (
            <label className="switch-row">
              {t("backlog.closed")}
              <span className="switch">
                <input type="checkbox" checked={showClosed} onChange={(e) => setShowClosed(e.target.checked)} />
                <span aria-hidden="true" />
              </span>
            </label>
          )}
        </div>
        {q.isSuccess && list.length === 0 && <p className="empty-line">{word || kind !== "all" ? t("backlog.noneFound") : t("backlog.empty")}</p>}
        <Entries
          key={`${part}${kind}${department}${word}${showClosed}`}
          list={list}
          team={team}
          settled={(e) => justClosed.has(e.id) && closed(e) && !showClosed}
          onClosed={(e) => setJustClosed((s) => new Set(s).add(e.id))}
        />
      </section>
    </div>
  );
}

/** A department's name by its key; one the project lost, as it was written. */
const departmentWord = (key: string) => (tx(`dept.${key}`) === `dept.${key}` ? key : tx(`dept.${key}`));

function Entries({ list, team, settled, onClosed }: { list: BacklogEntry[]; team: boolean; settled: (e: BacklogEntry) => boolean; onClosed: (e: BacklogEntry) => void }) {
  const { shown, more } = useCut(list, 20);
  const [open, toggle] = useOpenSet<number>();
  return (
    <div className="entries">
      {shown.map((e) => (
        <Entry key={e.id} e={e} team={team} open={open.has(e.id)} toggle={() => toggle(e.id)} settled={settled(e)} onClosed={() => onClosed(e)} />
      ))}
      {more}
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
      className="new-entry"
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

/** One entry: its kind, its name and how it stands; pressed, what it is about, its comments and what can be done. */
function Entry({ e, team, open, toggle, onClosed, settled }: { e: BacklogEntry; team: boolean; open: boolean; toggle: () => void; onClosed: () => void; settled: boolean }) {
  const details = useId();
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
  const actions = (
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
  );
  return (
    <article className={`entry ${e.state} ${settled ? "settled" : ""} ${open ? "open" : ""}`}>
      <button className="entry-row" aria-expanded={open} aria-controls={open ? details : undefined} onClick={toggle}>
        <span className="bird-disc" title={t(`backlog.kind.${e.kind}`)}>
          <Icon name={KIND_ICON[e.kind]} size={17} />
        </span>
        <span className="entry-name">
          <b>{e.title}</b>
          {!open && e.details && <small>{e.details}</small>}
        </span>
        {team && e.department && <small className="entry-dept">{departmentWord(e.department)}</small>}
        {e.state !== "open" && <span className={`tag ${e.state}`}>{t(`backlog.state.${e.state}`)}</span>}
        <Icon name="down" size={16} />
      </button>
      {settled && actions}
      {open && !settled && (
        <div className="entry-open" id={details}>
          {e.details && <p className="pre">{e.details}</p>}
          {e.trigger_note && (
            <p className="trigger">
              <Icon name="clock" size={15} /> {e.trigger_note}
            </p>
          )}
          <Comments entry={e.id} />
          <div className="entry-foot">
            <span className="faint" title={new Date(e.updated_at).toLocaleString()}>
              {fmt("backlog.byWhen", { who: authorName(e.author), when: ago(e.created_at) })}
            </span>
            {actions}
          </div>
        </div>
      )}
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
