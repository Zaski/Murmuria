import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api, ApiFailure, type Term } from "./api";
import { fmt, t } from "./i18n";
import { Icon } from "./icons";

/**
 * The owner's own words: what they call things in this project and what each means. Trina learns them from the
 * owner's messages and reads every request through them; the owner fixes or removes what is not right, and an entry
 * the owner wrote or changed is never changed by Trina.
 */
export function Glossary({ project, listed, onList, onClose }: { project: number; listed: boolean; onList: () => void; onClose: () => void }) {
  const q = useQuery({ queryKey: ["glossary", project], queryFn: () => api.glossary(project) });
  const [editing, setEditing] = useState<number | "new" | null>(null);
  const terms = q.data ?? [];
  return (
    <article className="glossary">
      <button className="crumbs link-btn only-narrow" onClick={onClose}>
        <Icon name="back" size={16} /> {t("docs.back")}
      </button>
      <button className="crumbs link-btn only-wide" aria-expanded={listed} onClick={onList}>
        <Icon name={listed ? "back" : "menu"} size={16} /> {listed ? t("docs.hideList") : t("docs.back")}
      </button>
      <header className="doc-head">
        <h2>{t("glossary.title")}</h2>
      </header>
      <p className="hint">{t("glossary.intro")}</p>
      <div>
        {editing === "new" ? (
          <TermEditor project={project} onDone={() => setEditing(null)} />
        ) : (
          <button className="small" onClick={() => setEditing("new")}>
            <Icon name="plus" size={15} /> {t("glossary.add")}
          </button>
        )}
      </div>
      {q.isSuccess && terms.length === 0 && editing !== "new" && <p className="muted">{t("glossary.empty")}</p>}
      <ul className="glossary-list">
        {terms.map((term) => (
          <li key={term.id}>
            {editing === term.id ? (
              <TermEditor project={project} term={term} onDone={() => setEditing(null)} />
            ) : (
              <button
                type="button"
                className="term-row"
                aria-label={fmt("glossary.editOne", { term: term.term })}
                onClick={() => setEditing(term.id)}
              >
                <span className="term-word">{term.term}</span>
                <span className="term-meaning">{term.meaning}</span>
                <span className="term-who">{who(term)}</span>
              </button>
            )}
          </li>
        ))}
      </ul>
    </article>
  );
}

/** Where an entry comes from, in words. */
function who(term: Term): string {
  if (term.written_by === "owner") return t("glossary.owner");
  return term.learned_in ? fmt("glossary.learned", { code: `R-${term.learned_in}` }) : t("glossary.trina");
}

function TermEditor({ project, term, onDone }: { project: number; term?: Term; onDone: () => void }) {
  const client = useQueryClient();
  const [word, setWord] = useState(term?.term ?? "");
  const [meaning, setMeaning] = useState(term?.meaning ?? "");
  const refresh = () => client.invalidateQueries({ queryKey: ["glossary", project] });
  const save = useMutation({
    mutationFn: () =>
      term
        ? api.patchTerm(term.id, { term: word.trim(), meaning: meaning.trim() })
        : api.addTerm(project, { term: word.trim(), meaning: meaning.trim() }),
    onSuccess: () => {
      refresh();
      onDone();
    },
  });
  const remove = useMutation({
    mutationFn: () => api.deleteTerm(term!.id),
    onSuccess: () => {
      refresh();
      onDone();
    },
  });
  const failure = save.error instanceof ApiFailure ? save.error : null;
  const ready = word.trim().length > 0 && meaning.trim().length > 0;
  return (
    <form
      className="term-edit"
      onSubmit={(e) => {
        e.preventDefault();
        if (ready) save.mutate();
      }}
    >
      <label>
        {t("glossary.term")}
        <input value={word} onChange={(e) => setWord(e.target.value)} maxLength={80} autoFocus required />
      </label>
      <label>
        {t("glossary.meaning")}
        <textarea value={meaning} onChange={(e) => setMeaning(e.target.value)} maxLength={300} rows={2} required />
      </label>
      {failure && (
        <p className="field-error" role="alert">
          {failure.code === "exists" ? t("glossary.exists") : t("glossary.invalid")}
        </p>
      )}
      <div className="actions">
        {term && (
          <button type="button" className="small ghost danger" disabled={remove.isPending} onClick={() => remove.mutate()}>
            <Icon name="trash" size={15} /> {t("glossary.delete")}
          </button>
        )}
        <span className="grow" />
        <button type="button" className="small ghost" onClick={onDone}>
          {t("glossary.cancel")}
        </button>
        <button className="small primary" disabled={!ready || save.isPending}>
          {t("glossary.save")}
        </button>
      </div>
    </form>
  );
}
