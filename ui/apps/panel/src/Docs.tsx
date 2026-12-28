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
import { Side, SideHead, type TabLink, usePart } from "./Side";

const KIND_ICON: Record<DocKind, IconName> = { maxim: "star", rule: "shield", report: "docs", note: "edit", vision: "layers" };
const followed = (d: Pick<Doc, "kind">) => d.kind === "maxim" || d.kind === "rule";

/** Who wrote a page, in words. */
export function authorName(a: string): string {
  if (a === "user") return t("chat.you");
  if (a === "claude") return "Claude";
  return a in ROLES ? roleName(a) : a;
}

const GROUPS: { key: string; has: (d: Doc) => boolean; folded?: boolean }[] = [
  // What the team keeps to reads in the order it was set; the rest, newest first.
  { key: "vision", has: (d) => d.kind === "vision" },
  { key: "rules", has: followed },
  { key: "report", has: (d) => d.kind === "report" },
  { key: "note", has: (d) => d.kind === "note", folded: true },
];
/** From how many pages on the list can be searched. */
const MANY = 8;

/** The project's documentation: what the team keeps to, reports for the owner, and notes. */
export function Docs({ id, doc }: { id: number; doc?: number }) {
  const q = useQuery({ queryKey: ["docs", id], queryFn: () => api.docs(id) });
  const [draft, setDraft] = useState(false);
  const [find, setFind] = useState("");
  // The owner's words have no page of their own: they are a part of this one.
  const [part] = usePart(["words"], "");
  // A report can take the whole width; the list stays as the owner left it.
  const [wide, setWide] = useState(() => localStorage.getItem("docs.list") === "hidden");
  const all = q.data ?? [];
  const words = part === "words" || (doc === undefined && all.length === 0);
  const newest = [...all].sort((x, y) => y.updated_at - x.updated_at);
  const first = newest.find((d) => d.kind === "vision") ?? newest.find((d) => d.kind === "report") ?? newest[0];
  const shown = doc !== undefined ? all.find((d) => d.id === doc) : words ? undefined : first;
  const word = find.trim().toLocaleLowerCase();
  const wanted = (d: Doc) => !word || d.title.toLocaleLowerCase().includes(word) || d.body.toLocaleLowerCase().includes(word);
  const params = { projectId: String(id) };
  const list = () => {
    localStorage.setItem("docs.list", wide ? "shown" : "hidden");
    setWide(!wide);
  };
  return (
    <Side
      label={t("tab.docs")}
      open={draft ? null : shown ? String(shown.id) : words ? "words" : null}
      wide={wide && !draft && !!shown}
      className="docs"
      top={
        <>
          <button onClick={() => setDraft(true)}>
            <Icon name="plus" size={16} /> {t("docs.new")}
          </button>
          {all.length > MANY && <input type="search" value={find} onChange={(e) => setFind(e.target.value)} placeholder={t("docs.find")} aria-label={t("docs.find")} />}
        </>
      }
      groups={[
        ...GROUPS.map((g) => ({
          key: g.key,
          title: tx(`docs.group.${g.key}`),
          folded: g.folded && !word,
          parts: (g.key === "rules" ? [...all].sort((x, y) => x.id - y.id) : newest)
            .filter((d) => g.has(d) && wanted(d))
            .map((d) => ({
              key: String(d.id),
              title: d.title,
              note: followed(d) && !d.active ? t("docs.paused") : g.key === "rules" ? undefined : ago(d.updated_at),
              off: followed(d) && !d.active,
              icon: <Icon name={KIND_ICON[d.kind]} size={17} />,
              link: (tab: TabLink) => (
                <Link to="/p/$projectId/docs/$docId" params={{ ...params, docId: String(d.id) }} {...tab} onClick={() => setDraft(false)} />
              ),
            })),
        })),
        {
          key: "words",
          title: t("docs.group.words"),
          parts: word
            ? []
            : [
                {
                  key: "words",
                  title: t("glossary.entry"),
                  icon: <Icon name="chat" size={17} />,
                  link: (tab: TabLink) => (
                    <Link to="/p/$projectId/$tab" params={{ ...params, tab: "docs" }} hash="words" {...tab} onClick={() => setDraft(false)} />
                  ),
                },
              ],
        },
      ]}
    >
      {draft ? (
        <DocEditor project={id} kind="maxim" onDone={() => setDraft(false)} />
      ) : shown ? (
        <DocPage key={shown.id} project={id} d={shown} wide={wide} onWide={list} />
      ) : words && q.isSuccess ? (
        <Glossary project={id} />
      ) : (
        q.isSuccess && <p className="empty-line">{t("docs.gone")}</p>
      )}
    </Side>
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

function DocPage({ project, d, wide, onWide }: { project: number; d: Doc; wide: boolean; onWide: () => void }) {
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
      <SideHead
        icon={
          <span className="bird-disc">
            <Icon name={KIND_ICON[d.kind]} size={18} />
          </span>
        }
        title={d.title}
        note={
          <span className="doc-meta" title={new Date(d.updated_at).toLocaleString()}>
            {tx(`docs.kind.${d.kind}`)} <Author a={d.author} /> {fmt("docs.updated", { when: ago(d.updated_at) })}
          </span>
        }
      >
        {followed(d) && (
          <label className="switch-row">
            {t("docs.followed")}
            <span className="switch">
              <input type="checkbox" checked={d.active} disabled={toggle.isPending} onChange={() => toggle.mutate()} />
              <span aria-hidden="true" />
            </span>
          </label>
        )}
        <button className="small only-wide" aria-pressed={wide} onClick={onWide}>
          <Icon name={wide ? "menu" : "open"} size={15} /> {wide ? t("docs.back") : t("docs.wide")}
        </button>
        <button className="small" onClick={() => setEditing(true)}>
          <Icon name="edit" size={15} /> {t("docs.edit")}
        </button>
        {sure ? (
          <span className="confirm">
            <span className="muted small">{t("docs.sure")}</span>
            <button className="small" onClick={() => setSure(false)}>
              {t("docs.cancel")}
            </button>
            <button className="small danger" disabled={remove.isPending} onClick={() => remove.mutate()}>
              {t("docs.delete")}
            </button>
          </span>
        ) : (
          <button className="small" onClick={() => setSure(true)} aria-label={t("docs.delete")} title={t("docs.delete")}>
            <Icon name="trash" size={15} />
          </button>
        )}
      </SideHead>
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
