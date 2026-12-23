import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api, type Setting } from "./api";
import { chosenLang, t, tx } from "./i18n";

export function GlobalSettings() {
  return (
    <section className="project-view">
      <header className="project-head">
        <h1>{t("settings.title")}</h1>
        <span className="chip">{t("settings.global")}</span>
      </header>
      <div className="tab-body">
        <div className="settings">
          <section className="card">
            <h3>{t("settings.language")}</h3>
            <div className="setting">
              <div className="segmented" role="radiogroup" aria-label={t("settings.language")}>
                {(["system", "es", "en"] as const).map((v) => (
                  <button
                    key={v}
                    role="radio"
                    aria-checked={chosenLang === v}
                    className={chosenLang === v ? "on" : ""}
                    onClick={() => {
                      if (v === "system") localStorage.removeItem("murmuria.lang");
                      else localStorage.setItem("murmuria.lang", v);
                      // The tray menu follows the panel's language: tell the core before the page reloads.
                      void api.putSetting("ui.language", v).finally(() => window.location.reload());
                    }}
                  >
                    {tx(`settings.language.${v}`)}
                  </button>
                ))}
              </div>
            </div>
          </section>
        </div>
        <SettingsPanel />
      </div>
    </section>
  );
}

const GROUPS: { title: string; keys: string[] }[] = [
  {
    title: "settings.tools",
    keys: ["tools.script_languages", "tools.prefer_installed", "tools.installs", "tools.architect_may_choose"],
  },
  { title: "settings.usage", keys: ["usage.five_hour_budget_usd", "usage.weekly_budget_usd"] },
  {
    title: "settings.team",
    keys: [
      "lead.model",
      "architect.enabled",
      "architect.model",
      "briefer.enabled",
      "briefer.model",
      "builder.model",
      "reviewer.model",
      "final_reviewer.enabled",
      "final_reviewer.model",
      "coach.enabled",
      "coach.model",
      "worktree.links",
    ],
  },
];

/** Global settings, or one project's: each row says where its value comes from and can go back to the global. */
export function SettingsPanel({ project }: { project?: number }) {
  const q = useQuery({ queryKey: ["settings", project ?? 0], queryFn: () => api.settings(project) });
  const client = useQueryClient();
  const put = useMutation({
    mutationFn: ({ key, value }: { key: string; value: unknown }) => api.putSetting(key, value, project),
    onSettled: () => client.invalidateQueries({ queryKey: ["settings"] }),
  });
  const save = (key: string, value: unknown) => put.mutate({ key, value });
  const byKey = new Map((q.data ?? []).map((s) => [s.key, s]));
  return (
    <div className="settings">
      {project !== undefined && <p className="muted">{t("settings.project")}</p>}
      {GROUPS.map((g) => (
        <section key={g.title} className="card">
          <h3>{tx(g.title)}</h3>
          {g.keys.map((k) => {
            const s = byKey.get(k);
            return s ? <Row key={k} s={s} project={project} save={save} /> : null;
          })}
        </section>
      ))}
    </div>
  );
}

function Row({ s, project, save }: { s: Setting; project?: number; save: (k: string, v: unknown) => void }) {
  const label = tx(`settings.${s.key}`);
  const overridden = project !== undefined && s.source === "project";
  return (
    <div className={`setting ${overridden ? "overridden" : ""}`}>
      <div className="setting-head">
        <span className="label">{label}</span>
        <span className={`chip src-${s.source}`}>{tx(`settings.source.${s.source}`)}</span>
        {overridden && (
          <button className="link small" onClick={() => save(s.key, null)}>
            {t("settings.useGlobal")}
          </button>
        )}
      </div>
      <Control s={s} save={save} />
    </div>
  );
}

function Control({ s, save }: { s: Setting; save: (k: string, v: unknown) => void }) {
  if (s.key === "tools.script_languages") return <Languages s={s} save={save} />;
  if (typeof s.value === "boolean")
    return (
      <label className="switch">
        <input type="checkbox" checked={s.value} onChange={(e) => save(s.key, e.target.checked)} />
        <span aria-hidden="true" />
      </label>
    );
  if (s.key === "tools.installs")
    return (
      <div className="segmented" role="radiogroup">
        {["ask", "allowed", "never"].map((v) => (
          <button
            key={v}
            role="radio"
            aria-checked={s.value === v}
            className={s.value === v ? "on" : ""}
            onClick={() => save(s.key, v)}
          >
            {tx(`settings.tools.installs.${v}`)}
          </button>
        ))}
      </div>
    );
  if (s.key.startsWith("usage.")) return <Budget s={s} save={save} />;
  if (s.key === "worktree.links") return <Paths s={s} save={save} />;
  if (s.key.endsWith(".model"))
    return (
      <div className="segmented" role="radiogroup">
        {["haiku", "sonnet", "opus"].map((v) => (
          <button
            key={v}
            role="radio"
            aria-checked={s.value === v}
            className={s.value === v ? "on" : ""}
            onClick={() => save(s.key, v)}
          >
            {v}
          </button>
        ))}
      </div>
    );
  return <code>{JSON.stringify(s.value)}</code>;
}

/** A budget in dollars: committed when the field loses focus or Enter is pressed. */
function Budget({ s, save }: { s: Setting; save: (k: string, v: unknown) => void }) {
  const [draft, setDraft] = useState(String(s.value ?? 0));
  const commit = () => {
    const n = Number(draft.replace(",", "."));
    if (Number.isFinite(n) && n >= 0 && n !== s.value) save(s.key, n);
    else setDraft(String(s.value ?? 0));
  };
  return (
    <div className="row">
      <input
        type="number"
        min="0"
        step="any"
        inputMode="decimal"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && commit()}
      />
      <span className="muted small">{t("settings.usage.hint")}</span>
    </div>
  );
}

function Languages({ s, save }: { s: Setting; save: (k: string, v: unknown) => void }) {
  const list = (s.value as string[]) ?? [];
  const [draft, setDraft] = useState("");
  const set = (next: string[]) => next.length && save(s.key, next);
  const move = (i: number, d: number) => {
    const next = [...list];
    [next[i], next[i + d]] = [next[i + d], next[i]];
    set(next);
  };
  return (
    <div className="languages">
      <p className="hint">{t("settings.tools.script_languages.hint")}</p>
      <ol>
        {list.map((l, i) => (
          <li key={l}>
            <span className="lang">{l === "stack" ? t("lang.stack") : l}</span>
            <button className="icon" aria-label={t("lang.up")} disabled={i === 0} onClick={() => move(i, -1)}>
              ↑
            </button>
            <button
              className="icon"
              aria-label={t("lang.down")}
              disabled={i === list.length - 1}
              onClick={() => move(i, 1)}
            >
              ↓
            </button>
            <button
              className="icon"
              aria-label={t("lang.remove")}
              disabled={list.length === 1}
              onClick={() => set(list.filter((x) => x !== l))}
            >
              ×
            </button>
          </li>
        ))}
      </ol>
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          const v = draft.trim().toLowerCase();
          if (v && !list.includes(v)) set([...list, v]);
          setDraft("");
        }}
      >
        <input value={draft} onChange={(e) => setDraft(e.target.value)} placeholder="rust, node, bash…" />
        <button disabled={!draft.trim()}>{t("lang.add")}</button>
      </form>
    </div>
  );
}

/** A plain list of relative paths, empty allowed. */
function Paths({ s, save }: { s: Setting; save: (k: string, v: unknown) => void }) {
  const list = (s.value as string[]) ?? [];
  const [draft, setDraft] = useState("");
  return (
    <div className="languages">
      <p className="hint">{t("settings.worktree.linksHint")}</p>
      {list.length > 0 && (
        <ol>
          {list.map((p, i) => (
            <li key={p}>
              <code className="lang">{p}</code>
              <button
                className="icon"
                aria-label={t("lang.remove")}
                onClick={() => save(s.key, list.filter((_, j) => j !== i))}
              >
                ×
              </button>
            </li>
          ))}
        </ol>
      )}
      <form
        className="row"
        onSubmit={(e) => {
          e.preventDefault();
          const v = draft.trim();
          if (v && !list.includes(v)) save(s.key, [...list, v]);
          setDraft("");
        }}
      >
        <input value={draft} onChange={(e) => setDraft(e.target.value)} placeholder="private, CLAUDE.md…" />
        <button className="small" disabled={!draft.trim()}>
          {t("lang.add")}
        </button>
      </form>
    </div>
  );
}
