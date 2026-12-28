import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { api, type Phase, type Setting } from "./api";
import { Avatar } from "./Avatar";
import { Caps } from "./CapEditor";
import { chosenLang, count, fmt, t, tx } from "./i18n";
import { RealMoney } from "./RealMoney";
import { Icon, type IconName } from "./icons";
import type { Role } from "./people";
import { modelOptions, vetoModelOptions } from "./registry";
import { OutageSettings } from "./OutageSettings";
import { PageHead } from "./App";
import { PhasePick } from "./PhasePick";
import { Side, SideHead, usePart } from "./Side";
import { allSkins, skinOf } from "./skin";
import { SkinPick } from "./SkinPick";
import { Providers } from "./Providers";
import { UsdInput } from "./UsdInput";
import { useLive } from "./events";
import { applyTheme, storedTheme, THEMES } from "./theme";

export function GlobalSettings() {
  return (
    <section className="project-view">
      <PageHead title={t("settings.title")} note={t("settings.global")} />
      <div className="tab-body">
        <SettingsPanel>
          <div className="setting">
            <span className="label">{t("settings.language")}</span>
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
          <ThemeSetting />
        </SettingsPanel>
      </div>
    </section>
  );
}

type Values = Map<string, Setting>;
type Section = {
  key: string;
  icon: IconName;
  /** The settings it holds, in the order they show. */
  keys: string[];
  /** Only among the settings of every project. */
  global?: true;
  /** What it says now, in a few words, on its tab. */
  now?: (v: Values) => string;
};

const value = (v: Values, key: string) => v.get(key)?.value;
/** By what the owner comes for. Links name a section by its key: `money`, `vetoes`, `when-out`. */
const SECTIONS: { key: string; sections: Section[] }[] = [
  {
    key: "feel",
    sections: [
      { key: "general", icon: "system", keys: [], global: true, now: () => tx(`settings.language.${chosenLang}`) },
      { key: "look", icon: "sparkle", keys: ["ui.skin"], now: (v) => skinOf(value(v, "ui.skin"), allSkins(value(v, "ui.skins"))).name },
    ],
  },
  {
    key: "team",
    sections: [
      { key: "phase", icon: "rise", keys: ["project.phase"], now: (v) => tx(`phase.${value(v, "project.phase") === "prototype" ? "prototype" : "product"}`) },
      { key: "models", icon: "crew", keys: ["models.refusals"] },
      { key: "tools", icon: "folder", keys: ["tools.installs", "tools.prefer_installed", "tools.script_languages", "tools.heads_may_choose"] },
      { key: "integration", icon: "branch", keys: ["integration.enabled", "integration.push", "integration.checks", "worktree.links", "builds.folder"], now: (v) => t(value(v, "integration.push") === true ? "settings.now.push" : "settings.now.local") },
    ],
  },
  {
    key: "limits",
    sections: [
      { key: "caps", icon: "gauge", keys: ["usage.weekly_budget_usd", "usage.five_hour_budget_usd"] },
      { key: "vetoes", icon: "shield", keys: ["vigia.vetoes"], now: (v) => {
        const n = readVetoes(value(v, "vigia.vetoes")).length;
        return n ? count("settings.now.vetoes", n) : t("settings.now.noVetoes");
      } },
      { key: "when-out", icon: "clock", keys: ["usage.when_out", "usage.when_out_roles", "usage.local_model", "usage.other_models", "usage.extra_cap_usd"], now: (v) => firstWay(value(v, "usage.when_out")) },
      { key: "money", icon: "lock", keys: [], global: true, now: (v) => (Number(value(v, "money.month_cap_usd") ?? 0) > 0 ? t("money.on") : t("money.off")) },
      { key: "providers", icon: "layers", keys: [], global: true },
    ],
  },
];
const firstWay = (v: unknown) => (Array.isArray(v) && typeof v[0] === "string" ? tx(`out.way.${v[0]}`) : "");

/**
 * The roles that think, in the order they work on a task. The ones with a switch can be left out; the ones with a
 * department work while their department is on in the project (switched in Team).
 */
const TEAM: { role: Role; key: string; switchable: boolean; department?: string }[] = [
  { role: "lead", key: "lead", switchable: false },
  { role: "direction", key: "direction", switchable: false },
  { role: "head", key: "head", switchable: false },
  { role: "specialist", key: "specialist", switchable: false },
  { role: "starling", key: "starling", switchable: false },
  { role: "visto", key: "visto", switchable: false, department: "quality" },
  { role: "integrator", key: "integrator", switchable: false },
  { role: "coach", key: "coach", switchable: false, department: "improvement" },
  { role: "writer", key: "writer", switchable: false },
  { role: "improver", key: "improver", switchable: false, department: "improvement" },
];
const EFFORTS = ["auto", "low", "medium", "high", "xhigh", "max"];

function ThemeSetting() {
  const [theme, setTheme] = useState(storedTheme);
  return (
    <div className="setting">
      <span className="label">{t("theme.label")}</span>
      <div className="segmented" role="radiogroup" aria-label={t("theme.label")}>
        {THEMES.map((v) => (
          <button
            key={v}
            role="radio"
            aria-checked={theme === v}
            className={theme === v ? "on" : ""}
            onClick={() => {
              setTheme(v);
              applyTheme(v);
            }}
          >
            <Icon name={v === "system" ? "system" : v === "light" ? "sun" : "moon"} size={16} /> {tx(`theme.${v}`)}
          </button>
        ))}
      </div>
    </div>
  );
}

/**
 * Who works on each task, with which model and how hard it thinks. In a project, a value set here wins over the
 * global one and can go back to it.
 */
function TeamTable({ byKey, project, save }: { byKey: Map<string, Setting>; project?: number; save: (k: string, v: unknown) => void }) {
  const departments = useQuery({
    queryKey: ["departments", project],
    queryFn: () => api.departments(project as number),
    enabled: project !== undefined,
  });
  const deptOff = (key?: string) =>
    key !== undefined && departments.data?.departments.find((d) => d.key === key)?.active === false;
  // The registry, for the model choices; until it loads, Claude's models.
  const providers = useQuery({ queryKey: ["providers"], queryFn: () => api.providers() });
  return (
    <div className="team-wrap">
      <p className="hint">{t("team.modelsHint")}</p>
      <table className="team-table">
        <thead>
          <tr>
            <th scope="col">{t("team.role")}</th>
            <th scope="col">{t("team.model")}</th>
            <th scope="col">{t("team.effort")}</th>
            {project !== undefined && <th scope="col" aria-label={t("settings.useGlobal")} />}
          </tr>
        </thead>
        <tbody>
          {TEAM.map(({ role, key, switchable, department }) => {
            const model = byKey.get(`${key}.model`);
            const effort = byKey.get(`${key}.effort`);
            const enabled = byKey.get(`${key}.enabled`);
            const own = [model, effort, enabled].filter((s) => project !== undefined && s?.source === "project");
            const off = (switchable && enabled?.value === false) || deptOff(department);
            return (
              <tr key={role} className={off ? "off" : ""}>
                <th scope="row">
                  <span className="team-role">
                    <Avatar role={role} size={28} />
                    <span>
                      <strong>{tx(`role.${role}`)}</strong>
                      <span className="faint">{off && project !== undefined ? t("team.offHere") : tx(`team.does.${role}`)}</span>
                    </span>
                    {switchable && enabled && (
                      <span className="switch" title={tx(`settings.${key}.enabled`)}>
                        <input type="checkbox" checked={enabled.value === true} onChange={(e) => save(enabled.key, e.target.checked)} aria-label={tx(`settings.${key}.enabled`)} />
                        <span aria-hidden="true" />
                      </span>
                    )}
                  </span>
                </th>
                <td>
                  {model && (
                    <select
                      value={String(model.value)}
                      disabled={off}
                      onChange={(e) => save(model.key, e.target.value)}
                      aria-label={`${t("team.model")}: ${tx(`role.${role}`)}`}
                      className={project !== undefined && model.source === "project" ? "own" : ""}
                    >
                      {modelOptions(providers.data ?? [], key, String(model.value)).map((g) => (
                        <optgroup key={g.label} label={g.label}>
                          {g.options.map((o) => (
                            <option key={o.value} value={o.value}>
                              {o.label}
                            </option>
                          ))}
                        </optgroup>
                      ))}
                    </select>
                  )}
                </td>
                <td>
                  {effort && (
                    <select
                      value={String(effort.value)}
                      disabled={off}
                      onChange={(e) => save(effort.key, e.target.value)}
                      aria-label={`${t("team.effort")}: ${tx(`role.${role}`)}`}
                      className={project !== undefined && effort.source === "project" ? "own" : ""}
                    >
                      {EFFORTS.map((x) => (
                        <option key={x} value={x}>
                          {tx(`effort.${x}`)}
                        </option>
                      ))}
                    </select>
                  )}
                </td>
                {project !== undefined && (
                  <td>
                    {own.length > 0 && (
                      <button className="link small" onClick={() => own.forEach((s) => save(s!.key, null))}>
                        {t("settings.useGlobal")}
                      </button>
                    )}
                  </td>
                )}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

/** Global settings, or one project's: each row says where its value comes from and can go back to the global. */
export function SettingsPanel({ project, children }: { project?: number; children?: ReactNode }) {
  const q = useQuery({ queryKey: ["settings", project ?? 0], queryFn: () => api.settings(project) });
  const client = useQueryClient();
  const put = useMutation({
    mutationFn: ({ key, value }: { key: string; value: unknown }) => api.putSetting(key, value, project),
    // With live events, the core's settings event refreshes the page; without them, or if the write failed, ask again.
    onSettled: (_r, e) => {
      if (e || !useLive.getState().connected) void client.invalidateQueries({ queryKey: ["settings"] });
    },
  });
  const save = (key: string, value: unknown) => put.mutate({ key, value });
  const byKey: Values = new Map((q.data ?? []).map((s) => [s.key, s]));
  const here = SECTIONS.map((g) => ({ ...g, sections: g.sections.filter((x) => project === undefined || !x.global) }));
  const all = here.flatMap((g) => g.sections);
  const [open, setOpen] = usePart(all.map((x) => x.key), all[0]!.key);
  const shown = all.find((x) => x.key === open)!;
  const own = (x: Section) => project !== undefined && [...x.keys, ...(x.key === "models" ? TEAM.flatMap((r) => [`${r.key}.model`, `${r.key}.effort`]) : [])].some((k) => byKey.get(k)?.source === "project");
  const rows = shown.keys.map((k) => {
    const s = byKey.get(k);
    if (!s) return null;
    return <Row key={k} s={s} project={project} save={save} own={k === "ui.skin" ? value(byKey, "ui.skins") : undefined} alone={shown.keys.length === 1} />;
  });
  return (
    <Side
      label={t("settings.title")}
      open={open}
      onOpen={setOpen}
      groups={here.map((g) => ({
        key: g.key,
        title: tx(`settings.group.${g.key}`),
        parts: g.sections.map((x) => ({
          key: x.key,
          title: tx(`settings.part.${x.key}`),
          note: q.data ? x.now?.(byKey) : undefined,
          icon: <Icon name={x.icon} size={18} />,
          end: own(x) ? <span className="own-mark" title={t("settings.own")} /> : undefined,
        })),
      }))}
    >
      <SideHead title={tx(`settings.part.${open}`)} note={`${tx(`settings.part.${open}.hint`)}${project === undefined ? "" : ` ${t("settings.project")}`}`} />
      {put.isError && <p className="field-error" role="alert">{t("settings.failed")}</p>}
      <div className="settings">
        {open === "general" && children}
        {open === "models" && <TeamTable byKey={byKey} project={project} save={save} />}
        {open === "money" && <RealMoney />}
        {open === "providers" && <Providers />}
        {open === "caps" && (
          <>
            <Caps project={project} />
            <SideHead title={t("settings.usage")} note={t("settings.usage.hint")} />
          </>
        )}
        {open === "when-out" ? <OutageSettings byKey={byKey} project={project} save={save} /> : rows}
      </div>
    </Side>
  );
}

function Row({ s, project, save, own, alone }: { s: Setting; project?: number; save: (k: string, v: unknown) => void; own?: unknown; alone: boolean }) {
  const label = tx(`settings.${s.key}`);
  const overridden = project !== undefined && s.source === "project";
  return (
    <div className={`setting ${overridden ? "overridden" : ""} ${typeof s.value === "boolean" ? "flip" : ""}`}>
      {(!alone || overridden) && (
        <div className="setting-head">
          <span className="label">{label}</span>
          {overridden && (
            <button className="link small" onClick={() => save(s.key, null)}>
              {t("settings.useGlobal")}
            </button>
          )}
        </div>
      )}
      {s.key === "ui.skin" ? (
        <SkinPick
          value={String(s.value)}
          own={own}
          onPick={(v) => save(s.key, v)}
          onOwn={project === undefined ? (list) => save("ui.skins", list) : undefined}
        />
      ) : (
        <Control s={s} save={save} />
      )}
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
  if (s.key === "project.phase") return <PhasePick value={s.value as Phase} onPick={(v) => save(s.key, v)} />;
  if (s.key === "models.refusals") return <Refusals s={s} save={save} />;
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
  if (s.key === "builds.folder") return <Folder key={String(s.value)} s={s} save={save} />;
  if (s.key === "integration.checks") return <Checks s={s} save={save} />;
  if (s.key === "vigia.vetoes") return <Vetoes s={s} save={save} />;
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

/** One folder of this computer, by its full path; empty for Murmuria's own. It saves when the field loses focus or on Enter. */
function Folder({ s, save }: { s: Setting; save: (k: string, v: unknown) => void }) {
  const [value, setValue] = useState(String(s.value ?? ""));
  const commit = () => value.trim() !== s.value && save(s.key, value.trim());
  return (
    <div className="languages">
      <input
        value={value}
        onChange={(e) => setValue(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && commit()}
        aria-label={tx(`settings.${s.key}`)}
        aria-describedby="folder-hint"
        placeholder={t("settings.builds.folderOwn")}
        spellCheck={false}
      />
      <p className="hint" id="folder-hint">
        {t("settings.builds.folderHint")}
      </p>
    </div>
  );
}

const REFUSALS = ["reroute", "ask", "never"] as const;

/** What happens when a model with restrictions refuses a part: one choice, each with a line saying what it does. */
function Refusals({ s, save }: { s: Setting; save: (k: string, v: unknown) => void }) {
  const current = REFUSALS.find((v) => v === s.value) ?? "reroute";
  return (
    <div className="refusals">
      <select value={current} aria-label={tx(`settings.${s.key}`)} aria-describedby="refusals-hint" onChange={(e) => save(s.key, e.target.value)}>
        {REFUSALS.map((v) => (
          <option key={v} value={v}>
            {tx(`settings.models.refusals.${v}`)}
          </option>
        ))}
      </select>
      <p className="hint" id="refusals-hint">
        {tx(`settings.models.refusals.${current}.hint`)}
      </p>
    </div>
  );
}

/** A budget in dollars. */
function Budget({ s, save }: { s: Setting; save: (k: string, v: unknown) => void }) {
  return <UsdInput key={String(s.value)} value={Number(s.value ?? 0)} label={tx(`settings.${s.key}`)} onSave={(n) => save(s.key, n)} />;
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

type Check = { dir: string; run: string };

/** The commands that must pass before a task is integrated: each runs in a folder of the project (empty: its root). */
function Checks({ s, save }: { s: Setting; save: (k: string, v: unknown) => void }) {
  const list = (Array.isArray(s.value) ? s.value : []) as Check[];
  const [dir, setDir] = useState("");
  const [run, setRun] = useState("");
  return (
    <div className="languages">
      <p className="hint">{t("settings.integration.checksHint")}</p>
      {list.length === 0 ? (
        <p className="hint">{t("settings.integration.checksNone")}</p>
      ) : (
        <ol>
          {list.map((c, i) => (
            <li key={`${c.dir}|${c.run}`}>
              <code className="lang">
                {c.dir ? `${c.dir}: ` : ""}
                {c.run}
              </code>
              <button className="icon" aria-label={t("lang.remove")} onClick={() => save(s.key, list.filter((_, j) => j !== i))}>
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
          const next = { dir: dir.trim(), run: run.trim() };
          if (next.run && !list.some((c) => c.dir === next.dir && c.run === next.run)) save(s.key, [...list, next]);
          setDir("");
          setRun("");
        }}
      >
        <input value={dir} onChange={(e) => setDir(e.target.value)} placeholder={t("settings.integration.checkDir")} aria-label={t("settings.integration.checkDir")} />
        <input value={run} onChange={(e) => setRun(e.target.value)} placeholder="cargo test --workspace" aria-label={t("settings.integration.checkRun")} />
        <button className="small" disabled={!run.trim()}>
          {t("lang.add")}
        </button>
      </form>
    </div>
  );
}

const VETO_KINDS = ["path", "package", "text", "work", "model"] as const;
type VetoKind = (typeof VETO_KINDS)[number];
type Veto = { kind: VetoKind; value: string; note: string };

/** What the setting holds, keeping only well-formed entries (the core refuses anything else). */
function readVetoes(value: unknown): Veto[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((v) => {
    const kind = (v as Veto)?.kind;
    const text = (v as Veto)?.value;
    if (!VETO_KINDS.includes(kind) || typeof text !== "string" || !text.trim()) return [];
    const note = (v as Veto).note;
    return [{ kind, value: text, note: typeof note === "string" ? note : "" }];
  });
}

function KindSelect({ value, label, onChange }: { value: VetoKind; label: string; onChange: (k: VetoKind) => void }) {
  return (
    <select value={value} aria-label={label} onChange={(e) => onChange(e.target.value as VetoKind)}>
      {VETO_KINDS.map((k) => (
        <option key={k} value={k}>
          {tx(`settings.vigia.kind.${k}`)}
        </option>
      ))}
    </select>
  );
}

/** The value of a model veto: one of the registry's models, or empty until one is chosen. */
function ModelSelect({ value, label, onChange, onBlur }: { value: string; label: string; onChange: (ref: string) => void; onBlur?: () => void }) {
  const providers = useQuery({ queryKey: ["providers"], queryFn: () => api.providers() });
  return (
    <select value={value} aria-label={label} onChange={(e) => onChange(e.target.value)} onBlur={onBlur}>
      {!value && <option value="">{tx("settings.vigia.placeholder.model")}</option>}
      {vetoModelOptions(providers.data ?? [], value).map((g) => (
        <optgroup key={g.label} label={g.label}>
          {g.options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </optgroup>
      ))}
    </select>
  );
}

/** A model is chosen from a list and the others typed: what was entered for one means nothing to the other. */
const crossesModel = (a: VetoKind, b: VetoKind) => (a === "model") !== (b === "model");

/**
 * One veto of the owner's. The value and the note save when the field loses focus or Enter is pressed, a chosen model at
 * once. A new kind saves at once with the value it has, except between a model and the typed kinds, where it waits for
 * a new value. A value left empty goes back to the saved veto (a veto needs one).
 */
function VetoRow({ veto, n, change, remove }: { veto: Veto; n: number; change: (v: Veto) => void; remove: () => void }) {
  const [kind, setKind] = useState(veto.kind);
  const [value, setValue] = useState(veto.value);
  const [note, setNote] = useState(veto.note);
  const save = (next: Veto) => {
    if (next.value && (next.kind !== veto.kind || next.value !== veto.value || next.note !== veto.note)) change(next);
  };
  const commit = () => save({ kind, value: value.trim(), note: note.trim() });
  const revertIfEmpty = () => {
    if (value.trim()) return;
    setKind(veto.kind);
    setValue(veto.value);
  };
  const pickKind = (k: VetoKind) => {
    setKind(k);
    if (crossesModel(k, kind)) setValue("");
    else save({ kind: k, value: value.trim(), note: note.trim() });
  };
  const pickModel = (ref: string) => {
    setValue(ref);
    save({ kind, value: ref, note: note.trim() });
  };
  const enter = (e: React.KeyboardEvent) => e.key === "Enter" && commit();
  return (
    <li className="veto">
      <KindSelect value={kind} label={fmt("settings.vigia.kindOf", { n })} onChange={pickKind} />
      {kind === "model" ? (
        <ModelSelect value={value} label={fmt("settings.vigia.valueOf", { n })} onChange={pickModel} onBlur={revertIfEmpty} />
      ) : (
        <input
          value={value}
          onChange={(e) => setValue(e.target.value)}
          onBlur={() => {
            revertIfEmpty();
            commit();
          }}
          onKeyDown={enter}
          aria-label={fmt("settings.vigia.valueOf", { n })}
          placeholder={tx(`settings.vigia.placeholder.${kind}`)}
        />
      )}
      <input
        value={note}
        onChange={(e) => setNote(e.target.value)}
        onBlur={commit}
        onKeyDown={enter}
        aria-label={fmt("settings.vigia.noteOf", { n })}
        placeholder={t("settings.vigia.note")}
      />
      <button className="icon" aria-label={fmt("settings.vigia.removeOf", { n })} onClick={remove}>
        ×
      </button>
    </li>
  );
}

/**
 * The owner's vetoes: what Vigía never lets through. Each one is a path, a dependency, a text, a kind of work or a
 * model; the whole list is saved on every change, like the other lists.
 */
function Vetoes({ s, save }: { s: Setting; save: (k: string, v: unknown) => void }) {
  const list = readVetoes(s.value);
  const [kind, setKind] = useState<VetoKind>("path");
  const [value, setValue] = useState("");
  const [note, setNote] = useState("");
  return (
    <div className="languages vetoes">
      {list.length === 0 ? (
        <p className="empty-line">{t("settings.vigia.none")}</p>
      ) : (
        <ul className="veto-list">
          {list.map((v, i) => (
            // The key follows the content, so a removed row never hands its typed text to the next one.
            <VetoRow
              key={`${i}|${v.kind}|${v.value}|${v.note}`}
              veto={v}
              n={i + 1}
              change={(next) => save(s.key, list.map((x, j) => (j === i ? next : x)))}
              remove={() => save(s.key, list.filter((_, j) => j !== i))}
            />
          ))}
        </ul>
      )}
      <h3>{t("settings.vigia.addTitle")}</h3>
      <form
        className="veto"
        onSubmit={(e) => {
          e.preventDefault();
          const next = { kind, value: value.trim(), note: note.trim() };
          if (!next.value) return;
          save(s.key, [...list, next]);
          setValue("");
          setNote("");
        }}
      >
        <KindSelect
          value={kind}
          label={t("settings.vigia.newKind")}
          onChange={(k) => {
            setKind(k);
            if (crossesModel(k, kind)) setValue("");
          }}
        />
        {kind === "model" ? (
          <ModelSelect value={value} label={t("settings.vigia.newValue")} onChange={setValue} />
        ) : (
          <input
            value={value}
            onChange={(e) => setValue(e.target.value)}
            aria-label={t("settings.vigia.newValue")}
            placeholder={tx(`settings.vigia.placeholder.${kind}`)}
          />
        )}
        <input value={note} onChange={(e) => setNote(e.target.value)} aria-label={t("settings.vigia.newNote")} placeholder={t("settings.vigia.note")} />
        <button className="small" disabled={!value.trim()}>
          <Icon name="plus" size={15} /> {t("settings.vigia.add")}
        </button>
      </form>
      <p className="hint">{tx(`settings.vigia.does.${kind}`)}</p>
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
