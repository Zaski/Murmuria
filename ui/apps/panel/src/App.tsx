import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { type ReactNode, useRef, useState } from "react";
import { ApiFailure, api, type ProjectSummary, type Spend, type Usage } from "./api";
import { useLive } from "./events";
import { GROUPS, type Group, groupOf, needs, starlings } from "./groups";
import { ago, at, fmt, t, tx, usd } from "./i18n";

export function Layout({ children }: { children: ReactNode }) {
  const connected = useLive((s) => s.connected);
  const usage = useQuery({ queryKey: ["usage-now"], queryFn: api.usageNow, refetchInterval: 30_000 });
  return (
    <div className="shell">
      <TopBar usage={usage.data} />
      <Sidebar />
      <main className="main">
        {!connected && <div className="offline" role="status">{t("app.offline")}</div>}
        <LimitBanner usage={usage.data} />
        {children}
      </main>
    </div>
  );
}

// ---- Top bar: Murmuria as a whole ----------------------------------------------------------------------------

function TopBar({ usage }: { usage?: Usage }) {
  const busy = (usage?.working ?? 0) + (usage?.leads ?? 0);
  return (
    <header className="topbar">
      <div className="brand">
        <img className="app-icon" src="/icon.svg" alt="" width="28" height="28" />
        <span>Murmuria</span>
      </div>
      <div className="meters" title={t("top.usageHint")}>
        {usage?.providers.map((p) => (
          <div key={p.provider} className={`provider ${p.limit ? "limited" : ""}`}>
            <span className="provider-name">{p.provider === "claude" ? "Claude" : p.provider}</span>
            {p.limit ? (
              <span className="chip bad">
                {t("top.limitHit")} · {fmt("top.resets", { when: at(p.limit.until) })}
              </span>
            ) : (
              <>
                <Meter label={t("top.fiveHour")} spend={p.windows.five_hour} />
                <Meter label={t("top.weekly")} spend={p.windows.weekly} />
              </>
            )}
          </div>
        ))}
      </div>
      <span className={`crew ${busy ? "on" : ""}`}>
        {busy > 0 && (
          <span className="murmur" aria-hidden="true">
            <i />
            <i />
            <i />
          </span>
        )}
        {busy === 0 ? t("top.idle") : busy === 1 ? t("top.workingOne") : fmt("top.working", { n: busy })}
      </span>
      <div className="grow" />
      <Panic />
      <Link to="/settings" className="nav-link" activeProps={{ className: "nav-link active" }}>
        ⚙ {t("app.settings")}
      </Link>
    </header>
  );
}

/** One window of a provider: a bar when a budget is set, else what the starlings spent. */
function Meter({ label, spend }: { label: string; spend: Spend }) {
  const pct = spend.used_pct;
  return (
    <span className="meter">
      <span className="meter-label">{label}</span>
      {pct === null ? (
        <span className="muted small">{fmt("top.noBudget", { usd: usd(spend.used_usd) })}</span>
      ) : (
        <>
          <span className="bar" aria-hidden="true">
            <span style={{ width: `${Math.min(100, pct)}%` }} className={pct >= 90 ? "bad" : pct >= 70 ? "warn" : ""} />
          </span>
          <span className="small">{Math.round(pct)} %</span>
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
          <span className="limit-icon" aria-hidden="true">
            ⏸
          </span>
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
        <span className="chip" role="status">
          {t("app.panicDone")}
        </span>
      )}
      <button className="panic" title={t("app.panicTitle")} disabled={stop.isPending} onClick={() => stop.mutate()}>
        ■ {t("app.panic")}
      </button>
    </>
  );
}

// ---- Sidebar: projects grouped by what they need --------------------------------------------------------------

function Sidebar() {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const params = useParams({ strict: false }) as { projectId?: string };
  const dialog = useRef<HTMLDialogElement>(null);
  const byGroup = new Map<Group, ProjectSummary[]>();
  for (const p of projects.data ?? []) byGroup.set(groupOf(p), [...(byGroup.get(groupOf(p)) ?? []), p]);
  return (
    <nav className="sidebar" aria-label={t("app.projects")}>
      <button className="primary wide" onClick={() => dialog.current?.showModal()}>
        + {t("app.newProject")}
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
      <NewProject dialog={dialog} />
    </nav>
  );
}

function ProjectGroup({ group, list, active }: { group: Group; list: ProjectSummary[]; active?: string }) {
  const [open, setOpen] = useState(group !== "archived");
  const dot = group === "needs" ? "warn" : group === "working" ? "busy" : group === "paused" ? "stopped" : "";
  return (
    <section className={`project-group ${group}`}>
      <button className="group-head" aria-expanded={open} onClick={() => setOpen(!open)} title={tx(`group.${group}Hint`)}>
        <span className={`dot ${dot}`} />
        <span>{tx(`group.${group}`)}</span>
        <span className="count">{list.length}</span>
        <span className="caret" aria-hidden="true">
          {open ? "▾" : "▸"}
        </span>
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

function ProjectItem({ p, active }: { p: ProjectSummary; active: boolean }) {
  const waiting = needs(p);
  const crew = starlings(p);
  return (
    <li>
      <Link
        to="/p/$projectId/$tab"
        params={{ projectId: String(p.id), tab: "chat" }}
        className={`project ${active ? "active" : ""}`}
      >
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
  const create = useMutation({
    mutationFn: () => api.createProject({ name, folder: folder.trim() || null, description }),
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
        <div className="actions">
          <button type="button" onClick={() => dialog.current?.close()}>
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
  return (
    <div className="empty-state">
      <img className="app-icon" src="/icon.svg" alt="" width="72" height="72" />
      <p>{projects.data?.length ? t("app.pick") : t("app.empty")}</p>
    </div>
  );
}

declare module "react" {
  interface DialogHTMLAttributes<T> extends HTMLAttributes<T> {
    closedby?: "any" | "closerequest" | "none";
  }
}
