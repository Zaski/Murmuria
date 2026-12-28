import { useEffect } from "react";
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
import { at, est, fmt, t, tx, usd } from "./i18n";
import { Icon, type IconName } from "./icons";
import { roleName, stageRole } from "./people";
import { PlanPage } from "./Plan";
import { SettingsPanel } from "./Settings";
import { Team } from "./Team";
import { Today } from "./Today";
import { Usage } from "./Usage";
import { useUsageVersion } from "./usageVersion";

export type Tab = "today" | "chat" | "decisions" | "board" | "backlog" | "team" | "docs" | "usage" | "settings";
/** One row, three groups: the owner's own conversation, the work and the project. */
const TABS: { group: string; tabs: Tab[] }[] = [
  { group: "you", tabs: ["today", "chat", "decisions"] },
  { group: "work", tabs: ["board", "backlog"] },
  { group: "project", tabs: ["team", "docs", "usage", "settings"] },
];
const TAB_ICON: Record<Tab, IconName> = {
  today: "sun",
  chat: "chat",
  board: "board",
  team: "crew",
  usage: "gauge",
  decisions: "decisions",
  backlog: "ideas",
  docs: "docs",
  settings: "settings",
};

export function ProjectView(props: { id: number; tab: Tab; decision?: number; doc?: number; task?: number; request?: number }) {
  const { id, tab, decision, doc, task, request } = props;
  const client = useQueryClient();
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const archive = useMutation({
    mutationFn: (on: boolean) => api.setArchived(id, on),
    onSettled: () => client.invalidateQueries({ queryKey: ["projects"] }),
  });
  const p = projects.data?.find((x) => x.id === id);
  // In a narrow window the row of tabs scrolls: the open one is always in sight.
  // In braces: what an effect returns is run when it ends, and newer browsers return a promise here.
  useEffect(() => {
    document.querySelector(".tab.active")?.scrollIntoView?.({ block: "nearest", inline: "center" });
  }, [tab, !p]);
  if (!p) return <div className="empty-state">{projects.isPending ? null : t("app.pick")}</div>;
  const counts: Partial<Record<Tab, number>> = {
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
            {p.description && (
              <p className="muted" title={p.description}>
                {p.description}
              </p>
            )}
          </div>
        </div>
        <ProjectStatus p={p} />
        <button
          className="icon"
          title={p.archived ? t("project.unarchive") : t("project.archive")}
          aria-label={p.archived ? t("project.unarchive") : t("project.archive")}
          disabled={archive.isPending}
          onClick={() => archive.mutate(!p.archived)}
        >
          <Icon name="archive" size={17} />
        </button>
      </header>
      <nav className="tabs" role="tablist">
        {TABS.map(({ group, tabs }) => (
          <span key={group} className="tab-group" role="group" aria-label={tx(`tab.group.${group}`)}>
            {tabs.map((k) => (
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
          </span>
        ))}
      </nav>
      <div className="tab-body" key={tab}>
        {tab === "today" && <Today id={id} />}
        {tab === "chat" && (request ? <PlanPage project={id} number={request} /> : <Chat id={id} />)}
        {tab === "board" && <Board id={id} task={task} />}
        {tab === "team" && <Team id={id} />}
        {tab === "usage" && <Usage id={id} />}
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
  useUsageVersion(id);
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
  const stateHint = limit
    ? fmt("status.limitHeld", { provider: "Claude", when: at(limit.until) })
    : state === "needs"
      ? t("status.needsHint")
      : "";
  const crew = [
    ...(p.lead_busy ? [{ key: "lead", role: "lead" as const, title: `${roleName("lead")}: ${t("chat.thinking")}` }] : []),
    ...working.map((x) => {
      const role = stageRole(x.stage) ?? "starling";
      return { key: `t${x.id}`, role, title: `${roleName(role)}: #${x.id} ${x.title}, ${tx(`stage.${x.stage}`)}` };
    }),
  ];
  const capsLine = caps.data
    ? fmt("status.caps", { five: Math.round(caps.data.five_hour.pct), week: Math.round(caps.data.weekly.pct) })
    : "";
  const pill = (
    <>
      <span className="dot" />
      {tx(`status.${state}`)}
    </>
  );
  return (
    <div className="status-strip">
      {state === "needs" ? (
        <Link
          className={`status-pill status ${state}`}
          title={stateHint}
          to="/p/$projectId/$tab"
          params={{ projectId: String(id), tab: "decisions" }}
          resetScroll={false}
        >
          {pill}
        </Link>
      ) : (
        <span className={`status-pill status ${state}`} title={stateHint || undefined}>
          {pill}
        </span>
      )}
      {crew.length > 0 && (
        <span className="crew-now" aria-label={t("status.starlings")}>
          {crew.map((c) => (
            <span key={c.key} title={c.title}>
              <Avatar role={c.role} size={24} busy />
            </span>
          ))}
        </span>
      )}
      <span className="segmented mode" role="radiogroup" aria-label={t("mode.label")} title={current === "auto" ? t("mode.autoHint") : t("mode.manualHint")}>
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
      {!p.folder ? (
        <span className="muted small-text">{t("project.noFolder")}</span>
      ) : p.autorun ? (
        <button className="small" title={t("status.teamOn")} disabled={autorun.isPending} onClick={() => autorun.mutate(false)}>
          <Icon name="pause" size={15} /> {t("project.pause")}
        </button>
      ) : (
        <button className="small primary" title={t("status.teamOff")} disabled={autorun.isPending} onClick={() => autorun.mutate(true)}>
          <Icon name="play" size={15} /> {t("project.resume")}
        </button>
      )}
      {over ? (
        <span
          className="chip bad"
          title={capText({ window: over.window, used: Math.floor(over.used_pct), cap: Math.round(over.cap_pct), resumesAt: over.resumes_at })}
        >
          {t("caps.reached")}
        </span>
      ) : (
        usage.data && (
          <Link
            className="usage-line"
            title={`${t("status.money.hint")} ${capsLine}`}
            to="/p/$projectId/$tab"
            params={{ projectId: String(id), tab: "usage" }}
            resetScroll={false}
          >
            <span>
              <span className="muted">{t("status.paid")}</span> <b>{usd(usage.data.weekly.project_paid_usd)}</b>
            </span>
            <span>
              <span className="muted">{t("status.saved")}</span> <b>{est(usage.data.weekly.project_usd - usage.data.weekly.project_paid_usd)}</b>
            </span>
          </Link>
        )
      )}
    </div>
  );
}
