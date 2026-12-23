import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api, type BacklogEntry, type BacklogKind, type BacklogState } from "./api";
import { commentText, oldestFirst } from "./comments";
import { ago, fmt, t, tx } from "./i18n";

// ---- Backlog ------------------------------------------------------------------------------------------------------

const KINDS: BacklogKind[] = ["idea", "improvement", "bug", "feature"];
const KIND_ICON: Record<BacklogKind, string> = { idea: "💡", improvement: "↗", bug: "🐞", feature: "✦" };

export function Backlog({ id }: { id: number }) {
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
      <Comments entry={e.id} />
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
        💬 {fmt("backlog.comments", { n: list.length })}
      </button>
      {open && (
        <>
          {q.isSuccess && list.length === 0 && <p className="muted small">{t("backlog.commentsNone")}</p>}
          {list.length > 0 && (
            <ol className="comment-list">
              {list.map((c) => (
                <li key={c.id}>
                  <p className="pre">{c.body}</p>
                  <span className="muted small">
                    {t("backlog.by")}{" "}
                    {c.author === "user" || c.author === "lead" ? tx(`author.${c.author}`) : c.author} ·{" "}
                    {ago(c.created_at)}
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
