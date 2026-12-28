import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, Navigate, useNavigate, useParams, useRouterState } from "@tanstack/react-router";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { create } from "zustand";
import { ApiFailure, api, type Money, type Phase, type ProjectSummary, type Spend, type Usage } from "./api";
import { useLive } from "./events";
import { GROUPS, type Group, groupOf, needs, saysOf, starlings } from "./groups";
import { ago, at, count, fmt, t, tx, usd } from "./i18n";
import { Icon, type IconName } from "./icons";
import { hueStyle, initials, projectHue } from "./people";
import { PhasePick } from "./PhasePick";
import { usePaint, useSkin } from "./look";
import { scene } from "./scene";
import { applyTheme, storedTheme, type Theme, THEMES } from "./theme";

export function Layout({ children }: { children: ReactNode }) {
  const connected = useLive((s) => s.connected);
  const usage = useQuery({ queryKey: ["usage-now"], queryFn: api.usageNow, refetchInterval: 30_000 });
  const [nav, setNav] = useState(false);
  const path = useRouterState({ select: (s) => s.location.pathname });
  const { projectId } = useParams({ strict: false }) as { projectId?: string };
  usePaint(projectId ? Number(projectId) : undefined);
  // On a narrow window the rail is a drawer: going somewhere closes it.
  useEffect(() => {
    setNav(false);
  }, [path]);
  return (
    <div className={`shell ${nav ? "nav-open" : ""}`}>
      <header className="phone-bar">
        <button className="icon" aria-expanded={nav} aria-label={t("app.projects")} onClick={() => setNav(!nav)}>
          <Icon name={nav ? "x" : "menu"} size={20} />
        </button>
        <Brand />
        <Panic />
      </header>
      <Rail usage={usage.data} />
      <div className="scrim" onClick={() => setNav(false)} aria-hidden="true" />
      <main className="main">
        {!connected && (
          <div className="offline" role="status">
            <Icon name="alert" size={16} /> {t("app.offline")}
          </div>
        )}
        <LimitBanner usage={usage.data} />
        {children}
      </main>
    </div>
  );
}

const Brand = () => (
  <Link to="/" className="brand">
    <img className="app-icon" src="/icon.svg" alt="" width="32" height="32" />
    <span>Murmuria</span>
  </Link>
);

const THEME_ICON: Record<Theme, IconName> = { system: "system", light: "sun", dark: "moon" };

/** Light, dark or as the system: kept on this computer and in the core. */
function ThemePick() {
  const [theme, setTheme] = useState<Theme>(storedTheme);
  return (
    <span className="theme-pick" role="group" aria-label={t("theme.label")}>
      {THEMES.map((m) => (
        <button
          key={m}
          className={theme === m ? "on" : ""}
          aria-pressed={theme === m}
          title={tx(`theme.${m}`)}
          onClick={() => {
            setTheme(m);
            applyTheme(m);
          }}
        >
          <Icon name={THEME_ICON[m]} size={16} label={tx(`theme.${m}`)} />
        </button>
      ))}
    </span>
  );
}

/** What is left of the plan and what has been charged, for everything Murmuria does. */
function Spent({ usage }: { usage: Usage }) {
  return (
    <section className="spent" aria-label={t("top.usage")} title={t("top.usageHint")}>
      {usage.providers.map((p) => (
        <div key={p.provider} className={p.limit ? "limited" : ""}>
          <b>{p.provider === "claude" ? "Claude" : p.provider}</b>
          {p.limit ? (
            <span>{fmt("top.resets", { when: at(p.limit.until) })}</span>
          ) : (
            <>
              <Meter label={t("top.fiveHour")} spend={p.windows.five_hour} />
              <Meter label={t("top.weekly")} spend={p.windows.weekly} />
            </>
          )}
        </div>
      ))}
      <Paid money={usage.money} />
    </section>
  );
}

/** A new version waits for the work under way: without this, a team that starts nothing would have no reason in sight. */
export function Updating({ working }: { working: number }) {
  return (
    <section className="spent updating" role="status">
      <b>
        <Icon name="sparkle" size={16} /> {t("app.updating")}
      </b>
      <span>{working > 0 ? count("app.updating.waits", working) : t("app.updating.now")}</span>
    </section>
  );
}

const Murmur = () => (
  <span className="murmur" aria-hidden="true">
    <i />
    <i />
    <i />
  </span>
);

/** Real money charged this month: always in sight, zero included. */
function Paid({ money }: { money: Money }) {
  const { month_cap_usd: cap, month_paid_usd: paid } = money;
  return (
    <Link
      to="/settings"
      hash="money"
      className="meter paid"
      title={cap > 0 ? fmt("top.paid.on", { paid: usd(paid), cap: usd(cap) }) : fmt("top.paid.off", { paid: usd(paid) })}
    >
      <span className="meter-label">{t("top.paid")}</span>
      <b>{usd(paid)}</b>
    </Link>
  );
}

/** One window of the plan: the share its provider says is used, and when it starts again. */
function Meter({ label, spend }: { label: string; spend: Spend }) {
  const pct = spend.used_pct;
  const used = pct === null ? t("top.unknown") : fmt("top.used", { pct: Math.round(pct) });
  const resets = spend.resets_at ? `, ${fmt("top.resets", { when: at(spend.resets_at) })}` : "";
  return (
    <span className="meter" title={`${label}: ${used}${resets}`}>
      <span className="meter-label">{label}</span>
      {pct === null ? (
        <span className="muted">?</span>
      ) : (
        <>
          <span className="bar" aria-hidden="true">
            <span style={{ width: `${Math.min(100, pct)}%` }} className={pct >= 90 ? "bad" : pct >= 70 ? "warn" : ""} />
          </span>
          <span>{Math.round(pct)} %</span>
        </>
      )}
    </span>
  );
}

/** A provider's own limit stops everyone: say so on every page, with when it lifts. */
function LimitBanner({ usage }: { usage?: Usage }) {
  const limited = usage?.providers.filter((p) => p.limit) ?? [];
  return (
    <>
      {limited.map((p) => (
        <div key={p.provider} className="limit-banner" role="status">
          <Icon name="clock" size={20} />
          <p>
            {fmt(p.limit!.known ? "limit.banner" : "limit.bannerGuess", {
              provider: p.provider === "claude" ? "Claude" : p.provider,
              text: p.limit!.text,
              when: at(p.limit!.until),
            })}
          </p>
        </div>
      ))}
    </>
  );
}

/** Stop every agent now; each project is resumed on its own afterwards. */
function Panic() {
  const client = useQueryClient();
  const [done, setDone] = useState(false);
  const stop = useMutation({
    mutationFn: api.panic,
    onSuccess: () => {
      setDone(true);
      window.setTimeout(() => setDone(false), 6000);
    },
    onSettled: () => client.invalidateQueries(),
  });
  return (
    <>
      {done && (
        <span className="chip ok" role="status">
          <Icon name="check" /> {t("app.panicDone")}
        </span>
      )}
      <button className="panic small" title={t("app.panicTitle")} disabled={stop.isPending} onClick={() => stop.mutate()}>
        <Icon name="stop" size={16} />
        <span className="label">{t("app.panic")}</span>
      </button>
    </>
  );
}

// ---- The rail: every project is a tab fused to what it opens, grouped by what it needs --------------------------

const GROUP_ICON: Record<Group, IconName> = {
  needs: "hand",
  working: "bolt",
  queued: "clock",
  paused: "pause",
  idle: "check",
  archived: "archive",
};

/** Asked from a page to open the sheet for a new project, which belongs to the rail. */
const askNew = create(() => ({ asked: 0 }));

function Rail({ usage }: { usage?: Usage }) {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const params = useParams({ strict: false }) as { projectId?: string };
  const dialog = useRef<HTMLDialogElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const asked = askNew((x) => x.asked);
  const heard = useRef(asked);
  useEffect(() => {
    if (asked !== heard.current) dialog.current?.showModal();
    heard.current = asked;
  }, [asked]);
  const byGroup = new Map<Group, ProjectSummary[]>();
  for (const p of projects.data ?? []) byGroup.set(groupOf(p), [...(byGroup.get(groupOf(p)) ?? []), p]);
  const known = projects.data?.length;
  // With many projects the list scrolls: the open one is always in sight.
  useEffect(() => {
    list.current?.querySelector(".vtab.active")?.scrollIntoView?.({ block: "nearest" });
  }, [params.projectId, known]);
  return (
    <>
      <nav className="rail" aria-label={t("app.projects")}>
        <Brand />
        <button className="new-project" onClick={() => dialog.current?.showModal()}>
          <Icon name="plus" size={17} /> {t("app.newProject")}
        </button>
        <div className="rail-projects" ref={list}>
          {projects.isPending && [0, 1, 2].map((i) => <span key={i} className="skeleton" />)}
          {GROUPS.filter((g) => byGroup.has(g)).map((g) => (
            <ProjectGroup key={g} group={g} list={byGroup.get(g)!} active={params.projectId} />
          ))}
        </div>
        <div className="rail-foot">
          <Link to="/how" className="vtab" activeProps={{ className: "vtab active" }}>
            <Icon name="layers" size={18} />
            <span className="name">{t("app.how")}</span>
          </Link>
          <Link to="/settings" className="vtab" activeProps={{ className: "vtab active" }}>
            <Icon name="settings" size={18} />
            <span className="name">{t("app.settings")}</span>
          </Link>
          {usage?.updating && <Updating working={usage.working} />}
          {usage && <Spent usage={usage} />}
          <div className="rail-all">
            <Panic />
            <ThemePick />
          </div>
        </div>
      </nav>
      <NewProject dialog={dialog} />
    </>
  );
}

function ProjectGroup({ group, list, active }: { group: Group; list: ProjectSummary[]; active?: string }) {
  const [picked, setPicked] = useState<boolean | null>(null);
  // A closed group opens by itself for the project in view.
  const open = picked ?? (group !== "archived" || list.some((p) => String(p.id) === active));
  return (
    <section className={`project-group ${group}`}>
      <button className="group-head" aria-expanded={open} onClick={() => setPicked(!open)} title={tx(`group.${group}Hint`)}>
        <Icon name={GROUP_ICON[group]} size={14} />
        <span>{tx(`group.${group}`)}</span>
        <span className="count">{list.length}</span>
        <Icon name={open ? "down" : "right"} size={14} />
      </button>
      {open && list.map((p) => <ProjectItem key={p.id} p={p} active={String(p.id) === active} />)}
    </section>
  );
}

/** A project's mark: its initials on its own steady colour. */
export function ProjectMark({ name }: { name: string }) {
  return (
    <span className="project-mark" style={hueStyle(projectHue(name))} aria-hidden="true">
      {initials(name)}
    </span>
  );
}

/** A project's state in a few words, the most pressing first. */
export function saidOf(p: ProjectSummary): string {
  const { says, n } = saysOf(p);
  return n > 0 ? count(`says.${says}`, n) : tx(`says.${says}`);
}

function ProjectItem({ p, active }: { p: ProjectSummary; active: boolean }) {
  const waiting = needs(p);
  return (
    <Link
      to="/p/$projectId/$tab"
      params={{ projectId: String(p.id), tab: "today" }}
      className={`vtab project ${active ? "active" : ""}`}
      aria-current={active ? "page" : undefined}
      title={`${p.name}\n${ago(p.last_activity)}`}
    >
      <ProjectMark name={p.name} />
      <span className="vtab-text">
        <span className="name">{p.name}</span>
        <small>{saidOf(p)}</small>
      </span>
      {waiting > 0 ? <span className="badge warn">{waiting}</span> : starlings(p) > 0 ? <Murmur /> : null}
    </Link>
  );
}

function NewProject({ dialog }: { dialog: React.RefObject<HTMLDialogElement | null> }) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const [name, setName] = useState("");
  const [folder, setFolder] = useState("");
  const [description, setDescription] = useState("");
  const [phase, setPhase] = useState<Phase>("prototype");
  const create = useMutation({
    mutationFn: () => api.createProject({ name, folder: folder.trim() || null, description, phase }),
    onSuccess: (p) => {
      client.invalidateQueries({ queryKey: ["projects"] });
      dialog.current?.close();
      setName("");
      setFolder("");
      setDescription("");
      navigate({ to: "/p/$projectId/$tab", params: { projectId: String(p.id), tab: "chat" } });
    },
  });
  const taken = create.error instanceof ApiFailure && create.error.code === "conflict";
  return (
    <dialog ref={dialog} className="sheet" closedby="any">
      <form
        method="dialog"
        onSubmit={(e) => {
          e.preventDefault();
          if (name.trim()) create.mutate();
        }}
      >
        <h2>{t("app.newProject")}</h2>
        <p className="muted small">{t("new.intro")}</p>
        <label>
          {t("new.name")}
          <input value={name} onChange={(e) => setName(e.target.value)} required autoFocus />
          {taken && <span className="field-error">{t("new.taken")}</span>}
        </label>
        <label>
          {t("new.folder")}
          <input value={folder} onChange={(e) => setFolder(e.target.value)} placeholder="D:\..." spellCheck={false} />
          <span className="hint">{t("new.folderHint")}</span>
        </label>
        <label>
          {t("new.description")}
          <textarea value={description} onChange={(e) => setDescription(e.target.value)} rows={2} />
        </label>
        <PhasePick value={phase} onPick={setPhase} />
        <div className="actions">
          <button type="button" className="ghost" onClick={() => dialog.current?.close()}>
            {t("new.cancel")}
          </button>
          <button className="primary" disabled={!name.trim() || create.isPending}>
            {t("new.create")}
          </button>
        </div>
      </form>
    </dialog>
  );
}

/** Every project at a glance. With only one there is nothing to choose: straight to it. */
export function Home() {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const list = projects.data;
  if (!list) return null;
  if (list.length === 1) return <Navigate to="/p/$projectId/$tab" params={{ projectId: String(list[0]!.id), tab: "today" }} replace />;
  if (list.length === 0) return <Start />;
  const order = [...list].sort((a, b) => GROUPS.indexOf(groupOf(a)) - GROUPS.indexOf(groupOf(b)) || b.last_activity - a.last_activity);
  return (
    <section className="project-view">
      <PageHead title={t("home.title")} />
      <div className="tab-body only">
        <div className="block home-projects">
          {order.map((p) => (
            <Link key={p.id} className={`home-project ${groupOf(p)}`} to="/p/$projectId/$tab" params={{ projectId: String(p.id), tab: "today" }}>
              <ProjectMark name={p.name} />
              <span>
                <b>{p.name}</b>
                {p.description && <small>{p.description}</small>}
              </span>
              <span className="tag">{saidOf(p)}</span>
              <small className="when">{ago(p.last_activity)}</small>
            </Link>
          ))}
        </div>
      </div>
    </section>
  );
}

/** Nothing yet: what Murmuria is for, and the one thing to do. */
function Start() {
  const skin = useSkin();
  const art = useMemo(() => scene("well", skin.landscape, 5), [skin.landscape]);
  return (
    <section className="project-view">
      <div className="tab-body only">
        <section className="landscape well">
          <div className="art" dangerouslySetInnerHTML={{ __html: art }} />
          <div className="said">
            <h2>{t("home.first")}</h2>
            <p>{t("home.firstText")}</p>
            <div className="said-more">
              <button className="primary" onClick={() => askNew.setState((x) => ({ asked: x.asked + 1 }))}>
                <Icon name="plus" size={17} /> {t("app.newProject")}
              </button>
            </div>
          </div>
        </section>
      </div>
    </section>
  );
}

/** The name on the band of a page that belongs to every project, with its tabs when it has them. */
export function PageHead({ title, note, children }: { title: string; note?: ReactNode; children?: ReactNode }) {
  return (
    <>
      <header className="project-head">
        <div className="project-title">
          <h1>{title}</h1>
          {note && <p>{note}</p>}
        </div>
        {children && <div className="status-strip">{children}</div>}
      </header>
    </>
  );
}

declare module "react" {
  interface DialogHTMLAttributes<T> extends HTMLAttributes<T> {
    closedby?: "any" | "closerequest" | "none";
  }
}
