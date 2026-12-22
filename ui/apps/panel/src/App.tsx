import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { type ReactNode, useRef, useState } from "react";
import { ApiFailure, api, type ProjectSummary } from "./api";
import { useLive } from "./events";
import { ago, t } from "./i18n";

export function Layout({ children }: { children: ReactNode }) {
  const connected = useLive((s) => s.connected);
  return (
    <div className="shell">
      <Sidebar />
      <main className="main">
        {!connected && <div className="offline" role="status">{t("app.offline")}</div>}
        {children}
      </main>
    </div>
  );
}

function Logo() {
  // A swirl of dots forming one shape.
  const dots = Array.from({ length: 14 }, (_, i) => {
    const a = i * 0.62;
    const r = 3 + i * 0.62;
    return <circle key={i} cx={16 + Math.cos(a) * r} cy={16 + Math.sin(a) * r * 0.7} r={1.1 + (i % 3) * 0.25} />;
  });
  return (
    <svg className="logo" viewBox="0 0 32 32" aria-hidden="true">
      {dots}
    </svg>
  );
}

function Sidebar() {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const params = useParams({ strict: false }) as { projectId?: string };
  const dialog = useRef<HTMLDialogElement>(null);
  return (
    <nav className="sidebar" aria-label={t("app.projects")}>
      <div className="brand">
        <img className="app-icon" src="/icon.svg" alt="" width="30" height="30" />
        <span>Murmuria</span>
      </div>
      <button className="primary wide" onClick={() => dialog.current?.showModal()}>
        + {t("app.newProject")}
      </button>
      <h2 className="section">{t("app.projects")}</h2>
      <ul className="projects">
        {projects.isPending && [0, 1, 2].map((i) => <li key={i} className="skeleton" />)}
        {projects.data?.map((p) => (
          <ProjectItem key={p.id} p={p} active={String(p.id) === params.projectId} />
        ))}
      </ul>
      <div className="grow" />
      <Panic />
      <Link to="/settings" className="nav-link" activeProps={{ className: "nav-link active" }}>
        ⚙ {t("app.settings")}
      </Link>
      <NewProject dialog={dialog} />
    </nav>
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
        <p className="notice" role="status">
          {t("app.panicDone")}
        </p>
      )}
      <button className="panic wide" title={t("app.panicTitle")} disabled={stop.isPending} onClick={() => stop.mutate()}>
        ■ {t("app.panic")}
      </button>
    </>
  );
}

function ProjectItem({ p, active }: { p: ProjectSummary; active: boolean }) {
  const attention = p.waiting + p.pending_decisions;
  return (
    <li>
      <Link
        to="/p/$projectId/$tab"
        params={{ projectId: String(p.id), tab: "chat" }}
        className={`project ${active ? "active" : ""}`}
      >
        <span className={`dot ${p.blocked ? "bad" : attention ? "warn" : p.working ? "busy" : ""}`} />
        <span className="name">{p.name}</span>
        <span className="counts">
          {attention > 0 && <span className="badge warn" title={t("state.waiting_user")}>{attention}</span>}
          {p.working + p.todo > 0 && <span className="badge">{p.working + p.todo}</span>}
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
      <Logo />
      <p>{projects.data?.length ? t("app.pick") : t("app.empty")}</p>
    </div>
  );
}

declare module "react" {
  interface DialogHTMLAttributes<T> extends HTMLAttributes<T> {
    closedby?: "any" | "closerequest" | "none";
  }
}
