import { useEffect, useRef } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { api, type ProjectSummary } from "./api";
import { saidOf } from "./App";
import { Avatar } from "./Avatar";
import { Backlog } from "./Backlog";
import { Board } from "./Board";
import { capText } from "./caps";
import { Trina } from "./Chat";
import { Decisions } from "./Decisions";
import { Docs } from "./Docs";
import { saysOf } from "./groups";
import { at, fmt, t, tx } from "./i18n";
import { Icon, type IconName } from "./icons";
import { roleName, stageRole } from "./people";
import { PlanPage } from "./Plan";
import { SettingsPanel } from "./Settings";
import { Team } from "./Team";
import { Today } from "./Today";
import { Usage } from "./Usage";
import { useUsageVersion } from "./usageVersion";

/** The tab an address names; one that is not there opens Today instead of an empty page. */
export const isTab = (name: string): name is Tab => TABS.some((g) => (g.tabs as string[]).includes(name));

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
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const p = projects.data?.find((x) => x.id === id);
  // In a narrow window the row of tabs scrolls: the open one is always in sight.
  // In braces: what an effect returns is run when it ends, and newer browsers return a promise here.
  useEffect(() => {
    document.querySelector(".tab.active")?.scrollIntoView?.({ block: "nearest", inline: "center" });
  }, [tab, !p]);
  if (!p) return <div className="empty-state">{projects.isPending ? null : t("app.pick")}</div>;
  const counts: Partial<Record<Tab, number>> = {
    decisions: p.pending_decisions,
  };
  return (
    <section className="project-view">
      <header className="project-head">
        <div className="project-title">
          <h1>{p.name}</h1>
          {p.description && <p title={p.description}>{p.description}</p>}
        </div>
        <ProjectStatus p={p} />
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
        {tab === "chat" && (
          <Trina id={id} request={request}>
            {request && <PlanPage key={request} project={id} number={request} />}
          </Trina>
        )}
        {tab === "board" && <Board id={id} task={task} />}
        {tab === "team" && <Team id={id} />}
        {tab === "usage" && <Usage id={id} />}
        {tab === "decisions" && <Decisions id={id} decision={decision} />}
        {tab === "backlog" && <Backlog id={id} />}
        {tab === "docs" && <Docs id={id} doc={doc} />}
        {tab === "settings" && <SettingsPanel project={id} />}
      </div>
    </section>
  );
}

/** What is happening in the project now, who works, and the two things that change it: how it decides and whether it goes on. */
function ProjectStatus({ p }: { p: ProjectSummary }) {
  const id = p.id;
  useUsageVersion(id);
  const client = useQueryClient();
  const tasks = useQuery({ queryKey: ["tasks", id], queryFn: () => api.tasks(id) });
  const usage = useQuery({ queryKey: ["usage", id], queryFn: () => api.usage(id), refetchInterval: 30_000 });
  const now = useQuery({ queryKey: ["usage-now"], queryFn: api.usageNow, refetchInterval: 30_000 });
  const autorun = useMutation({
    mutationFn: (on: boolean) => api.setAutorun(id, on),
    onSettled: () => client.invalidateQueries({ queryKey: ["projects"] }),
  });
  const { says } = saysOf(p);
  const limit = now.data?.providers.find((x) => x.limit)?.limit;
  const over = usage.data ? Object.values(usage.data).find((w) => w.over)?.over : undefined;
  const params = { projectId: String(id) };
  const crew = [
    ...(p.lead_busy ? [{ key: "lead", role: "lead" as const, title: `${roleName("lead")}: ${t("chat.thinking")}` }] : []),
    ...(tasks.data ?? [])
      .filter((x) => x.state === "working")
      .map((x) => {
        const role = stageRole(x.stage) ?? "starling";
        return { key: `t${x.id}`, role, title: `${roleName(role)}: ${x.title}, ${tx(`stage.${x.stage}`)}` };
      }),
  ];
  const pill = (
    <>
      <span className="dot" /> {saidOf(p)}
    </>
  );
  const way = says === "asks" || says === "proposed" ? "decisions" : says === "stuck" ? "board" : null;
  return (
    <div className="status-strip">
      {way ? (
        <Link className={`status-pill ${says}`} to="/p/$projectId/$tab" params={{ ...params, tab: way }} resetScroll={false}>
          {pill}
        </Link>
      ) : (
        <span className={`status-pill ${says}`} title={limit ? fmt("status.limitHeld", { provider: "Claude", when: at(limit.until) }) : undefined}>
          {pill}
        </span>
      )}
      {crew.length > 0 && (
        <span className="crew-now" aria-label={t("status.starlings")}>
          {crew.slice(0, 5).map((c) => (
            <span key={c.key} title={c.title}>
              <Avatar role={c.role} size={26} busy />
            </span>
          ))}
          {crew.length > 5 && <span className="crew-more">+{crew.length - 5}</span>}
        </span>
      )}
      {over && (
        <Link
          className="status-pill stuck"
          title={capText({ window: over.window, used: Math.floor(over.used_pct), cap: Math.round(over.cap_pct), resumesAt: over.resumes_at })}
          to="/p/$projectId/$tab"
          params={{ ...params, tab: "usage" }}
        >
          {t("caps.reached")}
        </Link>
      )}
      {p.archived ? null : !p.folder ? (
        <Link className="status-pill" to="/p/$projectId/$tab" params={{ ...params, tab: "chat" }}>
          {t("project.noFolder")}
        </Link>
      ) : p.autorun ? (
        <button title={t("status.teamOn")} disabled={autorun.isPending} onClick={() => autorun.mutate(false)}>
          <Icon name="pause" size={15} /> {t("project.pause")}
        </button>
      ) : (
        <button className="primary" title={t("status.teamOff")} disabled={autorun.isPending} onClick={() => autorun.mutate(true)}>
          <Icon name="play" size={15} /> {t("project.resume")}
        </button>
      )}
      <ProjectMenu p={p} />
    </div>
  );
}

/** How the team decides, with what each way means, and putting the project away. */
function ProjectMenu({ p }: { p: ProjectSummary }) {
  const client = useQueryClient();
  const settings = useQuery({ queryKey: ["settings", p.id], queryFn: () => api.settings(p.id) });
  const box = useRef<HTMLDivElement>(null);
  const mode = useMutation({
    mutationFn: (m: "auto" | "manual") => api.putSetting("project.mode", m, p.id),
    onSettled: () => client.invalidateQueries({ queryKey: ["settings"] }),
  });
  const archive = useMutation({
    mutationFn: (on: boolean) => api.setArchived(p.id, on),
    onSettled: () => client.invalidateQueries({ queryKey: ["projects"] }),
  });
  const current = (settings.data?.find((s) => s.key === "project.mode")?.value as "auto" | "manual" | undefined) ?? "auto";
  const done = () => box.current?.hidePopover?.();
  if (p.archived)
    return (
      <button className="primary" disabled={archive.isPending} onClick={() => archive.mutate(false)}>
        <Icon name="archive" size={15} /> {t("project.unarchive")}
      </button>
    );
  return (
    <>
      <button className="menu-anchor" popoverTarget="project-menu" title={t("mode.label")}>
        <Icon name={current === "auto" ? "bolt" : "hand"} size={15} /> {t(`mode.${current}`)} <Icon name="down" size={14} />
      </button>
      <div id="project-menu" popover="auto" ref={box} className="menu" role="radiogroup" aria-label={t("mode.label")}>
        {(["auto", "manual"] as const).map((m) => (
          <button
            key={m}
            role="radio"
            aria-checked={current === m}
            className={`pick ${current === m ? "on" : ""}`}
            onClick={() => {
              if (current !== m) mode.mutate(m);
              done();
            }}
          >
            <b>
              <Icon name={m === "auto" ? "bolt" : "hand"} size={15} /> {t(`mode.${m}`)}
            </b>
            <span>{t(`mode.${m}Hint`)}</span>
          </button>
        ))}
        <button
          className="pick"
          onClick={() => {
            archive.mutate(true);
            done();
          }}
        >
          <b>
            <Icon name="archive" size={15} /> {t("project.archive")}
          </b>
          <span>{t("project.archiveHint")}</span>
        </button>
      </div>
    </>
  );
}
