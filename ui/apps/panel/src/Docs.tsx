import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { api, DOC_KINDS, type Doc, type DocKind } from "./api";
import { Avatar } from "./Avatar";
import { Glossary } from "./Glossary";
import { ago, fmt, t, tx } from "./i18n";
import { Icon, type IconName } from "./icons";
import { ROLES, type Role, roleName } from "./people";
import { Rich } from "./rich";

const KIND_ICON: Record<DocKind, IconName> = { maxim: "star", rule: "shield", report: "docs", note: "edit", vision: "layers" };
const followed = (d: Pick<Doc, "kind">) => d.kind === "maxim" || d.kind === "rule";

/** Who wrote a page, in words. */
export function authorName(a: string): string {
  if (a === "user") return t("chat.you");
  if (a === "claude") return "Claude";
  return a in ROLES ? roleName(a) : a;
}

/** The project's documentation: what the team keeps to, reports for the owner, and notes. */
export function Docs({ id, doc }: { id: number; doc?: number }) {
  const q = useQuery({ queryKey: ["docs", id], queryFn: () => api.docs(id) });
  const [draft, setDraft] = useState<DocKind | null>(null);
  // The owner's words open in the page area, like a draft: no address of their own.
  const [words, setWords] = useState(false);
  const all = q.data ?? [];
  const shown = doc ? all.find((d) => d.id === doc) : undefined;
  const groups: { key: string; docs: Doc[] }[] = [
    // What the team keeps to reads in the order it was set; reports and notes, newest first.
    { key: "rules", docs: all.filter(followed).sort((a, b) => a.id - b.id) },
    { key: "vision", docs: all.filter((d) => d.kind === "vision") },
    { key: "report", docs: all.filter((d) => d.kind === "report") },
    { key: "note", docs: all.filter((d) => d.kind === "note") },
  ];
  const open = doc !== undefined || draft !== null || words;
  // An open page takes the whole width (reports draw wide); the list stays one click away, as the owner left it.
  const [listed, setListed] = useState(() => localStorage.getItem("docs.list") === "shown");
  const list = () => {
    localStorage.setItem("docs.list", listed ? "hidden" : "shown");
    setListed(!listed);
  };
  return (
    <div className={`docs ${open ? "has-doc" : ""} ${open && !listed ? "reading" : ""}`}>
      <aside className="doc-list" aria-label={t("tab.docs")}>
        <p className="hint">{t("docs.intro")}</p>
        <button
          className="primary new-doc"
          onClick={() => {
            setWords(false);
            setDraft("maxim");
          }}
        >
          <Icon name="plus" /> {t("docs.new")}
        </button>
        <ul>
          <li>
            <button
              type="button"
              className={`doc-link glossary-link ${words ? "on" : ""}`}
              aria-pressed={words}
              onClick={() => {
                setDraft(null);
                setWords(true);
              }}
            >
              <Icon name="chat" size={16} />
              <span className="title">{t("glossary.entry")}</span>
            </button>
          </li>
        </ul>
        {groups.map(
          (g) =>
            g.docs.length > 0 && (
              <section key={g.key}>
                <h3>{tx(`docs.group.${g.key}`)}</h3>
                <ul>
                  {g.docs.map((d) => (
                    <li key={d.id}>
                      <Link
                        to="/p/$projectId/docs/$docId"
                        params={{ projectId: String(id), docId: String(d.id) }}
                        className={`doc-link ${d.id === doc && !words ? "on" : ""} ${followed(d) && !d.active ? "off" : ""}`}
                        onClick={() => {
                          setDraft(null);
                          setWords(false);
                        }}
                      >
                        <Icon name={KIND_ICON[d.kind]} size={16} />
                        <span className="title">{d.title}</span>
                        {followed(d) && !d.active && <span className="faint">{t("docs.paused")}</span>}
                      </Link>
                    </li>
                  ))}
                </ul>
              </section>
            ),
        )}
        {q.isSuccess && all.length === 0 && <p className="muted">{t("docs.empty")}</p>}
      </aside>
      <div className="doc">
        {draft !== null ? (
          <DocEditor project={id} kind={draft} onDone={() => setDraft(null)} />
        ) : words ? (
          <Glossary project={id} listed={listed} onList={list} onClose={() => setWords(false)} />
        ) : shown ? (
          <DocPage key={shown.id} project={id} d={shown} listed={listed} onList={list} />
        ) : doc !== undefined && q.isSuccess ? (
          <p className="empty-line">{t("docs.gone")}</p>
        ) : (
          <div className="doc-pick">
            <Icon name="docs" size={28} />
            <p>{all.length ? t("docs.pick") : t("docs.empty")}</p>
          </div>
        )}
      </div>
    </div>
  );
}

function Author({ a }: { a: string }) {
  return (
    <span className="asker">
      {a in ROLES && a !== "user" && <Avatar role={a as Role} size={22} />}
      {authorName(a)}
    </span>
  );
}

function DocPage({ project, d, listed, onList }: { project: number; d: Doc; listed: boolean; onList: () => void }) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const [editing, setEditing] = useState(false);
  const [sure, setSure] = useState(false);
  const refresh = () => client.invalidateQueries({ queryKey: ["docs", project] });
  const toggle = useMutation({ mutationFn: () => api.patchDoc(d.id, { active: !d.active }), onSettled: refresh });
  const remove = useMutation({
    mutationFn: () => api.deleteDoc(d.id),
    onSuccess: () => navigate({ to: "/p/$projectId/$tab", params: { projectId: String(project), tab: "docs" } }),
    onSettled: refresh,
  });
  if (editing) return <DocEditor project={project} d={d} kind={d.kind} onDone={() => setEditing(false)} />;
  return (
    <article className="doc-page">
      <Link className="crumbs link-btn only-narrow" to="/p/$projectId/$tab" params={{ projectId: String(project), tab: "docs" }}>
        <Icon name="back" size={16} /> {t("docs.back")}
      </Link>
      <button className="crumbs link-btn only-wide" aria-expanded={listed} onClick={onList}>
        <Icon name={listed ? "back" : "menu"} size={16} /> {listed ? t("docs.hideList") : t("docs.back")}
      </button>
      <header className="doc-head">
        <span className="chip">
          <Icon name={KIND_ICON[d.kind]} /> {tx(`docs.kind.${d.kind}`)}
        </span>
        <h2>{d.title}</h2>
        <span className="doc-meta">
          <Author a={d.author} />
          <span className="faint" title={new Date(d.updated_at).toLocaleString()}>
            {fmt("docs.updated", { when: ago(d.updated_at) })}
          </span>
        </span>
      </header>
      <div className="doc-actions">
        {followed(d) && (
          <label className="switch-row">
            <span className="switch">
              <input type="checkbox" checked={d.active} disabled={toggle.isPending} onChange={() => toggle.mutate()} />
              <span aria-hidden="true" />
            </span>
            {t("docs.followed")}
          </label>
        )}
        <span className="grow" />
        <button className="small" onClick={() => setEditing(true)}>
          <Icon name="edit" size={15} /> {t("docs.edit")}
        </button>
        {sure ? (
          <span className="confirm">
            <span className="muted small">{t("docs.sure")}</span>
            <button className="small ghost" onClick={() => setSure(false)}>
              {t("docs.cancel")}
            </button>
            <button className="small danger" disabled={remove.isPending} onClick={() => remove.mutate()}>
              {t("docs.delete")}
            </button>
          </span>
        ) : (
          <button className="small ghost" onClick={() => setSure(true)} aria-label={t("docs.delete")} title={t("docs.delete")}>
            <Icon name="trash" size={15} />
          </button>
        )}
      </div>
      {d.body.trim() ? <Rich text={d.body} title={d.title} /> : <p className="muted">{t("docs.noBody")}</p>}
    </article>
  );
}

function DocEditor({ project, d, kind: start, onDone }: { project: number; d?: Doc; kind: DocKind; onDone: () => void }) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const [kind, setKind] = useState<DocKind>(start);
  const [title, setTitle] = useState(d?.title ?? "");
  const [body, setBody] = useState(d?.body ?? "");
  const save = useMutation({
    mutationFn: () => (d ? api.patchDoc(d.id, { kind, title, body }) : api.addDoc(project, { kind, title, body })),
    onSuccess: (saved) => {
      client.invalidateQueries({ queryKey: ["docs", project] });
      onDone();
      if (!d) navigate({ to: "/p/$projectId/docs/$docId", params: { projectId: String(project), docId: String(saved.id) } });
    },
  });
  return (
    <form
      className="doc-edit"
      onSubmit={(e) => {
        e.preventDefault();
        if (title.trim()) save.mutate();
      }}
    >
      <div className="segmented" role="radiogroup" aria-label={t("docs.kindLabel")}>
        {DOC_KINDS.map((k) => (
          <button
            key={k}
            type="button"
            role="radio"
            aria-checked={kind === k}
            className={kind === k ? "on" : ""}
            onClick={() => setKind(k)}
          >
            <Icon name={KIND_ICON[k]} size={15} /> {tx(`docs.kind.${k}`)}
          </button>
        ))}
      </div>
      <p className="hint">{tx(`docs.kindHint.${kind}`)}</p>
      <label>
        {t("docs.titleLabel")}
        <input value={title} onChange={(e) => setTitle(e.target.value)} autoFocus maxLength={160} required />
      </label>
      <label>
        {t("docs.bodyLabel")}
        <textarea value={body} onChange={(e) => setBody(e.target.value)} rows={14} />
      </label>
      <p className="hint">{t("docs.format")}</p>
      <div className="actions">
        <button type="button" className="ghost" onClick={onDone}>
          {t("docs.cancel")}
        </button>
        <button className="primary" disabled={!title.trim() || save.isPending}>
          {t("docs.save")}
        </button>
      </div>
    </form>
  );
}
