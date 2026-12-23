import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { api, type ProjectSummary } from "./api";
import { ProjectMark } from "./App";
import { Avatar } from "./Avatar";
import { Backlog } from "./Backlog";
import { Board } from "./Board";
import { capText } from "./caps";
import { Chat } from "./Chat";
import { DecisionPage, Decisions } from "./Decisions";
import { Docs } from "./Docs";
import { groupOf } from "./groups";
import { at, fmt, t, tx, usd } from "./i18n";
import { Icon, type IconName } from "./icons";
import { roleName, stageRole } from "./people";
import { SettingsPanel } from "./Settings";

export type Tab = "chat" | "board" | "decisions" | "backlog" | "docs" | "settings";
const TABS: Tab[] = ["chat", "decisions", "board", "backlog", "docs", "settings"];
const TAB_ICON: Record<Tab, IconName> = {
  chat: "chat",
  board: "board",
  decisions: "decisions",
  backlog: "ideas",
  docs: "docs",
  settings: "settings",
};

export function ProjectView({ id, tab, decision, doc }: { id: number; tab: Tab; decision?: number; doc?: number }) {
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
        <div className="project-title">
          <ProjectMark name={p.name} />
          <div>
            <h1>{p.name}</h1>
            {p.description && <p className="muted">{p.description}</p>}
          </div>
        </div>
        <div className="head-actions">
          <button className="ghost small" disabled={archive.isPending} onClick={() => archive.mutate(!p.archived)}>
            <Icon name="archive" size={16} />
            {p.archived ? t("project.unarchive") : t("project.archive")}
          </button>
        </div>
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
            resetScroll={false}
          >
            {k === "chat" ? <Avatar role="lead" size={20} busy={p.lead_busy} /> : <Icon name={TAB_ICON[k]} />}
            {t(`tab.${k}`)}
            {!!counts[k] && <span className={`badge ${k === "decisions" ? "warn" : ""}`}>{counts[k]}</span>}
          </Link>
        ))}
      </nav>
      <div className="tab-body" key={tab}>
        {tab === "chat" && <Chat id={id} />}
        {tab === "board" && <Board id={id} />}
        {tab === "decisions" && (decision ? <DecisionPage project={id} id={decision} /> : <Decisions id={id} />)}
        {tab === "backlog" && <Backlog id={id} />}
        {tab === "docs" && <Docs id={id} doc={doc} />}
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
    onSettled: () => client.invalidateQueries({ queryKey: ["settings"] }),
  });
  const current = (settings.data?.find((s) => s.key === "project.mode")?.value as "auto" | "manual" | undefined) ?? "auto";
  const working = (tasks.data ?? []).filter((x) => x.state === "working");
  const group = groupOf(p);
  const limit = now.data?.providers.find((x) => x.limit)?.limit;
  const over = usage.data ? Object.values(usage.data).find((w) => w.over)?.over : undefined;
  const state = group === "archived" ? "idle" : group;
  return (
    <div className="status-strip">
      <div className="status-cell">
        <span className="status-label">{t("status.label")}</span>
        <span className="status-value">
          <span className={`status ${state}`}>
            <span className="dot" />
            {tx(`status.${state}`)}
          </span>
        </span>
        {limit ? (
          <span className="status-note" title={limit.text}>
            {fmt("status.limitHeld", { provider: "Claude", when: at(limit.until) })}
          </span>
        ) : (
          state === "needs" && <span className="status-note">{t("status.needsHint")}</span>
        )}
      </div>
      <div className="status-cell">
        <span className="status-label">{t("status.starlings")}</span>
        <span className="status-value">
          <span className="crew-now">
            {p.lead_busy && (
              <span title={`${roleName("lead")} · ${t("chat.thinking")}`}>
                <Avatar role="lead" size={26} busy />
              </span>
            )}
            {working.map((x) => {
              const role = stageRole(x.stage) ?? "builder";
              return (
                <span key={x.id} title={`${roleName(role)} · #${x.id} ${x.title} · ${tx(`stage.${x.stage}`)}`}>
                  <Avatar role={role} size={26} busy />
                </span>
              );
            })}
          </span>
          {!p.lead_busy && working.length === 0 && <span className="muted">{t("status.none")}</span>}
        </span>
        {working.length > 0 && <span className="status-note">{working.map((x) => `#${x.id}`).join(" · ")}</span>}
      </div>
      <div className="status-cell mode" title={current === "auto" ? t("mode.autoHint") : t("mode.manualHint")}>
        <span className="status-label">{t("mode.label")}</span>
        <span className="status-value">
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
                <Icon name={m === "auto" ? "bolt" : "hand"} />
                {m === "auto" ? t("mode.auto") : t("mode.manual")}
              </button>
            ))}
          </span>
        </span>
        <span className="status-note">{current === "auto" ? t("mode.autoShort") : t("mode.manualShort")}</span>
      </div>
      <div className="status-cell">
        <span className="status-label">{t("status.team")}</span>
        <span className="status-value">
          {!p.folder ? (
            <span className="muted">{t("project.noFolder")}</span>
          ) : p.autorun ? (
            <button className="small" disabled={autorun.isPending} onClick={() => autorun.mutate(false)}>
              <Icon name="pause" size={15} /> {t("project.pause")}
            </button>
          ) : (
            <button className="small primary" disabled={autorun.isPending} onClick={() => autorun.mutate(true)}>
              <Icon name="play" size={15} /> {t("project.resume")}
            </button>
          )}
        </span>
        <span className="status-note">{p.autorun ? t("status.teamOn") : t("status.teamOff")}</span>
      </div>
      <div className="status-cell">
        <span className="status-label">{t("status.usage")}</span>
        <span className="status-value usage-line">
          {usage.data &&
            (["five_hour", "weekly"] as const).map((w) => (
              <span key={w}>
                <span className="muted">{w === "five_hour" ? t("top.fiveHour") : t("top.weekly")}</span>{" "}
                <b>{usd(usage.data[w].project_usd)}</b>
              </span>
            ))}
        </span>
        {over ? (
          <span
            className="status-note"
            title={capText({ window: over.window, used: Math.floor(over.used_pct), cap: Math.round(over.cap_pct), resumesAt: over.resumes_at })}
          >
            <span className="chip bad">{t("caps.reached")}</span>
          </span>
        ) : (
          caps.data && (
            <span className="status-note">
              {fmt("status.caps", { five: Math.round(caps.data.five_hour.pct), week: Math.round(caps.data.weekly.pct) })}
            </span>
          )
        )}
      </div>
    </div>
  );
}
