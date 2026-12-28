import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useRouterState } from "@tanstack/react-router";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { ApiFailure, api, type Money, type Phase, type ProjectSummary, type Spend, type Usage } from "./api";
import { useLive } from "./events";
import { GROUPS, type Group, groupOf, needs, starlings } from "./groups";
import { ago, at, fmt, t, tx, usd } from "./i18n";
import { Icon, type IconName } from "./icons";
import { hueStyle, initials, projectHue } from "./people";
import { PhasePick } from "./PhasePick";
import { usePaint } from "./look";
import { applyTheme, storedTheme, type Theme, THEMES } from "./theme";

export function Layout({ children }: { children: ReactNode }) {
  const connected = useLive((s) => s.connected);
  const usage = useQuery({ queryKey: ["usage-now"], queryFn: api.usageNow, refetchInterval: 30_000 });
  const [nav, setNav] = useState(false);
  const path = useRouterState({ select: (s) => s.location.pathname });
  const { projectId } = useParams({ strict: false }) as { projectId?: string };
  usePaint(projectId ? Number(projectId) : undefined);
  // On a narrow window the project list is a drawer: going somewhere closes it.
  useEffect(() => {
    setNav(false);
  }, [path]);
  return (
    <div className={`shell ${nav ? "nav-open" : ""}`}>
      <TopBar usage={usage.data} nav={nav} onNav={() => setNav(!nav)} />
      <Sidebar />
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

// ---- Top bar: Murmuria as a whole ----------------------------------------------------------------------------

function TopBar({ usage, nav, onNav }: { usage?: Usage; nav: boolean; onNav: () => void }) {
  const busy = (usage?.working ?? 0) + (usage?.leads ?? 0);
  return (
    <header className="topbar">
      <button className="icon menu-btn" aria-expanded={nav} aria-label={t("app.projects")} onClick={onNav}>
        <Icon name={nav ? "x" : "menu"} size={20} />
      </button>
      <Link to="/" className="brand">
        <img className="app-icon" src="/icon.svg" alt="" width="30" height="30" />
        <span>Murmuria</span>
      </Link>
      <div className="meters" title={t("top.usageHint")}>
        {usage?.providers.map((p) => (
          <div key={p.provider} className={`provider ${p.limit ? "limited" : ""}`}>
            <span className="provider-name">
              <Icon name="gauge" size={15} />
              {p.provider === "claude" ? "Claude" : p.provider}
            </span>
            {p.limit ? (
              <span className="meter">{fmt("top.resets", { when: at(p.limit.until) })}</span>
            ) : (
              <>
                <Meter label={t("top.fiveHour")} spend={p.windows.five_hour} />
                <Meter label={t("top.weekly")} spend={p.windows.weekly} />
              </>
            )}
          </div>
        ))}
        {usage && <Paid money={usage.money} />}
      </div>
      <span className={`crew ${busy ? "on" : ""}`} title={busy === 0 ? t("top.idle") : undefined}>
        {busy > 0 ? (
          <span className="murmur" aria-hidden="true">
            <i />
            <i />
            <i />
          </span>
        ) : (
          <span className="dot ok" />
        )}
        <span className="label">
          {busy === 0 ? t("top.idle") : busy === 1 ? t("top.workingOne") : fmt("top.working", { n: busy })}
        </span>
      </span>
      <div className="top-actions">
        <ThemePick />
        <Panic />
        <Link to="/how" className="nav-link" activeProps={{ className: "nav-link active" }} title={t("app.how")}>
          <Icon name="layers" size={18} />
          <span className="label">{t("app.how")}</span>
        </Link>
        <Link to="/settings" className="nav-link" activeProps={{ className: "nav-link active" }} title={t("app.settings")}>
          <Icon name="settings" size={18} />
          <span className="label">{t("app.settings")}</span>
        </Link>
      </div>
    </header>
  );
}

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

/** Real money charged this month: always in sight, zero included. */
function Paid({ money }: { money: Money }) {
  const { month_cap_usd: cap, month_paid_usd: paid } = money;
  return (
    <Link
      to="/settings"
      hash="money"
      className={`meter paid ${paid > 0 ? "some" : ""}`}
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

// ---- Sidebar: projects grouped by what they need --------------------------------------------------------------

const GROUP_ICON: Record<Group, IconName> = {
  needs: "hand",
  working: "bolt",
  queued: "clock",
  paused: "pause",
  idle: "dot",
  archived: "archive",
};

function Sidebar() {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const params = useParams({ strict: false }) as { projectId?: string };
  const dialog = useRef<HTMLDialogElement>(null);
  const byGroup = new Map<Group, ProjectSummary[]>();
  for (const p of projects.data ?? []) byGroup.set(groupOf(p), [...(byGroup.get(groupOf(p)) ?? []), p]);
  return (
    <>
    <nav className="sidebar" aria-label={t("app.projects")}>
      <button className="primary wide" onClick={() => dialog.current?.showModal()}>
        <Icon name="plus" size={17} /> {t("app.newProject")}
      </button>
      {projects.isPending && (
        <ul className="projects">
          {[0, 1, 2].map((i) => (
            <li key={i} className="skeleton" />
          ))}
        </ul>
      )}
      {GROUPS.filter((g) => byGroup.has(g)).map((g) => (
        <ProjectGroup key={g} group={g} list={byGroup.get(g)!} active={params.projectId} />
      ))}
    </nav>
    <NewProject dialog={dialog} />
    </>
  );
}

function ProjectGroup({ group, list, active }: { group: Group; list: ProjectSummary[]; active?: string }) {
  const [open, setOpen] = useState(group !== "archived");
  return (
    <section className={`project-group ${group}`}>
      <button className="group-head" aria-expanded={open} onClick={() => setOpen(!open)} title={tx(`group.${group}Hint`)}>
        <Icon name={GROUP_ICON[group]} size={14} />
        <span>{tx(`group.${group}`)}</span>
        <span className="count">{list.length}</span>
        <Icon name={open ? "down" : "right"} size={14} />
      </button>
      {open && (
        <ul className="projects">
          {list.map((p) => (
            <ProjectItem key={p.id} p={p} active={String(p.id) === active} />
          ))}
        </ul>
      )}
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

function ProjectItem({ p, active }: { p: ProjectSummary; active: boolean }) {
  const waiting = needs(p);
  const crew = starlings(p);
  return (
    <li>
      <Link
        to="/p/$projectId/$tab"
        params={{ projectId: String(p.id), tab: "today" }}
        className={`project ${active ? "active" : ""}`}
        aria-current={active ? "page" : undefined}
      >
        <ProjectMark name={p.name} />
        <span className="name">{p.name}</span>
        <span className="counts">
          {waiting > 0 && (
            <span className="badge warn" title={t("status.needs")}>
              {waiting}
            </span>
          )}
          {crew > 0 && (
            <span className="badge busy" title={t("status.starlings")}>
              <span className="murmur tiny" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              {crew}
            </span>
          )}
        </span>
        <span className="when">{ago(p.last_activity)}</span>
      </Link>
    </li>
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

export function Home() {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const any = (projects.data?.length ?? 0) > 0;
  return (
    <div className="empty-state">
      <img className="app-icon" src="/icon.svg" alt="" width="72" height="72" />
      <h2>{any ? t("home.title") : t("home.first")}</h2>
      <p>{any ? t("app.pick") : t("app.empty")}</p>
    </div>
  );
}

declare module "react" {
  interface DialogHTMLAttributes<T> extends HTMLAttributes<T> {
    closedby?: "any" | "closerequest" | "none";
  }
}
