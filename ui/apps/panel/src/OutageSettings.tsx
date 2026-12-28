import { useQuery } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { api, type Setting } from "./api";
import { Avatar } from "./Avatar";
import { fmt, t, tx, usd } from "./i18n";
import { Icon } from "./icons";
import type { Role } from "./people";
import { chosenModelName, localModelOptions, otherModelCandidates } from "./registry";
import { useProviders } from "./Providers";
import { UsdInput } from "./UsdInput";

/** What the team does when Claude's usage runs out: five settings of a project, each going back to the global one. */

const WAYS = ["wait", "local", "provider", "extra"] as const;
type Way = (typeof WAYS)[number];

/** The roles that can follow the ways, the ones that work on tasks first. */
const ROLES = ["starling", "head", "direction", "lead", "specialist", "visto", "coach", "writer", "improver", "vigia", "integrator"] as const;
type FollowRole = (typeof ROLES)[number];
/** How a role looks: Vigía is the lookout's guide. */
const look = (r: FollowRole): Role => (r === "vigia" ? "lookout" : r);

type Save = (key: string, value: unknown) => void;

const sameList = (a: readonly unknown[], b: readonly unknown[]) => a.length === b.length && a.every((x, i) => x === b[i]);
const list = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);

/** A copy of a saved value that follows what the user just did before the save is read back, and the saved one after. */
function useShown<T>(value: T): [T, (next: T) => void] {
  const [st, setSt] = useState({ seen: JSON.stringify(value), shown: value });
  const now = JSON.stringify(value);
  if (st.seen !== now) setSt({ seen: now, shown: value });
  return [st.shown, (shown) => setSt((s) => ({ ...s, shown }))];
}

/** One setting: what it is called, where its value comes from and, in a project, the way back to the global one. */
function Block({ s, project, save, label, children }: { s: Setting; project?: number; save: Save; label: string; children: ReactNode }) {
  const own = project !== undefined && s.source === "project";
  return (
    <div className="setting out-setting" role="group" aria-label={label}>
      <div className="setting-head">
        <span className="label">{label}</span>
        <span className={`chip src-${s.source}`}>{tx(`settings.source.${s.source}`)}</span>
        {own && (
          <button className="link small" onClick={() => save(s.key, null)}>
            {t("settings.useGlobal")}
          </button>
        )}
      </div>
      {children}
    </div>
  );
}

/** The display order holds all four ways, so switching one off or on never moves another row. */
function build(on: string[]): { order: Way[]; on: Way[] } {
  const enabled = on.filter((w): w is Way => (WAYS as readonly string[]).includes(w));
  return { order: [...enabled, ...WAYS.filter((w) => !enabled.includes(w))], on: enabled };
}

/** The ways, in the order they are tried; each row switches its way on or off, and at least one stays on. */
function Ways({ s, save }: { s: Setting; save: Save }) {
  const value = list(s.value);
  const [st, setSt] = useState(() => ({ seen: value, ...build(value) }));
  if (!sameList(st.seen, value)) {
    const mine = st.order.filter((w) => st.on.includes(w));
    setSt(sameList(mine, value) ? { ...st, seen: value } : { seen: value, ...build(value) });
  }
  const enabled = (order: Way[], on: Way[]) => order.filter((w) => on.includes(w));
  const commit = (order: Way[], on: Way[]) => {
    const before = enabled(st.order, st.on);
    const next = enabled(order, on);
    setSt({ ...st, order, on });
    if (!sameList(before, next)) save(s.key, next);
  };
  const toggle = (w: Way) => {
    const on = st.on.includes(w) ? st.on.filter((x) => x !== w) : [...st.on, w];
    if (on.length === 0) return;
    commit(st.order, on);
  };
  const move = (i: number, d: number) => {
    const j = i + d;
    if (j < 0 || j >= st.order.length) return;
    const order = [...st.order];
    [order[i], order[j]] = [order[j], order[i]];
    commit(order, st.on);
  };
  return (
    <>
      <ol className="out-ways">
        {st.order.map((w, i) => {
          const on = st.on.includes(w);
          const last = on && st.on.length === 1;
          const name = tx(`out.way.${w}`);
          return (
            <li key={w} className={on ? "" : "off"}>
              <div className="out-way">
                <button
                  type="button"
                  role="switch"
                  aria-checked={on}
                  aria-disabled={last || undefined}
                  aria-describedby={last ? "out-last" : undefined}
                  className="out-way-toggle"
                  onClick={() => toggle(w)}
                >
                  <span className="out-way-name">{name}</span>
                  <span className={`chip ${on ? "ok" : ""}`} aria-hidden="true">
                    {tx(on ? "out.way.on" : "out.way.off")}
                  </span>
                </button>
                <button type="button" className="icon" aria-label={fmt("out.way.up", { way: name })} aria-disabled={i === 0 || undefined} onClick={() => move(i, -1)}>
                  ↑
                </button>
                <button
                  type="button"
                  className="icon"
                  aria-label={fmt("out.way.down", { way: name })}
                  aria-disabled={i === st.order.length - 1 || undefined}
                  onClick={() => move(i, 1)}
                >
                  ↓
                </button>
              </div>
              <details className="more">
                <summary>
                  {t("out.way.more")} <Icon name="down" size={15} />
                </summary>
                <div className="more-body">
                  <p>{tx(`out.way.${w}.hint`)}</p>
                </div>
              </details>
            </li>
          );
        })}
      </ol>
      <p className="hint" id="out-last">
        {t("out.way.last")}
      </p>
    </>
  );
}

/** The roles that follow the ways, as whole-row checkboxes; the ones left out wait for the renewal. */
function Roles({ s, save }: { s: Setting; save: Save }) {
  const [chosen, setChosen] = useShown(list(s.value));
  const flip = (r: FollowRole) => {
    const next = ROLES.filter((x) => (x === r ? !chosen.includes(x) : chosen.includes(x)));
    setChosen(next);
    save(s.key, next);
  };
  return (
    <>
      <p className="hint">{t("out.roles.hint")}</p>
      <div className="out-roles">
        {ROLES.map((r) => (
          <label key={r} className="out-role">
            <input type="checkbox" checked={chosen.includes(r)} onChange={() => flip(r)} />
            <span aria-hidden="true">
              <Avatar role={look(r)} size={22} />
            </span>
            <span>{tx(`role.${r}`)}</span>
          </label>
        ))}
      </div>
    </>
  );
}

function LocalModel({ s, save }: { s: Setting; save: Save }) {
  const providers = useProviders();
  const [chosen, setChosen] = useShown(typeof s.value === "string" ? s.value : "auto");
  const options = localModelOptions(providers.data ?? [], chosen);
  return (
    <>
      <select
        value={chosen}
        aria-label={t("out.local")}
        onChange={(e) => {
          setChosen(e.target.value);
          save(s.key, e.target.value);
        }}
      >
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
      <p className="hint">{t(providers.data && options.length === 1 ? "out.local.none" : "out.local.hint")}</p>
    </>
  );
}

/** The models of other providers, in the order they are tried. */
function OtherModels({ s, save }: { s: Setting; save: Save }) {
  const providers = useProviders();
  const all = providers.data ?? [];
  const [chosen, setChosen] = useShown(list(s.value));
  const put = (next: string[]) => {
    setChosen(next);
    save(s.key, next);
  };
  const move = (i: number, d: number) => {
    if (i + d < 0 || i + d >= chosen.length) return;
    const next = [...chosen];
    [next[i], next[i + d]] = [next[i + d], next[i]];
    put(next);
  };
  const candidates = otherModelCandidates(all).filter((o) => !chosen.includes(o.value));
  const connected = otherModelCandidates(all).length > 0;
  return (
    <>
      <p className="hint">{t("out.other.hint")}</p>
      {chosen.length === 0 ? (
        <p className="hint">{t(providers.data && !connected ? "out.other.none" : "out.other.empty")}</p>
      ) : (
        <ol className="out-ways out-models">
          {chosen.map((ref, i) => {
            const name = chosenModelName(all, ref);
            return (
              <li key={ref}>
                <div className="out-way">
                  <span className="out-way-name">{name}</span>
                  <button type="button" className="icon" aria-label={fmt("out.other.up", { model: name })} aria-disabled={i === 0 || undefined} onClick={() => move(i, -1)}>
                    ↑
                  </button>
                  <button
                    type="button"
                    className="icon"
                    aria-label={fmt("out.other.down", { model: name })}
                    aria-disabled={i === chosen.length - 1 || undefined}
                    onClick={() => move(i, 1)}
                  >
                    ↓
                  </button>
                  <button type="button" className="icon" aria-label={fmt("out.other.remove", { model: name })} onClick={() => put(chosen.filter((x) => x !== ref))}>
                    ×
                  </button>
                </div>
              </li>
            );
          })}
        </ol>
      )}
      {chosen.length > 0 && providers.data && !connected && <p className="hint">{t("out.other.none")}</p>}
      {candidates.length > 0 && (
        <select
          value=""
          aria-label={t("out.other.add")}
          onChange={(e) => {
            if (e.target.value) put([...chosen, e.target.value]);
          }}
        >
          <option value="">{t("out.other.choose")}</option>
          {candidates.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
      )}
    </>
  );
}

/** What this project may spend on extra usage, next to the monthly limit of real money that also holds. */
function ExtraCap({ s, save }: { s: Setting; save: Save }) {
  const usage = useQuery({ queryKey: ["usage-now"], queryFn: api.usageNow, refetchInterval: 30_000 });
  const month = usage.data?.money.month_cap_usd;
  return (
    <>
      <UsdInput key={String(s.value)} value={Number(s.value ?? 0)} label={t("out.extra")} onSave={(n) => save(s.key, n)} />
      <p className="hint">{t("out.extra.hint")}</p>
      {month !== undefined && <p className="hint">{month > 0 ? fmt("out.extra.monthly", { cap: usd(month) }) : t("out.extra.monthlyOff")}</p>}
      <p className="hint">{t("out.extra.both")}</p>
    </>
  );
}

/** "When usage runs out": the ways, who follows them, the local and other models, and the extra usage cap. */
export function OutageSettings({ byKey, project, save }: { byKey: Map<string, Setting>; project?: number; save: Save }) {
  const ways = byKey.get("usage.when_out");
  if (!ways) return null;
  const roles = byKey.get("usage.when_out_roles");
  const local = byKey.get("usage.local_model");
  const other = byKey.get("usage.other_models");
  const cap = byKey.get("usage.extra_cap_usd");
  const block = (s: Setting | undefined, label: string, body: ReactNode) =>
    s && (
      <Block s={s} project={project} save={save} label={label}>
        {body}
      </Block>
    );
  return (
    <section className="card" id="when-out">
      <h3>{t("out.title")}</h3>
      <p className="hint">{t("out.intro")}</p>
      {block(ways, t("out.ways"), <Ways key={`w${ways.source}`} s={ways} save={save} />)}
      {block(roles, t("out.roles"), roles && <Roles s={roles} save={save} />)}
      {block(local, t("out.local"), local && <LocalModel s={local} save={save} />)}
      {block(other, t("out.other"), other && <OtherModels s={other} save={save} />)}
      {block(cap, t("out.extra"), cap && <ExtraCap s={cap} save={save} />)}
    </section>
  );
}
