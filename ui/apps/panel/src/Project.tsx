import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { api, type ProjectSummary } from "./api";
import { Avatar } from "./Avatar";
import { Backlog } from "./Backlog";
import { Board } from "./Board";
import { capText } from "./caps";
import { Chat } from "./Chat";
import { DecisionPage, Decisions } from "./Decisions";
import { groupOf } from "./groups";
import { at, fmt, t, tx, usd } from "./i18n";
import { stageRole } from "./people";
import { SettingsPanel } from "./Settings";

export type Tab = "chat" | "board" | "decisions" | "backlog" | "settings";
const TABS: Tab[] = ["chat", "board", "decisions", "backlog", "settings"];

export function ProjectView({ id, tab, decision }: { id: number; tab: Tab; decision?: number }) {
  const client = useQueryClient();
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const archive = useMutation({
    mutationFn: (on: boolean) => api.setArchived(id, on),
    onSettled: () => client.invalidateQueries({ queryKey: ["projects"] }),
  });
  const p = projects.data?.find((x) => x.id === id);
  if (!p) return <div className="empty-state">{projects.isPending ? null : t("app.pick")}</div>;
  const counts: Partial<Record<Tab, number>> = {
    board: p.todo + p.working + p.waiting + p.blocked,
    decisions: p.pending_decisions,
    backlog: p.open_backlog,
  };
  return (
    <section className="project-view">
      <header className="project-head">
        <div>
          <h1>{p.name}</h1>
          {p.description && <p className="muted">{p.description}</p>}
        </div>
        <button className="small" disabled={archive.isPending} onClick={() => archive.mutate(!p.archived)}>
          {p.archived ? t("project.unarchive") : t("project.archive")}
        </button>
      </header>
      <ProjectStatus p={p} />
      <nav className="tabs" role="tablist">
        {TABS.map((k) => (
          <Link
            key={k}
            role="tab"
            aria-selected={tab === k}
            to="/p/$projectId/$tab"
            params={{ projectId: String(id), tab: k }}
            className={`tab ${tab === k ? "active" : ""}`}
          >
            {k === "chat" && <Avatar role="lead" size={18} busy={p.lead_busy} />}
            {t(`tab.${k}`)}
            {!!counts[k] && <span className={`badge ${k === "decisions" ? "warn" : ""}`}>{counts[k]}</span>}
          </Link>
        ))}
      </nav>
      <div className="tab-body">
        {tab === "chat" && <Chat id={id} />}
        {tab === "board" && <Board id={id} />}
        {tab === "decisions" && (decision ? <DecisionPage project={id} id={decision} /> : <Decisions id={id} />)}
        {tab === "backlog" && <Backlog id={id} />}
        {tab === "settings" && <SettingsPanel project={id} />}
      </div>
    </section>
  );
}

/** What is happening in the project now: its state, who works, its mode, and what it spends against its caps. */
function ProjectStatus({ p }: { p: ProjectSummary }) {
  const id = p.id;
  const client = useQueryClient();
  const tasks = useQuery({ queryKey: ["tasks", id], queryFn: () => api.tasks(id) });
  const settings = useQuery({ queryKey: ["settings", id], queryFn: () => api.settings(id) });
  const usage = useQuery({ queryKey: ["usage", id], queryFn: () => api.usage(id), refetchInterval: 30_000 });
  const caps = useQuery({ queryKey: ["caps", id], queryFn: () => api.caps(id) });
  const now = useQuery({ queryKey: ["usage-now"], queryFn: api.usageNow, refetchInterval: 30_000 });
  const autorun = useMutation({
    mutationFn: (on: boolean) => api.setAutorun(id, on),
    onSettled: () => client.invalidateQueries({ queryKey: ["projects"] }),
  });
  const mode = useMutation({
    mutationFn: (m: "auto" | "manual") => api.putSetting("project.mode", m, id),
    onSettled: () => client.invalidateQueries(),
  });
  const current = (settings.data?.find((s) => s.key === "project.mode")?.value as "auto" | "manual" | undefined) ?? "auto";
  const working = (tasks.data ?? []).filter((x) => x.state === "working");
  const group = groupOf(p);
  const limit = now.data?.providers.find((x) => x.limit)?.limit;
  const over = usage.data ? Object.values(usage.data).find((w) => w.over)?.over : undefined;
  const state = group === "archived" ? "idle" : group;
  return (
    <div className="status-strip">
      <span className={`status ${state}`}>
        <span className="dot" />
        {tx(`status.${state === "needs" ? "needs" : state}`)}
      </span>
      {limit && (
        <span className="chip bad" title={limit.text}>
          ⏸ {fmt("status.limitHeld", { provider: "Claude", when: at(limit.until) })}
        </span>
      )}
      <span className="crew-now">
        <span className="muted small">{t("status.starlings")}</span>
        {p.lead_busy && <Avatar role="lead" size={24} busy />}
        {working.map((x) => {
          const role = stageRole(x.stage) ?? "builder";
          return (
            <span key={x.id} title={`#${x.id} ${x.title} · ${tx(`stage.${x.stage}`)}`}>
              <Avatar role={role} size={24} busy />
            </span>
          );
        })}
        {!p.lead_busy && working.length === 0 && <span className="muted small">{t("status.none")}</span>}
      </span>
      <span className="mode" title={current === "auto" ? t("mode.autoHint") : t("mode.manualHint")}>
        <span className="muted small">{t("mode.label")}</span>
        <span className="segmented" role="radiogroup">
          {(["auto", "manual"] as const).map((m) => (
            <button
              key={m}
              role="radio"
              aria-checked={current === m}
              className={current === m ? "on" : ""}
              disabled={mode.isPending}
              onClick={() => current !== m && mode.mutate(m)}
            >
              {m === "auto" ? `✈ ${t("mode.auto")}` : `✋ ${t("mode.manual")}`}
            </button>
          ))}
        </span>
      </span>
      {!p.folder ? (
        <span className="chip">{t("project.noFolder")}</span>
      ) : p.autorun ? (
        <button className="small" disabled={autorun.isPending} onClick={() => autorun.mutate(false)}>
          ❚❚ {t("project.pause")}
        </button>
      ) : (
        <button className="small primary" disabled={autorun.isPending} onClick={() => autorun.mutate(true)}>
          ▶ {t("project.resume")}
        </button>
      )}
      <span className="project-usage">
        <span className="muted small">{t("status.usage")}</span>
        {usage.data &&
          (["five_hour", "weekly"] as const).map((w) => (
            <span key={w} className="chip">
              {w === "five_hour" ? t("top.fiveHour") : t("top.weekly")} · {usd(usage.data[w].project_usd)}
              {caps.data && ` · ${fmt("status.cap", { pct: Math.round(caps.data[w].pct) })}`}
            </span>
          ))}
        {over && (
          <span
            className="chip bad"
            title={capText({ window: over.window, used: Math.floor(over.used_pct), cap: Math.round(over.cap_pct), resumesAt: over.resumes_at })}
          >
            {t("caps.reached")}
          </span>
        )}
      </span>
    </div>
  );
}
